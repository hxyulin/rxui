//! Work beside the UI thread, see [`crate::Cx::spawn`].
//!
//! The thread of an entity keeps an entry for each job among the ends of senders, so a result arrives
//! at the place of messages. Without the entry, nothing is delivered. Futures that are not `Send` run
//! at the same place.
use crate::{
    entity::{Attached, Cx, WeakEntity},
    follow::new_key,
    hot,
    send::{self, Deadline, Deliver},
    timer::Task,
    value::{INBOX, Inbox},
};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    fmt,
    future::Future,
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    pin::Pin,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, Wake, Waker},
};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    collections::VecDeque,
    sync::{Condvar, Mutex},
    time::Duration,
};

/// Why a task has no result.
///
/// An error of the work itself is part of its result, such as `Ok(Err(error))` for a file that is not
/// there.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TaskError {
    /// The work panicked with this message. The rest of the application goes on.
    Panicked(String),
}
impl fmt::Display for TaskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Panicked(message) => write!(f, "a task panicked: {message}"),
        }
    }
}
impl std::error::Error for TaskError {}
impl TaskError {
    fn new(panic: &(dyn Any + Send)) -> Self {
        let text = panic.downcast_ref::<&str>().map(|s| (*s).to_owned());
        let text = text.or_else(|| panic.downcast_ref::<String>().cloned());
        Self::Panicked(text.unwrap_or_else(|| "no message".into()))
    }
}
/// What a task gives: its result, or the reason why there is none.
pub type TaskResult<T> = Result<T, TaskError>;

thread_local! {
    /// How many jobs of this thread run.
    static RUNNING: Cell<usize> = const { Cell::new(0) };
}
/// How many tasks of this thread have not delivered their result.
#[cfg(any(not(target_arch = "wasm32"), feature = "devtools"))]
pub(crate) fn running() -> usize {
    RUNNING.get()
}
/// Counts one running job.
struct Running;
impl Running {
    fn new() -> Self {
        RUNNING.set(RUNNING.get() + 1);
        Self
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        // The counter is gone while the thread ends.
        let _ = RUNNING.try_with(|n| n.set(n.get() - 1));
    }
}

/// Belongs to the entity, and cancels the job when that ends.
pub(crate) struct End(u64);
impl Attached for End {
    fn is_live(&self) -> bool {
        send::has_end(self.0)
    }
}
impl Drop for End {
    fn drop(&mut self) {
        send::remove_end(self.0);
    }
}

/// A host replies once, possibly from another thread. Dropping the task removes the
/// receiver and its callback, even when the host cannot stop the operation.
pub(crate) struct Reply<T: Send>(Option<send::Sender<io::Result<T>>>);

impl<T: Send + 'static> Reply<T> {
    pub fn new<V: 'static>(
        cx: &Cx<'_, V>,
        done: impl FnOnce(&mut V, io::Result<T>, &mut Cx<'_, V>) + 'static,
    ) -> (Self, Task) {
        let done = Cell::new(Some(done));
        let (sender, id) = send::channel(cx.entity().downgrade(), 1, move |view, result, cx| {
            if let Some(done) = done.take() {
                done(view, result, cx);
            }
        });
        cx.entity().attach(End(id));
        (Self(Some(sender)), Task::job(id))
    }

    pub fn send(mut self, result: io::Result<T>) {
        if let Some(sender) = self.0.take() {
            sender.send(result).ok();
        }
    }
}

impl<T: Send> Drop for Reply<T> {
    fn drop(&mut self) {
        if let Some(sender) = self.0.take() {
            sender
                .send(Err(io::Error::other("the host did not finish the request")))
                .ok();
        }
    }
}

/// Calls `done`, unless the job ended before.
fn finish<V: 'static, T>(
    id: u64,
    entity: &WeakEntity<V>,
    done: &Cell<Option<impl FnOnce(&mut V, T, &mut Cx<'_, V>)>>,
    result: T,
) {
    let is_wanted = send::remove_end(id);
    if let (true, Some(entity), Some(done)) = (is_wanted, entity.upgrade(), done.take()) {
        entity.update(|view, cx| hot::call(|| done(view, result, cx)));
    }
}

/// A job on another thread, on the side of the UI thread.
#[cfg(not(target_arch = "wasm32"))]
struct Job<V, T, F> {
    id: u64,
    shared: Arc<Shared<T>>,
    entity: WeakEntity<V>,
    done: Cell<Option<F>>,
    _running: Running,
}
#[cfg(not(target_arch = "wasm32"))]
struct Shared<T> {
    result: Mutex<Option<TaskResult<T>>>,
    is_cancelled: AtomicBool,
    /// The future, to end it early.
    job: Mutex<Option<std::sync::Weak<Runnable>>>,
}
#[cfg(not(target_arch = "wasm32"))]
impl<V: 'static, T, F: FnOnce(&mut V, TaskResult<T>, &mut Cx<'_, V>)> Deliver for Job<V, T, F> {
    fn deliver(&self, _: &Deadline) -> bool {
        let result = self.shared.result.lock().expect("lock poisoned").take();
        if let Some(result) = result {
            finish(self.id, &self.entity, &self.done, result);
        }
        false
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl<V, T, F> Drop for Job<V, T, F> {
    fn drop(&mut self) {
        self.shared.is_cancelled.store(true, Ordering::SeqCst);
        let job = self.shared.job.lock().expect("lock poisoned").take();
        if let Some(job) = job.and_then(|job| job.upgrade()) {
            // A worker drops the future, so that its `Drop` cannot stop the UI thread.
            job.wake();
        }
    }
}
/// The side of a [`Job`] that works.
#[cfg(not(target_arch = "wasm32"))]
struct Worker<T> {
    id: u64,
    shared: Arc<Shared<T>>,
    inbox: Arc<Inbox>,
}
#[cfg(not(target_arch = "wasm32"))]
impl<T> Worker<T> {
    fn is_cancelled(&self) -> bool {
        self.shared.is_cancelled.load(Ordering::SeqCst)
    }
    fn finish(&self, result: Result<T, Box<dyn Any + Send>>) {
        let result = result.map_err(|panic| TaskError::new(&*panic));
        *self.shared.result.lock().expect("lock poisoned") = Some(result);
        self.inbox.announce(self.id);
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn job<V: 'static, T: Send + 'static>(
    entity: WeakEntity<V>,
    done: impl FnOnce(&mut V, TaskResult<T>, &mut Cx<'_, V>) + 'static,
) -> (Worker<T>, Task, End) {
    let id = new_key();
    let shared = Arc::new(Shared {
        result: Mutex::new(None),
        is_cancelled: AtomicBool::new(false),
        job: Mutex::new(None),
    });
    let end = Job {
        id,
        shared: shared.clone(),
        entity,
        done: Cell::new(Some(done)),
        _running: Running::new(),
    };
    send::add_end(id, Rc::new(end));
    let inbox = INBOX.with(Arc::clone);
    (Worker { id, shared, inbox }, Task::job(id), End(id))
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn spawn<V: 'static, T: Send + 'static>(
    entity: WeakEntity<V>,
    future: impl Future<Output = T> + Send + 'static,
    done: impl FnOnce(&mut V, TaskResult<T>, &mut Cx<'_, V>) + 'static,
) -> (Task, End) {
    let (worker, task, end) = job(entity, done);
    let shared = worker.shared.clone();
    let mut future = Box::pin(future);
    let future = std::future::poll_fn(move |cx| {
        if worker.is_cancelled() {
            return Poll::Ready(());
        }
        match catch_unwind(AssertUnwindSafe(|| future.as_mut().poll(cx))) {
            Ok(Poll::Pending) => return Poll::Pending,
            Ok(Poll::Ready(result)) => worker.finish(Ok(result)),
            Err(panic) => worker.finish(Err(panic)),
        }
        Poll::Ready(())
    });
    let runnable = Arc::new(Runnable(Mutex::new(Turn::Waits(Box::pin(future)))));
    *shared.job.lock().expect("lock poisoned") = Some(Arc::downgrade(&runnable));
    runnable.wake();
    (task, end)
}
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn spawn_blocking<V: 'static, T: Send + 'static>(
    entity: WeakEntity<V>,
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(&mut V, TaskResult<T>, &mut Cx<'_, V>) + 'static,
) -> (Task, End) {
    let (worker, task, end) = job(entity, done);
    let run = move || {
        if !worker.is_cancelled() {
            worker.finish(catch_unwind(AssertUnwindSafe(work)));
        }
    };
    BLOCKING.run(Box::new(run));
    (task, end)
}

/// A page has one thread, so a future runs there.
#[cfg(target_arch = "wasm32")]
pub(crate) fn spawn<V: 'static, T: Send + 'static>(
    entity: WeakEntity<V>,
    future: impl Future<Output = T> + Send + 'static,
    done: impl FnOnce(&mut V, TaskResult<T>, &mut Cx<'_, V>) + 'static,
) -> (Task, End) {
    spawn_local(entity, future, done)
}
/// The page stands still while the work runs. The frame before it can show that something loads.
#[cfg(target_arch = "wasm32")]
pub(crate) fn spawn_blocking<V: 'static, T: Send + 'static>(
    entity: WeakEntity<V>,
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(&mut V, TaskResult<T>, &mut Cx<'_, V>) + 'static,
) -> (Task, End) {
    let mut has_waited = false;
    let next_frame = std::future::poll_fn(move |cx| {
        if std::mem::replace(&mut has_waited, true) {
            return Poll::Ready(());
        }
        cx.waker().wake_by_ref();
        Poll::Pending
    });
    let work = async move {
        next_frame.await;
        work()
    };
    spawn_local(entity, work, done)
}

/// A future that the UI thread polls.
struct Local<V, T, F> {
    id: u64,
    /// Empty while it runs, and afterwards.
    future: RefCell<Option<Pin<Box<dyn Future<Output = T>>>>>,
    waker: Arc<LocalWaker>,
    entity: WeakEntity<V>,
    done: Cell<Option<F>>,
    _running: Running,
}
struct LocalWaker {
    id: u64,
    inbox: Arc<Inbox>,
    is_announced: AtomicBool,
}
impl Wake for LocalWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        if !self.is_announced.swap(true, Ordering::SeqCst) {
            self.inbox.announce(self.id);
        }
    }
}
impl<V: 'static, T, F: FnOnce(&mut V, TaskResult<T>, &mut Cx<'_, V>)> Deliver for Local<V, T, F> {
    fn deliver(&self, _: &Deadline) -> bool {
        self.waker.is_announced.store(false, Ordering::SeqCst);
        let Some(mut future) = self.future.take() else {
            return false;
        };
        let waker = Waker::from(self.waker.clone());
        let mut cx = Context::from_waker(&waker);
        let result = match catch_unwind(AssertUnwindSafe(|| future.as_mut().poll(&mut cx))) {
            Ok(Poll::Pending) => {
                self.future.replace(Some(future));
                return false;
            }
            Ok(Poll::Ready(result)) => Ok(result),
            Err(panic) => Err(TaskError::new(&*panic)),
        };
        drop(future);
        finish(self.id, &self.entity, &self.done, result);
        false
    }
}
pub(crate) fn spawn_local<V: 'static, T: 'static>(
    entity: WeakEntity<V>,
    future: impl Future<Output = T> + 'static,
    done: impl FnOnce(&mut V, TaskResult<T>, &mut Cx<'_, V>) + 'static,
) -> (Task, End) {
    let id = new_key();
    let waker = Arc::new(LocalWaker {
        id,
        inbox: INBOX.with(Arc::clone),
        is_announced: AtomicBool::new(false),
    });
    let local = Local {
        id,
        future: RefCell::new(Some(Box::pin(future))),
        waker: waker.clone(),
        entity,
        done: Cell::new(Some(done)),
        _running: Running::new(),
    };
    send::add_end(id, Rc::new(local));
    waker.wake();
    (Task::job(id), End(id))
}

/// A future that workers poll.
#[cfg(not(target_arch = "wasm32"))]
struct Runnable(Mutex<Turn>);
#[cfg(not(target_arch = "wasm32"))]
type Boxed = Pin<Box<dyn Future<Output = ()> + Send>>;
#[cfg(not(target_arch = "wasm32"))]
enum Turn {
    /// Something has to wake it.
    Waits(Boxed),
    /// It is in the queue.
    Queued(Boxed),
    Runs {
        /// It has to run again, because something woke it meanwhile.
        again: bool,
    },
    Done,
}
#[cfg(not(target_arch = "wasm32"))]
impl Runnable {
    fn turn(&self) -> std::sync::MutexGuard<'_, Turn> {
        // No code of the application runs while it is locked.
        self.0.lock().expect("lock poisoned")
    }
    fn run(self: Arc<Self>) {
        let mut future = {
            let mut turn = self.turn();
            match std::mem::replace(&mut *turn, Turn::Runs { again: false }) {
                Turn::Queued(future) => future,
                other => {
                    *turn = other;
                    return;
                }
            }
        };
        let waker = Waker::from(self.clone());
        if future
            .as_mut()
            .poll(&mut Context::from_waker(&waker))
            .is_ready()
        {
            *self.turn() = Turn::Done;
            return;
        }
        let mut turn = self.turn();
        let again = matches!(*turn, Turn::Runs { again: true });
        *turn = Turn::Waits(future);
        drop(turn);
        if again {
            self.wake();
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl Wake for Runnable {
    fn wake(self: Arc<Self>) {
        let mut turn = self.turn();
        match std::mem::replace(&mut *turn, Turn::Done) {
            Turn::Waits(future) => *turn = Turn::Queued(future),
            Turn::Runs { .. } => {
                *turn = Turn::Runs { again: true };
                return;
            }
            other => {
                *turn = other;
                return;
            }
        }
        drop(turn);
        FUTURES.run(Box::new(move || self.run()));
    }
}

/// Threads that start when there is work, and end after a while without it.
#[cfg(not(target_arch = "wasm32"))]
struct Pool {
    state: Mutex<PoolState>,
    changed: Condvar,
    name: &'static str,
    most: usize,
}
#[cfg(not(target_arch = "wasm32"))]
struct PoolState {
    work: VecDeque<Box<dyn FnOnce() + Send>>,
    threads: usize,
    idle: usize,
}
/// Futures only do short steps, so few threads are enough.
#[cfg(not(target_arch = "wasm32"))]
static FUTURES: Pool = Pool::new("rxui-tasks", 4);
/// Mostly waits for files, so there can be more threads than processors.
#[cfg(not(target_arch = "wasm32"))]
static BLOCKING: Pool = Pool::new("rxui-blocking", 64);
#[cfg(not(target_arch = "wasm32"))]
const IDLE: Duration = Duration::from_secs(10);
#[cfg(not(target_arch = "wasm32"))]
impl Pool {
    const fn new(name: &'static str, most: usize) -> Self {
        Self {
            state: Mutex::new(PoolState {
                work: VecDeque::new(),
                threads: 0,
                idle: 0,
            }),
            changed: Condvar::new(),
            name,
            most,
        }
    }
    fn run(&'static self, work: Box<dyn FnOnce() + Send>) {
        let mut state = self.state.lock().expect("lock poisoned");
        state.work.push_back(work);
        if state.idle >= state.work.len() || state.threads == self.most {
            self.changed.notify_one();
            return;
        }
        state.threads += 1;
        drop(state);
        let thread = std::thread::Builder::new().name(self.name.into());
        if let Err(error) = thread.spawn(|| self.work()) {
            let mut state = self.state.lock().expect("lock poisoned");
            state.threads -= 1;
            assert!(state.threads > 0, "no thread for tasks: {error}");
        }
    }
    fn work(&self) {
        let mut state = self.state.lock().expect("lock poisoned");
        loop {
            if let Some(work) = state.work.pop_front() {
                drop(state);
                // The work catches the panics of the application. This is for a `Drop` of it.
                if catch_unwind(AssertUnwindSafe(work)).is_err() {
                    log::error!("dropping a task panicked");
                }
                state = self.state.lock().expect("lock poisoned");
                continue;
            }
            state.idle += 1;
            let (next, time) = (self.changed.wait_timeout(state, IDLE)).expect("lock poisoned");
            state = next;
            state.idle -= 1;
            if time.timed_out() && state.work.is_empty() {
                state.threads -= 1;
                return;
            }
        }
    }
}
