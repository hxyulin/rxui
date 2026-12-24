pub(crate) mod local;
pub use local::{LocalFuture, LocalTask, LocalTaskExecutor};
#[cfg(all(feature = "web", target_arch = "wasm32"))]
pub(crate) mod web;
#[cfg(all(feature = "web", target_arch = "wasm32"))]
pub use web::sleep;

use crate::{AppContext, EntityId, Runtime, runtime::RuntimeInner};
use futures_lite::FutureExt;
use std::{
    any::Any,
    collections::HashMap,
    error::Error,
    fmt,
    future::Future,
    panic::AssertUnwindSafe,
    pin::Pin,
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc,
    },
};

#[cfg(not(target_arch = "wasm32"))]
use std::time::{Duration, Instant};
#[cfg(target_arch = "wasm32")]
use web_time::{Duration, Instant};

/// Owned, Send future submitted to an application's executor.
pub type BackgroundFuture = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;
/// Owned blocking work, executed outside the UI and async polling threads.
pub type BlockingJob = Box<dyn FnOnce() + Send + 'static>;

/// Runs an application's futures and blocking jobs.
///
/// Implement it to use an async runtime of your own, for example because your futures need
/// its network or timer driver. A job that the executor rejects must not start.
pub trait TaskExecutor: Send + Sync + 'static {
    /// Schedules a Send future without blocking the UI thread.
    fn spawn(&self, future: BackgroundFuture) -> Result<(), SpawnError>;
    /// Schedules blocking work on a separate executor/pool.
    fn spawn_blocking(&self, _job: BlockingJob) -> Result<(), SpawnError> {
        Err(SpawnError::BlockingUnavailable)
    }
}
/// Task setup or scheduling failure, before an accepted job starts.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SpawnError {
    /// Runtime has no executor/wakeup adapter.
    Unavailable,
    /// Runtime execution was configured more than once.
    AlreadyConfigured,
    /// The source mount has been disposed.
    Disposed,
    /// The mutation context belongs to another runtime.
    WrongRuntime,
    /// Installed adapter does not support blocking work.
    BlockingUnavailable,
    /// Executor rejected this work without starting it.
    Rejected(String),
}
impl fmt::Display for SpawnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("RXUI task executor is not configured"),
            Self::Disposed => f.write_str("RXUI task mount was disposed"),
            Self::WrongRuntime => f.write_str("RXUI task scope belongs to another runtime"),
            Self::AlreadyConfigured => f.write_str("RXUI task executor is already configured"),
            Self::BlockingUnavailable => f.write_str("RXUI executor has no blocking-work adapter"),
            Self::Rejected(reason) => write!(f, "RXUI executor rejected work: {reason}"),
        }
    }
}
impl Error for SpawnError {}
/// A panic in a task, caught before it reached the UI.
///
/// An error of the work itself is part of the future's output, such as
/// `TaskResult<Result<Data, ApiError>>`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TaskError {
    /// Task panicked; unwinding stayed outside the UI update callback.
    Panicked(String),
}
impl fmt::Display for TaskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Panicked(message) => write!(f, "RXUI task panicked: {message}"),
        }
    }
}
impl Error for TaskError {}
/// Completion of execution, separate from errors in the task's output type.
pub type TaskResult<T> = Result<T, TaskError>;

const RUNNING: u8 = 0;
const CANCELLED: u8 = 1;
const FINISHED: u8 = 2;
type Outcome = TaskResult<Box<dyn Any + Send>>;
struct Packet {
    id: u64,
    outcome: Option<Outcome>,
}
struct Hub {
    sender: mpsc::Sender<Packet>,
    pending: AtomicBool,
    wake: Box<dyn Fn() + Send + Sync>,
}
impl Hub {
    fn send(&self, packet: Packet) {
        if self.sender.send(packet).is_ok() {
            self.request_wake();
        }
    }
    fn request_wake(&self) {
        if !self.pending.swap(true, Ordering::AcqRel) {
            (self.wake)();
        }
    }
}
struct Control {
    id: u64,
    status: AtomicU8,
    abort: async_channel::Sender<()>,
    hub: Weak<Hub>,
}
impl Control {
    fn cancel(&self) -> bool {
        if self
            .status
            .compare_exchange(RUNNING, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return false;
        }
        self.abort.close();
        if let Some(hub) = self.hub.upgrade() {
            hub.send(Packet {
                id: self.id,
                outcome: None,
            });
        }
        true
    }
}
/// A running future or blocking job.
///
/// Dropping it cancels the work, so store it or call [`Self::detach`]. A blocking job that
/// has started cannot be stopped; its result is discarded. A detached task still ends with
/// the entity, mount or runtime that started it.
///
/// ```
/// # #[cfg(feature = "layout")] {
/// use rxui::{Task, prelude::*};
/// struct Page { load: Option<Task>, text: String }
/// impl View for Page {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         column().child(label(self.text.clone())).child(button("Load").on_click(cx.listener(
///             |this, _, cx| {
///                 this.load = Some(cx.spawn_blocking(
///                     || std::fs::read_to_string("notes.txt"),
///                     |this, result, _| {
///                         this.text = match result {
///                             Ok(Ok(text)) => text,
///                             Ok(Err(error)) => error.to_string(),
///                             Err(panic) => panic.to_string(),
///                         };
///                     },
///                 ));
///             },
///         )))
///     }
/// }
/// # }
/// ```
#[must_use = "keep the task handle alive, or call detach explicitly"]
pub struct Task {
    control: Arc<Control>,
    cancel_on_drop: bool,
}
impl Task {
    /// Cancels once, including a result queued but not yet delivered.
    pub fn cancel(&self) -> bool {
        self.control.cancel()
    }
    /// Whether this task was cancelled or its completion was claimed on the UI thread.
    pub fn is_finished(&self) -> bool {
        self.control.status.load(Ordering::Acquire) != RUNNING
    }
    /// Releases handle ownership while keeping the owner/runtime-scoped job alive.
    pub fn detach(mut self) {
        self.cancel_on_drop = false;
    }
}
impl Drop for Task {
    fn drop(&mut self) {
        if self.cancel_on_drop {
            self.control.cancel();
        }
    }
}
impl fmt::Debug for Task {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Task")
            .field("finished", &self.is_finished())
            .finish_non_exhaustive()
    }
}
type Completion = dyn FnOnce(Outcome, &mut AppContext<'_>);
struct Record {
    owner: Option<EntityId>,
    mount: Option<std::rc::Weak<crate::runtime::MountLife>>,
    control: Arc<Control>,
    completion: Box<Completion>,
}
pub(crate) struct Tasks {
    executor: Arc<dyn TaskExecutor>,
    hub: Arc<Hub>,
    receiver: mpsc::Receiver<Packet>,
    records: HashMap<u64, Record>,
    next: u64,
}
impl Tasks {
    fn new(executor: Arc<dyn TaskExecutor>, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            executor,
            hub: Arc::new(Hub {
                sender,
                pending: AtomicBool::new(false),
                wake: Box::new(wake),
            }),
            receiver,
            records: HashMap::new(),
            next: 1,
        }
    }
    pub(crate) fn cancel_mounts(&mut self) -> Vec<Box<Completion>> {
        let ids: Vec<_> = self
            .records
            .iter()
            .filter(|(_, r)| r.mount.as_ref().is_some_and(|m| m.strong_count() == 0))
            .map(|(id, _)| *id)
            .collect();
        ids.into_iter()
            .filter_map(|id| self.records.remove(&id))
            .map(|r| {
                r.control.cancel();
                r.completion
            })
            .collect()
    }
    /// Cancels the tasks of all disposed owners in one pass over the records.
    pub(crate) fn cancel_owners(
        &mut self,
        owners: &crate::id::IdSet<EntityId>,
    ) -> Vec<Box<Completion>> {
        let ids: Vec<_> = self
            .records
            .iter()
            .filter(|(_, record)| record.owner.is_some_and(|owner| owners.contains(&owner)))
            .map(|(id, _)| *id)
            .collect();
        ids.into_iter()
            .filter_map(|id| self.records.remove(&id))
            .map(|record| {
                record.control.cancel();
                record.completion
            })
            .collect()
    }
}
impl Drop for Tasks {
    fn drop(&mut self) {
        for record in self.records.values() {
            record.control.cancel();
        }
    }
}
impl Runtime {
    /// Installs execution and a completion wakeup once. Creates no worker threads
    /// itself; native Application supplies defaults, headless/custom hosts choose adapters.
    pub fn configure_tasks(
        &mut self,
        executor: Arc<dyn TaskExecutor>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<(), SpawnError> {
        let mut slot = self.inner.tasks.borrow_mut();
        if slot.is_some() {
            return Err(SpawnError::AlreadyConfigured);
        }
        *slot = Some(Tasks::new(executor, wake));
        Ok(())
    }
    /// Delivers completions on the UI thread, alternating local and background
    /// queues with a shared 1,024-packet budget. Does not drive either executor.
    /// A callback unwind rearms host notifications and preserves later results.
    pub fn poll_tasks(&mut self) -> usize {
        self.deliver_tasks(None).0
    }
    /// [`Self::poll_tasks`] that also stops once `budget` has passed, always after at
    /// least one packet. Returns whether it stopped early and requested another wake.
    pub(crate) fn deliver_tasks(&mut self, budget: Option<Duration>) -> (usize, bool) {
        let start = budget.map(|budget| (Instant::now(), budget));
        profiling::scope!("rxui::poll_tasks");
        self.inner.synchronize();
        let background = self.inner.tasks.borrow().as_ref().map(|t| t.hub.clone());
        let local = self
            .inner
            .local_tasks
            .borrow()
            .as_ref()
            .map(|t| t.hub.clone());
        if let Some(hub) = &background {
            hub.pending.store(false, Ordering::Release);
        }
        if let Some(hub) = &local {
            hub.pending.set(false);
        }
        let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
            let mut delivered = 0;
            for turn in 0..1024 {
                let next = if turn % 2 == 0 {
                    self.take_local_completion()
                        .or_else(|| self.take_background_completion())
                } else {
                    self.take_background_completion()
                        .or_else(|| self.take_local_completion())
                };
                let Some(next) = next else {
                    return (delivered, false);
                };
                if let Some(completion) = next {
                    delivered += 1;
                    completion(&mut AppContext {
                        runtime: &self.inner,
                        dispatch_mount: None,
                    });
                }
                self.inner.synchronize();
                if start.is_some_and(|(start, budget)| start.elapsed() >= budget) {
                    return (delivered, true);
                }
            }
            (delivered, true)
        }));
        if result.as_ref().map_or(true, |(_, budget)| *budget) {
            // Wake outside registry borrows. Preserve the original callback panic,
            // including if a faulty host's wake callback also unwinds.
            let rearm = |wake: &dyn Fn()| {
                if result.is_err() {
                    let _ = std::panic::catch_unwind(AssertUnwindSafe(wake));
                } else {
                    wake();
                }
            };
            if let Some(hub) = background {
                rearm(&|| hub.request_wake());
            }
            if let Some(hub) = local {
                rearm(&|| hub.request_wake());
            }
        }
        match result {
            Ok(result) => result,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    }
    fn take_background_completion(&self) -> Option<Option<Box<Delivery>>> {
        let (record, outcome) = {
            let mut slot = self.inner.tasks.borrow_mut();
            let tasks = slot.as_mut()?;
            let packet = tasks.receiver.try_recv().ok()?;
            (tasks.records.remove(&packet.id), packet.outcome)
        };
        Some(match (record, outcome) {
            (Some(record), Some(outcome))
                if record.mount.as_ref().is_none_or(|m| m.strong_count() != 0)
                    && record
                        .control
                        .status
                        .compare_exchange(RUNNING, FINISHED, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok() =>
            {
                Some(
                    Box::new(move |cx: &mut AppContext<'_>| (record.completion)(outcome, cx))
                        as Box<Delivery>,
                )
            }
            _ => None,
        })
    }
    /// Number of registered local and background tasks, including queued results.
    pub fn pending_tasks(&self) -> usize {
        self.inner
            .tasks
            .borrow()
            .as_ref()
            .map_or(0, |tasks| tasks.records.len())
            + self
                .inner
                .local_tasks
                .borrow()
                .as_ref()
                .map_or(0, |tasks| tasks.len())
    }
}

type Delivery = dyn FnOnce(&mut AppContext<'_>);

fn panic_error(payload: Box<dyn Any + Send>) -> TaskError {
    TaskError::Panicked(
        payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).into()))
            .unwrap_or_else(|| "non-string panic payload".into()),
    )
}
/// Runs work to its result, or drops it and returns `None` once `aborted` closes.
async fn run_abortable<R>(
    future: impl Future<Output = R>,
    aborted: async_channel::Receiver<()>,
) -> Option<TaskResult<R>> {
    let abort = async {
        let _ = aborted.recv().await;
        None
    };
    let work = async { Some(AssertUnwindSafe(future).catch_unwind().await) };
    // The abort side is polled first, so cancelled work is never polled again.
    abort.or(work).await.map(|r| r.map_err(panic_error))
}
pub(crate) fn start<R: Send + 'static>(
    runtime: &std::rc::Rc<RuntimeInner>,
    owner: Option<EntityId>,
    completion: impl FnOnce(TaskResult<R>, &mut AppContext<'_>) + 'static,
    work: Work<R>,
) -> Result<Task, SpawnError> {
    start_scoped(runtime, owner, None, completion, work)
}
fn start_scoped<R: Send + 'static>(
    runtime: &std::rc::Rc<RuntimeInner>,
    owner: Option<EntityId>,
    mount: Option<std::rc::Weak<crate::runtime::MountLife>>,
    completion: impl FnOnce(TaskResult<R>, &mut AppContext<'_>) + 'static,
    work: Work<R>,
) -> Result<Task, SpawnError> {
    let (executor, hub, control, aborted) = {
        let mut slot = runtime.tasks.borrow_mut();
        let tasks = slot.as_mut().ok_or(SpawnError::Unavailable)?;
        let id = tasks.next;
        tasks.next = tasks
            .next
            .checked_add(1)
            .expect("RXUI task identity exhausted");
        let (abort, aborted) = async_channel::bounded(1);
        let control = Arc::new(Control {
            id,
            status: AtomicU8::new(RUNNING),
            abort,
            hub: Arc::downgrade(&tasks.hub),
        });
        tasks.records.insert(
            id,
            Record {
                owner,
                mount,
                control: control.clone(),
                completion: Box::new(move |outcome, cx| {
                    completion(
                        outcome.map(|value| *value.downcast::<R>().expect("typed task output")),
                        cx,
                    );
                }),
            },
        );
        (
            tasks.executor.clone(),
            Arc::downgrade(&tasks.hub),
            control,
            aborted,
        )
    };
    let id = control.id;
    let mut scheduling = Scheduling {
        runtime,
        control: control.clone(),
        accepted: false,
    };
    let scheduled = match work {
        Work::Future(future) => executor.spawn(Box::pin(async move {
            if let Some(outcome) = run_abortable(future, aborted).await
                && let Some(hub) = hub.upgrade()
            {
                hub.send(Packet {
                    id,
                    outcome: Some(outcome.map(|value| Box::new(value) as Box<dyn Any + Send>)),
                });
            }
        })),
        Work::Blocking(job) => {
            let job_control = control.clone();
            executor.spawn_blocking(Box::new(move || {
                if job_control.status.load(Ordering::Acquire) != RUNNING {
                    return;
                }
                let outcome = std::panic::catch_unwind(AssertUnwindSafe(job))
                    .map(|value| Box::new(value) as Box<dyn Any + Send>)
                    .map_err(panic_error);
                if let Some(hub) = hub.upgrade() {
                    hub.send(Packet {
                        id,
                        outcome: Some(outcome),
                    });
                }
            }))
        }
    };
    scheduled?;
    scheduling.accepted = true;
    Ok(Task {
        control,
        cancel_on_drop: true,
    })
}
pub(crate) enum Work<R> {
    Future(Pin<Box<dyn Future<Output = R> + Send>>),
    Blocking(Box<dyn FnOnce() -> R + Send>),
}
struct Scheduling<'a> {
    runtime: &'a std::rc::Rc<RuntimeInner>,
    control: Arc<Control>,
    accepted: bool,
}
impl Drop for Scheduling<'_> {
    fn drop(&mut self) {
        if !self.accepted {
            self.control.cancel();
            let record = self
                .runtime
                .tasks
                .borrow_mut()
                .as_mut()
                .and_then(|tasks| tasks.records.remove(&self.control.id));
            drop(record);
        }
    }
}

/// Waits for `duration` without blocking a thread or the UI.
///
/// It works on the desktop and in the browser host, and the future is `Send` in both. A
/// shared timer thread drives it on the desktop, and `setTimeout` in a browser.
#[cfg(not(target_arch = "wasm32"))]
pub async fn sleep(duration: Duration) {
    futures_timer::Delay::new(duration).await;
}

/// A task executor with separate threads for futures and for blocking work.
///
/// The number of threads is fixed. Shutting it down does not wait for running work.
#[cfg(not(target_arch = "wasm32"))]
pub struct ThreadPoolExecutor {
    executor: Arc<async_executor::Executor<'static>>,
    shutdown: async_channel::Sender<()>,
    blocking: async_channel::Sender<BlockingJob>,
    stopping: Arc<AtomicBool>,
    _workers: Vec<std::thread::JoinHandle<()>>,
}
#[cfg(not(target_arch = "wasm32"))]
impl ThreadPoolExecutor {
    /// Creates a fixed number of async and blocking workers; both must be nonzero.
    pub fn new(async_workers: usize, blocking_workers: usize) -> Result<Self, std::io::Error> {
        if async_workers == 0 || blocking_workers == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "worker counts must be positive",
            ));
        }
        let executor = Arc::new(async_executor::Executor::new());
        let (shutdown, stop) = async_channel::unbounded::<()>();
        let (blocking, jobs) = async_channel::unbounded::<BlockingJob>();
        let stopping = Arc::new(AtomicBool::new(false));
        let mut pool = Self {
            executor: executor.clone(),
            shutdown,
            blocking,
            stopping: stopping.clone(),
            _workers: Vec::new(),
        };
        for i in 0..async_workers {
            let executor = executor.clone();
            let stop = stop.clone();
            pool._workers.push(
                std::thread::Builder::new()
                    .name(format!("rxui-async-{i}"))
                    .spawn(move || {
                        let _ = futures_lite::future::block_on(executor.run(stop.recv()));
                    })?,
            );
        }
        for i in 0..blocking_workers {
            let jobs = jobs.clone();
            let stopping = stopping.clone();
            pool._workers.push(
                std::thread::Builder::new()
                    .name(format!("rxui-blocking-{i}"))
                    .spawn(move || {
                        while let Ok(job) = futures_lite::future::block_on(jobs.recv()) {
                            if stopping.load(Ordering::Acquire) {
                                break;
                            }
                            job();
                        }
                    })?,
            );
        }
        Ok(pool)
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl TaskExecutor for ThreadPoolExecutor {
    fn spawn(&self, future: BackgroundFuture) -> Result<(), SpawnError> {
        self.executor.spawn(future).detach();
        Ok(())
    }
    fn spawn_blocking(&self, job: BlockingJob) -> Result<(), SpawnError> {
        self.blocking
            .try_send(job)
            .map_err(|_| SpawnError::Rejected("blocking pool is closed".into()))
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl Drop for ThreadPoolExecutor {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        self.shutdown.close();
        self.blocking.close();
    }
}

/// Starts tasks that end when one placement of a view is removed.
///
/// Take it from `ViewContext::task_scope` while the view is evaluated, and start the work in a
/// listener. Neither the scope nor a detached task keeps the view alive. A completion has no
/// source window, so capture a window or scroll placement if it needs one.
///
/// ```
/// # #[cfg(feature = "layout")] {
/// use rxui::prelude::*;
/// struct Page;
/// impl View for Page {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         let tasks = cx.task_scope();
///         button("Save").on_click(cx.listener(move |_, _, cx| {
///             let saving = tasks.spawn(cx, async { 42 }, |result, _| println!("{result:?}"));
///             if let Ok(task) = saving {
///                 task.detach();
///             }
///         }))
///     }
/// }
/// # }
/// ```
#[derive(Clone)]
pub struct TaskScope {
    mount: std::rc::Weak<crate::runtime::MountLife>,
    runtime: u64,
}
impl TaskScope {
    pub(crate) fn new(mount: std::rc::Weak<crate::runtime::MountLife>, runtime: u64) -> Self {
        Self { mount, runtime }
    }
    /// Starts a future; disposal suppresses even results already queued for delivery.
    pub fn spawn<R: Send + 'static>(
        &self,
        cx: &mut AppContext<'_>,
        future: impl Future<Output = R> + Send + 'static,
        completion: impl FnOnce(TaskResult<R>, &mut AppContext<'_>) + 'static,
    ) -> Result<Task, SpawnError> {
        self.start(cx, completion, Work::Future(Box::pin(future)))
    }
    /// Starts blocking work. Already running work cannot be forcibly interrupted.
    pub fn spawn_blocking<R: Send + 'static>(
        &self,
        cx: &mut AppContext<'_>,
        work: impl FnOnce() -> R + Send + 'static,
        completion: impl FnOnce(TaskResult<R>, &mut AppContext<'_>) + 'static,
    ) -> Result<Task, SpawnError> {
        self.start(cx, completion, Work::Blocking(Box::new(work)))
    }
    fn start<R: Send + 'static>(
        &self,
        cx: &mut AppContext<'_>,
        completion: impl FnOnce(TaskResult<R>, &mut AppContext<'_>) + 'static,
        work: Work<R>,
    ) -> Result<Task, SpawnError> {
        if cx.runtime.id != self.runtime {
            return Err(SpawnError::WrongRuntime);
        }
        let mount = self.mount.upgrade().ok_or(SpawnError::Disposed)?;
        if !cx.runtime.mount_live(mount.id) {
            return Err(SpawnError::Disposed);
        }
        start_scoped(cx.runtime, None, Some(self.mount.clone()), completion, work)
    }
}
