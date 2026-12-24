//! Runs `cx.spawn_local` futures on the UI thread, between events of the event loop.
use crate::{LocalFuture, LocalTaskExecutor, SpawnError};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Wake, Waker},
    time::{Duration, Instant},
};

/// Ids of futures that can make progress. This is all that other threads see: the futures
/// are not `Send`, so they stay in [`LocalExecutor`], also when the application ends.
struct Ready {
    queue: Mutex<VecDeque<u64>>,
    /// Asks the event loop for a call to [`LocalExecutor::run`].
    wake: Box<dyn Fn() + Send + Sync>,
}
impl Ready {
    fn queue(&self) -> MutexGuard<'_, VecDeque<u64>> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
struct TaskWaker {
    id: u64,
    /// The id is in the queue, so further wakes add nothing.
    queued: AtomicBool,
    ready: Arc<Ready>,
}
impl Wake for TaskWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        if !self.queued.swap(true, Ordering::AcqRel) {
            self.ready.queue().push_back(self.id);
            (self.ready.wake)();
        }
    }
}
struct Entry {
    future: LocalFuture,
    waker: Arc<TaskWaker>,
}
pub(super) struct LocalExecutor {
    ready: Arc<Ready>,
    entries: RefCell<HashMap<u64, Entry>>,
    next: Cell<u64>,
    closed: Cell<bool>,
}
impl LocalExecutor {
    /// `wake` runs on any thread and must lead to a later [`Self::run`].
    pub(super) fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            ready: Arc::new(Ready {
                queue: Mutex::default(),
                wake: Box::new(wake),
            }),
            entries: RefCell::default(),
            next: Cell::new(0),
            closed: Cell::new(false),
        }
    }
    /// Polls each woken future at most once, until `budget` has passed. Asks for another
    /// call if some are left, so a future that wakes itself does not hold back events.
    pub(super) fn run(&self, budget: Duration) {
        let start = Instant::now();
        let turn = self.ready.queue().len();
        for _ in 0..turn {
            let Some(id) = self.ready.queue().pop_front() else {
                break;
            };
            // Out of the map while it runs, because it may spawn or end other tasks.
            let entry = self.entries.borrow_mut().remove(&id);
            if let Some(mut entry) = entry {
                // Cleared first: a wake during the poll must queue the future again.
                entry.waker.queued.store(false, Ordering::Release);
                let waker = Waker::from(entry.waker.clone());
                let pending = entry
                    .future
                    .as_mut()
                    .poll(&mut Context::from_waker(&waker))
                    .is_pending();
                if pending && !self.closed.get() {
                    self.entries.borrow_mut().insert(id, entry);
                }
            }
            if start.elapsed() >= budget {
                break;
            }
        }
        if !self.ready.queue().is_empty() {
            (self.ready.wake)();
        }
    }
    /// Drops every future on this thread and rejects new ones.
    pub(super) fn close(&self) {
        self.closed.set(true);
        // Dropped after the borrow ends, because captures run their own cleanup.
        let entries = self.entries.take();
        drop(entries);
    }
}
impl LocalTaskExecutor for LocalExecutor {
    fn spawn_local(&self, future: LocalFuture) -> Result<(), SpawnError> {
        if self.closed.get() {
            return Err(SpawnError::Rejected("the application has ended".into()));
        }
        let id = self.next.get();
        self.next.set(id + 1);
        let waker = Arc::new(TaskWaker {
            id,
            queued: AtomicBool::new(false),
            ready: self.ready.clone(),
        });
        let entry = Entry {
            future,
            waker: waker.clone(),
        };
        self.entries.borrow_mut().insert(id, entry);
        waker.wake();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Runtime;
    use std::{
        future::{pending, poll_fn},
        rc::Rc,
        sync::mpsc,
        task::Poll,
        thread::ThreadId,
    };

    const BUDGET: Duration = Duration::from_secs(1);

    fn setup() -> (Runtime, Rc<LocalExecutor>, mpsc::Receiver<()>) {
        let (send, wakes) = mpsc::channel();
        let executor = Rc::new(LocalExecutor::new(move || {
            let _ = send.send(());
        }));
        let mut runtime = Runtime::new();
        runtime
            .configure_local_tasks(executor.clone(), || ())
            .unwrap();
        (runtime, executor, wakes)
    }
    /// Records the thread that drops it.
    struct Guard(Rc<Cell<Option<ThreadId>>>);
    impl Drop for Guard {
        fn drop(&mut self) {
            self.0.set(Some(std::thread::current().id()));
        }
    }

    #[test]
    fn a_wake_from_another_thread_asks_for_one_run_and_idle_futures_are_not_polled() {
        let (mut runtime, executor, wakes) = setup();
        let polls = Rc::new(Cell::new(0));
        let seen = Rc::new(Cell::new(0));
        let (waker_out, waker_in) = mpsc::channel::<Waker>();
        let (counted, output) = (polls.clone(), seen.clone());
        let task = runtime.update(|cx| {
            cx.spawn_local(
                poll_fn(move |cx| {
                    counted.set(counted.get() + 1);
                    if counted.get() == 1 {
                        waker_out.send(cx.waker().clone()).unwrap();
                        return Poll::Pending;
                    }
                    Poll::Ready(Rc::new(7))
                }),
                move |result, _| output.set(*result.unwrap()),
            )
        });
        assert_eq!(wakes.try_iter().count(), 1);
        executor.run(BUDGET);
        executor.run(BUDGET);
        assert_eq!(polls.get(), 1);
        assert_eq!(wakes.try_iter().count(), 0);

        std::thread::spawn(move || {
            let waker = waker_in.recv().unwrap();
            waker.wake_by_ref();
            waker.wake();
        })
        .join()
        .unwrap();
        assert_eq!(wakes.try_iter().count(), 1);
        assert_eq!(polls.get(), 1, "the other thread polled the future");
        executor.run(BUDGET);
        assert_eq!(polls.get(), 2);
        assert_eq!(runtime.poll_tasks(), 1);
        assert_eq!(seen.get(), 7);
        assert!(task.is_finished());
        assert!(executor.entries.borrow().is_empty());
    }

    #[test]
    fn a_future_that_wakes_itself_runs_once_per_turn() {
        let (mut runtime, executor, wakes) = setup();
        let polls = Rc::new(Cell::new(0));
        let counted = polls.clone();
        let _task = runtime.update(|cx| {
            cx.spawn_local(
                poll_fn(move |cx| {
                    counted.set(counted.get() + 1);
                    cx.waker().wake_by_ref();
                    Poll::<()>::Pending
                }),
                |_, _| (),
            )
        });
        for turn in 1..4 {
            assert!(wakes.try_iter().count() > 0);
            executor.run(BUDGET);
            assert_eq!(polls.get(), turn);
        }
    }

    #[test]
    fn a_spent_budget_leaves_the_rest_for_a_later_run() {
        let (mut runtime, executor, wakes) = setup();
        let polls = Rc::new(Cell::new(0));
        for _ in 0..3 {
            let polls = polls.clone();
            runtime.update(|cx| {
                cx.spawn_local(async move { polls.set(polls.get() + 1) }, |_, _| ())
                    .detach();
            });
        }
        for done in 1..=3 {
            assert!(wakes.try_iter().count() > 0);
            executor.run(Duration::ZERO);
            assert_eq!(polls.get(), done);
        }
        assert_eq!(wakes.try_iter().count(), 0);
    }

    #[test]
    fn cancelling_a_task_drops_its_future_in_the_next_run() {
        let (mut runtime, executor, wakes) = setup();
        let dropped = Rc::new(Cell::new(None));
        let guard = Guard(dropped.clone());
        let task = runtime.update(|cx| {
            cx.spawn_local(
                async move {
                    let _guard = guard;
                    pending::<()>().await;
                },
                |_, _| panic!("cancelled"),
            )
        });
        executor.run(BUDGET);
        wakes.try_iter().count();
        drop(task);
        assert_eq!(wakes.try_iter().count(), 1);
        executor.run(BUDGET);
        assert!(dropped.get().is_some());
        assert!(executor.entries.borrow().is_empty());
    }

    #[test]
    fn closing_drops_futures_here_while_another_thread_still_holds_a_waker() {
        let (mut runtime, executor, wakes) = setup();
        let dropped = Rc::new(Cell::new(None));
        let guard = Guard(dropped.clone());
        let (waker_out, waker_in) = mpsc::channel::<Waker>();
        runtime.update(|cx| {
            cx.spawn_local(
                async move {
                    let _guard = guard;
                    poll_fn(|cx| {
                        waker_out.send(cx.waker().clone()).unwrap();
                        Poll::<()>::Pending
                    })
                    .await;
                },
                |_, _| panic!("the application ended"),
            )
            .detach();
        });
        executor.run(BUDGET);
        let waker = waker_in.recv().unwrap();
        wakes.try_iter().count();
        executor.close();
        assert_eq!(dropped.get(), Some(std::thread::current().id()));
        std::thread::spawn(move || waker.wake()).join().unwrap();
        executor.run(BUDGET);
        assert!(matches!(
            executor.spawn_local(Box::pin(async {})),
            Err(SpawnError::Rejected(_))
        ));
    }
}
