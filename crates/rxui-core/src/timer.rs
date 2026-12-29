//! Calls after some time, see [`crate::Cx::after`].
//!
//! The thread has one clock, which the host or a test moves with [`crate::Window::set_time`]. Timers
//! that are due run together with messages, before the bindings of a frame.
use crate::entity::Attached;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    fmt,
    rc::Rc,
    time::Duration,
};

/// Waits inside a future without blocking a worker or the UI thread.
///
/// Use this with [`Cx::spawn`](crate::Cx::spawn) or [`Cx::spawn_local`](crate::Cx::spawn_local).
/// The wait starts on the first poll. Zero completes immediately. Dropping the future
/// cancels the timer. In browsers a positive delay rounds up to whole milliseconds
/// and a hidden tab can wait longer.
///
/// This uses real time. For a callback driven by [`TestUi::advance`](crate::TestUi::advance),
/// use [`Cx::after`](crate::Cx::after).
#[cfg(any(not(target_arch = "wasm32"), feature = "web", feature = "dom"))]
pub async fn sleep(mut duration: Duration) {
    // Browsers take signed 32-bit milliseconds. The same limit keeps the deadline
    // representable on native platforms even for Duration::MAX.
    const LIMIT: Duration = Duration::from_millis(i32::MAX as u64);
    while !duration.is_zero() {
        let delay = duration.min(LIMIT);
        duration -= delay;
        #[cfg(target_arch = "wasm32")]
        let delay = Duration::from_millis(
            delay.as_secs() * 1000 + u64::from(delay.subsec_nanos().div_ceil(1_000_000)),
        );
        futures_timer::Delay::new(delay).await;
    }
}

type Key = (Duration, u64);
thread_local! {
    // Pages without timers can skip the B-tree removal code.
    #[cfg(target_arch="wasm32")]
    static RUN_TIMERS: Cell<fn()> = const { Cell::new(|| {}) };
    /// What the first call of [`set_now`] got. Before it, the clock stands still.
    static START: Cell<Option<Duration>> = const { Cell::new(None) };
    /// Time since then.
    static ELAPSED: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    /// By the elapsed time at which they are due.
    static TIMERS: RefCell<BTreeMap<Key, Rc<dyn Fn()>>> = const { RefCell::new(BTreeMap::new()) };
}

/// Something that happens later, work beside the UI thread, or a [`Reaction`](crate::Reaction).
/// Dropping it ends it, so a new one in the same field replaces the old one.
///
/// After that, the function for the end does not run. A future is dropped before its next step.
/// Blocking work that runs already goes on, and its result is dropped.
///
/// A task belongs to the thread of its entity:
///
/// ```compile_fail
/// # extern crate rxui_core as rxui;
/// fn send(_: impl Send) {}
/// fn cancel_elsewhere(task: rxui::Task) {
///     send(task);
/// }
/// ```
#[must_use = "dropping it ends it"]
pub struct Task(Work, OfThread);
/// What it names is known only to the thread that started it.
type OfThread = std::marker::PhantomData<Rc<()>>;
enum Work {
    Timer(Key),
    /// See [`crate::tasks`].
    Job(u64),
    Reaction(u64),
}
impl fmt::Debug for Task {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Task")
    }
}
impl Task {
    pub(crate) fn of_reaction(key: u64) -> Self {
        Self(Work::Reaction(key), OfThread::default())
    }
    pub(crate) fn job(id: u64) -> Self {
        Self(Work::Job(id), OfThread::default())
    }
    /// Lets it go on until its entity ends.
    pub fn detach(self) {
        std::mem::forget(self);
    }
}
impl Drop for Task {
    fn drop(&mut self) {
        match self.0 {
            Work::Timer(key) => cancel(key),
            Work::Job(id) => {
                crate::send::remove_end(id);
            }
            Work::Reaction(key) => crate::react::end(key),
        }
    }
}
/// Belongs to the entity, and ends the timer with it.
pub(crate) struct End(Key);
impl Attached for End {
    fn is_live(&self) -> bool {
        // The numbers in the keys never repeat while a timer waits.
        TIMERS.with_borrow(|t| t.contains_key(&self.0))
    }
}
impl Drop for End {
    fn drop(&mut self) {
        cancel(self.0);
    }
}
fn cancel(key: Key) {
    // The map is gone while the thread ends.
    let f = TIMERS.try_with(|t| t.borrow_mut().remove(&key));
    // This may run code of the application.
    drop(f);
}

pub(crate) fn after(time: Duration, f: Rc<dyn Fn()>) -> (Task, End) {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    set_now(Duration::from_secs_f64(crate::web::now()));
    #[cfg(all(target_arch = "wasm32", feature = "dom", not(feature = "web")))]
    crate::dom::tick();
    #[cfg(target_arch = "wasm32")]
    RUN_TIMERS.set(fire);
    let key = (ELAPSED.get().saturating_add(time), crate::follow::new_key());
    TIMERS.with_borrow_mut(|t| t.insert(key, f));
    // Any code of a page can call this, and no event loop looks afterwards.
    #[cfg(target_arch = "wasm32")]
    crate::value::wake();
    (Task(Work::Timer(key), OfThread::default()), End(key))
}
/// Moves the clock. It never goes back.
pub(crate) fn set_now(now: Duration) {
    let start = START.get().unwrap_or(now);
    START.set(Some(start));
    ELAPSED.set(ELAPSED.get().max(now.saturating_sub(start)));
}
/// The time used for timer deadlines, relative to the first host tick.
pub(crate) fn elapsed() -> Duration {
    ELAPSED.get()
}
/// The last time that the clock got.
pub(crate) fn now() -> Duration {
    START.get().unwrap_or_default() + ELAPSED.get()
}
/// When the next timer is due.
pub(crate) fn next() -> Option<Duration> {
    let (at, _) = TIMERS.with_borrow(|t| t.first_key_value().map(|(key, _)| *key))?;
    START.get().unwrap_or_default().checked_add(at)
}
/// Whether a timer waits for a frame.
pub(crate) fn is_due() -> bool {
    TIMERS.with_borrow(|t| {
        t.first_key_value()
            .is_some_and(|(key, _)| key.0 <= ELAPSED.get())
    })
}
/// Runs the timers that are due. Those that begin meanwhile have to wait, also without a time.
pub(crate) fn run_due() {
    #[cfg(target_arch = "wasm32")]
    RUN_TIMERS.get()();
    #[cfg(not(target_arch = "wasm32"))]
    fire();
}
fn fire() {
    if !is_due() {
        return;
    }
    let end = (ELAPSED.get(), crate::follow::new_key());
    loop {
        // One of them can cancel others.
        let first = TIMERS.with_borrow_mut(|t| {
            let first = t.first_entry().filter(|e| *e.key() < end)?;
            Some(first.remove())
        });
        match first {
            Some(f) => f(),
            None => return,
        }
    }
}
