//! Messages from other threads.
//!
//! Each [`Sender`] has a queue of its own. The first message in an empty queue puts the queue into
//! the inbox of its thread and wakes it. Frames then empty the queues in turns, for a short time.
use crate::{
    entity::{Attached, Cx, WeakEntity},
    follow::new_id,
    value::{INBOX, Inbox},
};
use rustc_hash::FxHashMap;
use std::{
    cell::RefCell,
    collections::VecDeque,
    fmt,
    rc::Rc,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

/// How many messages of a sender can wait, unless it has another limit.
pub(crate) const LIMIT: usize = 65_536;
/// How long a frame handles messages. At 120 frames per second, this is a quarter of the time.
pub(crate) const FRAME_BUDGET: Duration = Duration::from_millis(2);
/// How many messages of one sender run before the next sender has its turn.
const TURN: usize = 64;
/// A queue with more room than this gives it back when it is empty.
const KEPT_ROOM: usize = 1024;

struct State<M> {
    messages: VecDeque<M>,
    is_open: bool,
    /// The UI thread knows that there are messages.
    is_announced: bool,
    /// A message did not fit since the queue was empty.
    is_full: bool,
}
struct Queue<M> {
    state: Mutex<State<M>>,
    limit: usize,
}
impl<M> Queue<M> {
    fn lock(&self) -> MutexGuard<'_, State<M>> {
        // No code of the application runs while it is locked.
        self.state.lock().expect("lock poisoned")
    }
    /// Takes the oldest message, and tells whether others wait.
    fn pop(&self) -> Option<(M, bool)> {
        let mut state = self.lock();
        let message = state.messages.pop_front()?;
        let more = !state.messages.is_empty();
        if !more {
            (state.is_announced, state.is_full) = (false, false);
            if state.messages.capacity() > KEPT_ROOM {
                state.messages = VecDeque::new();
            }
        }
        Some((message, more))
    }
}

/// Sends messages to an entity from any thread. See [`Cx::sender`].
pub struct Sender<M> {
    queue: Arc<Queue<M>>,
    id: u32,
    inbox: Arc<Inbox>,
}
impl<M> Clone for Sender<M> {
    fn clone(&self) -> Self {
        Self {
            queue: self.queue.clone(),
            id: self.id,
            inbox: self.inbox.clone(),
        }
    }
}
impl<M> fmt::Debug for Sender<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sender").finish_non_exhaustive()
    }
}
impl<M: Send> Sender<M> {
    /// Sends a message and wakes the thread of the entity. This never waits for that thread.
    ///
    /// Messages of a sender and its clones arrive in the order in which they were sent. There is no
    /// order between messages of two senders, or between a sender and a [`Writer`](crate::Writer).
    ///
    /// # Errors
    /// Returns the message if the entity is gone, or if too many messages wait already.
    pub fn send(&self, message: M) -> Result<(), SendError<M>> {
        let mut state = self.queue.lock();
        if !state.is_open {
            return Err(SendError::Closed(message));
        }
        if state.messages.len() >= self.queue.limit {
            let is_first = !std::mem::replace(&mut state.is_full, true);
            drop(state);
            if is_first {
                let limit = self.queue.limit;
                log::warn!("a sender refuses messages, because {limit} wait already");
            }
            return Err(SendError::Full(message));
        }
        state.messages.push_back(message);
        let is_new = !std::mem::replace(&mut state.is_announced, true);
        drop(state);
        if is_new {
            self.inbox.announce(self.id);
        }
        Ok(())
    }
}

/// Why [`Sender::send`] returns a message.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SendError<M> {
    /// As many messages wait as the sender may hold. Later there can be room again.
    Full(M),
    /// The entity is gone.
    Closed(M),
}
impl<M> fmt::Debug for SendError<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Full(_) => "Full(..)",
            Self::Closed(_) => "Closed(..)",
        })
    }
}
impl<M> fmt::Display for SendError<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Full(_) => "too many messages wait already",
            Self::Closed(_) => "the receiver of the messages is gone",
        })
    }
}
impl<M> std::error::Error for SendError<M> {}

/// When messages have to wait for the next frame.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct Deadline(std::time::Instant);
#[cfg(not(target_arch = "wasm32"))]
impl Deadline {
    fn after(budget: Duration) -> Self {
        Self(std::time::Instant::now() + budget)
    }
    fn is_over(&self) -> bool {
        std::time::Instant::now() >= self.0
    }
}
/// The clock of the standard library panics in a browser, so this is the clock of the page.
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub(crate) struct Deadline(f64);
#[cfg(all(target_arch = "wasm32", feature = "web"))]
impl Deadline {
    fn after(budget: Duration) -> Self {
        Self(crate::web::now() + budget.as_secs_f64())
    }
    fn is_over(&self) -> bool {
        crate::web::now() >= self.0
    }
}
/// Without a host for a page there is no clock, so this counts messages.
#[cfg(all(target_arch = "wasm32", not(feature = "web")))]
pub(crate) struct Deadline(std::cell::Cell<u32>);
#[cfg(all(target_arch = "wasm32", not(feature = "web")))]
impl Deadline {
    fn after(_: Duration) -> Self {
        Self(std::cell::Cell::new(4096))
    }
    fn is_over(&self) -> bool {
        self.0.set(self.0.get().saturating_sub(1));
        self.0.get() == 0
    }
}

/// The side of a [`Sender`] on the UI thread.
pub(crate) trait Deliver {
    /// Handles some messages, at least one if there is any. Returns whether others wait.
    fn deliver(&self, until: &Deadline) -> bool;
}
struct End<V, M, F> {
    queue: Arc<Queue<M>>,
    entity: WeakEntity<V>,
    f: F,
}
impl<V: 'static, M, F: Fn(&mut V, M, &mut Cx<'_, V>)> Deliver for End<V, M, F> {
    fn deliver(&self, until: &Deadline) -> bool {
        for _ in 0..TURN {
            // Without the entity, its `Closer` has emptied the queue.
            let Some(entity) = self.entity.upgrade() else {
                return false;
            };
            let Some((message, more)) = self.queue.pop() else {
                return false;
            };
            entity.update(|view, cx| (self.f)(view, message, cx));
            if !more {
                return false;
            }
            if until.is_over() {
                break;
            }
        }
        true
    }
}
thread_local! {
    static ENDS: RefCell<FxHashMap<u32, Rc<dyn Deliver>>> = RefCell::default();
    /// Senders with messages, in the order of their turns.
    static READY: RefCell<VecDeque<u32>> = const { RefCell::new(VecDeque::new()) };
}

/// Belongs to the entity, and closes the queue when that ends.
pub(crate) struct Closer<M> {
    queue: Arc<Queue<M>>,
    id: u32,
}
impl<M> Attached for Closer<M> {
    fn is_live(&self) -> bool {
        // Without a sender, this and the end are the only owners.
        Arc::strong_count(&self.queue) > 2 || !self.queue.lock().messages.is_empty()
    }
}
impl<M> Drop for Closer<M> {
    fn drop(&mut self) {
        let mut state = self.queue.lock();
        state.is_open = false;
        let messages = std::mem::take(&mut state.messages);
        drop(state);
        // The map is gone while the thread ends.
        let end = ENDS.try_with(|ends| ends.borrow_mut().remove(&self.id));
        // Both may run code of the application.
        drop((messages, end));
    }
}

pub(crate) fn sender<V: 'static, M: Send + 'static>(
    entity: WeakEntity<V>,
    limit: usize,
    f: impl Fn(&mut V, M, &mut Cx<'_, V>) + 'static,
) -> (Sender<M>, Closer<M>) {
    let queue = Arc::new(Queue {
        state: Mutex::new(State {
            messages: VecDeque::new(),
            is_open: true,
            is_announced: false,
            is_full: false,
        }),
        limit: limit.max(1),
    });
    let id = new_id();
    let end = Rc::new(End {
        queue: queue.clone(),
        entity,
        f,
    });
    ENDS.with_borrow_mut(|ends| ends.insert(id, end));
    let closer = Closer {
        queue: queue.clone(),
        id,
    };
    let inbox = INBOX.with(Arc::clone);
    (Sender { queue, id, inbox }, closer)
}

/// Something else than a sender whose turn comes after [`Inbox::announce`] with its number.
pub(crate) fn add_end(id: u32, end: Rc<dyn Deliver>) {
    ENDS.with_borrow_mut(|ends| ends.insert(id, end));
}
pub(crate) fn has_end(id: u32) -> bool {
    ENDS.with_borrow(|ends| ends.contains_key(&id))
}
/// Returns whether it was there.
pub(crate) fn remove_end(id: u32) -> bool {
    // The map is gone while the thread ends.
    let end = ENDS.try_with(|ends| ends.borrow_mut().remove(&id));
    // Dropping it may run code of the application.
    end.is_ok_and(|end| end.is_some())
}
/// Whether messages wait that an earlier frame had no time for.
pub(crate) fn is_waiting() -> bool {
    READY.with_borrow(|ready| !ready.is_empty())
}
/// Notes senders that announced messages.
pub(crate) fn add_ready(ids: Vec<u32>) {
    READY.with_borrow_mut(|ready| ready.extend(ids));
}
/// Handles messages until none is left or the time is over.
pub(crate) fn deliver(budget: Duration) {
    if !is_waiting() {
        return;
    }
    let until = Deadline::after(budget);
    // The sender stays the first one while it runs, so its rest is not lost after a panic.
    while let Some(id) = READY.with_borrow(|ready| ready.front().copied()) {
        let end = ENDS.with_borrow(|ends| ends.get(&id).cloned());
        let more = end.is_some_and(|end| end.deliver(&until));
        READY.with_borrow_mut(|ready| {
            ready.pop_front();
            if more {
                ready.push_back(id);
            }
        });
        if until.is_over() {
            return;
        }
    }
}
