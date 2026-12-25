//! Values that elements follow.
use crate::follow::{
    self, Derive, DeriveSlot, Follow, Followed, attach_derive, count_set, prepare_derives,
    request_sweep, run_derives,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    fmt,
    rc::{Rc, Weak},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

struct Inner<T> {
    follow: Follow,
    value: RefCell<T>,
}
impl<T> Followed for Inner<T> {
    fn follow(&self) -> &Follow {
        &self.follow
    }
}

/// A value that elements can follow.
///
/// A clone is another handle to the same value. The value belongs to its thread; see
/// [`Value::writer`] for others.
pub struct Value<T>(Rc<Inner<T>>);
impl<T> Clone for Value<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<T: fmt::Debug> fmt::Debug for Value<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Value").field(&self.0.value).finish()
    }
}
impl<T: Default + 'static> Default for Value<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}
impl<T: 'static> Value<T> {
    /// Makes a value without followers.
    pub fn new(value: T) -> Self {
        Self(Rc::new(Inner {
            follow: Follow::new(),
            value: RefCell::new(value),
        }))
    }
    /// Returns a copy. A binding or a part that calls this follows the value.
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.with(T::clone)
    }
    /// Reads the value in place, like [`Self::get`].
    ///
    /// # Panics
    /// If `f` sets the same value.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        if self.0.follow.read() {
            request_sweep(self.0.clone());
        }
        f(&self.0.value.borrow())
    }
    /// Changes the value at once. Its followers run once, in the next frame. Nothing happens if
    /// the value is equal to the last one.
    pub fn set(&self, value: T)
    where
        T: PartialEq,
    {
        let mut old = self.0.value.borrow_mut();
        if *old != value {
            let old = std::mem::replace(&mut *old, value);
            count_set();
            self.0.follow.changed();
            // Dropping it may run code of the application, which may read this value.
            drop(old);
        }
    }
    /// Changes the value in place. It counts as changed in any case.
    pub fn update<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let result = f(&mut self.0.value.borrow_mut());
        count_set();
        self.0.follow.changed();
        result
    }
    /// Computes a property from the value. The element changes only if the result differs.
    pub fn map<R: 'static>(&self, f: impl Fn(&T) -> R + 'static) -> Map<R> {
        let value = self.clone();
        Map(Rc::new(move || value.with(&f)))
    }
    /// Returns a handle for other threads.
    pub fn writer(&self) -> Writer<T>
    where
        T: PartialEq + Send,
    {
        let slot = Arc::new(Slot {
            newest: Mutex::new(None),
            queued: AtomicBool::new(false),
        });
        let id = follow::new_id();
        let end: Rc<dyn Drain> = Rc::new(WriterEnd {
            slot: slot.clone(),
            value: Rc::downgrade(&self.0),
        });
        WRITERS.with_borrow_mut(|writers| {
            // Ends of writers or values that are gone stay until the map has doubled.
            if writers.len() == writers.capacity() {
                writers.retain(|_, end| end.is_live());
            }
            writers.insert(id, end);
        });
        Writer {
            slot,
            id,
            inbox: INBOX.with(Arc::clone),
        }
    }
    #[cfg(test)]
    pub(crate) fn followers(&self) -> usize {
        self.0.follow.len()
    }
}

/// A property that is computed from values. See [`Value::map`].
pub struct Map<T>(pub(crate) Rc<dyn Fn() -> T>);
impl<T> fmt::Debug for Map<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Map")
    }
}

/// Several values that give one property, as in `(&a, &b).map(|a, b| a + b)`.
pub trait Values<F, R> {
    /// Computes a property from all values.
    fn map(self, f: F) -> Map<R>;
}
impl<A: 'static, B: 'static, R: 'static, F: Fn(&A, &B) -> R + 'static> Values<F, R>
    for (&Value<A>, &Value<B>)
{
    fn map(self, f: F) -> Map<R> {
        let (a, b) = (self.0.clone(), self.1.clone());
        Map(Rc::new(move || a.with(|a| b.with(|b| f(a, b)))))
    }
}
impl<A: 'static, B: 'static, C: 'static, R: 'static, F: Fn(&A, &B, &C) -> R + 'static> Values<F, R>
    for (&Value<A>, &Value<B>, &Value<C>)
{
    fn map(self, f: F) -> Map<R> {
        let (a, b, c) = (self.0.clone(), self.1.clone(), self.2.clone());
        Map(Rc::new(move || {
            a.with(|a| b.with(|b| c.with(|c| f(a, b, c))))
        }))
    }
}

/// A value that is computed from others. See [`derive()`].
pub struct Derived<T> {
    value: Value<T>,
    slot: Rc<DeriveSlot>,
}
impl<T> Clone for Derived<T> {
    fn clone(&self) -> Self {
        Self {
            value: self.value.clone(),
            slot: self.slot.clone(),
        }
    }
}
impl<T: fmt::Debug> fmt::Debug for Derived<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Derived").field(&self.value.0.value).finish()
    }
}
struct DeriveNode<T, F> {
    value: Weak<Inner<T>>,
    slot: Rc<DeriveSlot>,
    f: F,
}
impl<T: PartialEq + 'static, F: Fn() -> T> Derive for DeriveNode<T, F> {
    fn run(&self) {
        if let Some(value) = self.value.upgrade() {
            let new = self.slot.track(&self.f);
            let mut old = value.value.borrow_mut();
            if *old != new {
                let old = std::mem::replace(&mut *old, new);
                value.follow.changed();
                drop(old);
            }
        }
    }
}
/// Computes a value from others. It runs again after one of them changed, and its followers run
/// only if the result differs.
pub fn derive<T: PartialEq + 'static>(f: impl Fn() -> T + 'static) -> Derived<T> {
    prepare_derives();
    let slot = Rc::new(DeriveSlot::new());
    let value = Value::new(slot.track(&f));
    let node = Rc::new(DeriveNode {
        value: Rc::downgrade(&value.0),
        slot: slot.clone(),
        f,
    });
    attach_derive(&value.0.follow, &slot, node);
    Derived { value, slot }
}
impl<T: 'static> Derived<T> {
    /// Returns a copy that contains all changes so far.
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.with(T::clone)
    }
    /// Reads the value in place, like [`Self::get`].
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.slot.read();
        self.value.with(f)
    }
    /// Computes a property from the value.
    pub fn map<R: 'static>(&self, f: impl Fn(&T) -> R + 'static) -> Map<R> {
        let value = self.clone();
        Map(Rc::new(move || value.with(&f)))
    }
}

struct Slot<T> {
    newest: Mutex<Option<T>>,
    queued: AtomicBool,
}
trait Drain {
    fn drain(&self);
    fn is_live(&self) -> bool;
}
struct WriterEnd<T> {
    slot: Arc<Slot<T>>,
    value: Weak<Inner<T>>,
}
impl<T: PartialEq + 'static> Drain for WriterEnd<T> {
    fn drain(&self) {
        // Cleared first, so a write that comes now queues again.
        self.slot.queued.store(false, Ordering::SeqCst);
        let newest = self.slot.newest.lock().expect("lock poisoned").take();
        if let (Some(new), Some(value)) = (newest, self.value.upgrade()) {
            Value(value).set(new);
        }
    }
    fn is_live(&self) -> bool {
        // The other owners of the slot are writers.
        self.value.strong_count() > 0
            && (Arc::strong_count(&self.slot) > 1 || self.slot.queued.load(Ordering::SeqCst))
    }
}
type Waker = Arc<dyn Fn() + Send + Sync>;
#[derive(Default)]
struct Inbox {
    queued: Mutex<Vec<u32>>,
    woken: AtomicBool,
    waker: Mutex<Option<Waker>>,
}
thread_local! {
    static INBOX: Arc<Inbox> = Arc::default();
    static WRITERS: RefCell<HashMap<u32, Rc<dyn Drain>>> = RefCell::default();
}

/// Sets a [`Value`] from any thread. Only the newest value counts.
pub struct Writer<T> {
    slot: Arc<Slot<T>>,
    id: u32,
    inbox: Arc<Inbox>,
}
impl<T> Clone for Writer<T> {
    fn clone(&self) -> Self {
        Self {
            slot: self.slot.clone(),
            id: self.id,
            inbox: self.inbox.clone(),
        }
    }
}
impl<T> fmt::Debug for Writer<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Writer").finish_non_exhaustive()
    }
}
impl<T: Send> Writer<T> {
    /// Replaces the value in the next frame. The thread of the value wakes once per frame.
    pub fn set(&self, value: T) {
        *self.slot.newest.lock().expect("lock poisoned") = Some(value);
        if self.slot.queued.swap(true, Ordering::SeqCst) {
            return;
        }
        self.inbox
            .queued
            .lock()
            .expect("lock poisoned")
            .push(self.id);
        if !self.inbox.woken.swap(true, Ordering::SeqCst) {
            let waker = self.inbox.waker.lock().expect("lock poisoned").clone();
            if let Some(wake) = waker {
                wake();
            }
        }
    }
}
/// Sets the function that wakes this thread when a [`Writer`] has something. Any thread may
/// call it.
pub fn set_waker(wake: impl Fn() + Send + Sync + 'static) {
    INBOX.with(|inbox| *inbox.waker.lock().expect("lock poisoned") = Some(Arc::new(wake)));
}
/// Wakes this thread for a change that did not come from a [`Writer`]. In a browser, any code of
/// the page can set a value, and no event loop looks afterwards what changed.
#[cfg(target_arch = "wasm32")]
pub(crate) fn wake() {
    let waker = INBOX.with(|inbox| {
        let is_first = !inbox.woken.swap(true, Ordering::SeqCst);
        is_first.then(|| inbox.waker.lock().expect("lock poisoned").clone())
    });
    if let Some(Some(wake)) = waker {
        wake();
    }
}
/// Whether a writer waits.
pub(crate) fn is_written() -> bool {
    INBOX.with(|i| i.woken.load(Ordering::SeqCst))
}
/// Applies what writers sent, and brings derived values up to date.
pub(crate) fn settle_values() {
    let queued = INBOX.with(|inbox| {
        inbox.woken.store(false, Ordering::SeqCst);
        std::mem::take(&mut *inbox.queued.lock().expect("lock poisoned"))
    });
    for id in queued {
        let end = WRITERS.with_borrow(|w| w.get(&id).cloned());
        if let Some(end) = end {
            end.drain();
        }
    }
    run_derives();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn derived_values_are_current_and_run_once() {
        let runs = Rc::new(Cell::new(0));
        let a = Value::new(1);
        let double = derive({
            let a = a.clone();
            move || a.get() * 2
        });
        let sum = derive({
            let (a, double, runs) = (a.clone(), double.clone(), runs.clone());
            move || {
                runs.set(runs.get() + 1);
                a.get() + double.get()
            }
        });
        assert_eq!((sum.get(), runs.get()), (3, 1));
        a.set(2);
        a.set(3);
        assert_eq!((sum.get(), runs.get()), (9, 2));
        assert_eq!((sum.get(), runs.get()), (9, 2));
    }
    #[test]
    fn a_derived_value_follows_what_it_read_last() {
        let (which, a, b) = (Value::new(true), Value::new(1), Value::new(2));
        let runs = Rc::new(Cell::new(0));
        let chosen = derive({
            let (which, a, b, runs) = (which.clone(), a.clone(), b.clone(), runs.clone());
            move || {
                runs.set(runs.get() + 1);
                if which.get() { a.get() } else { b.get() }
            }
        });
        which.set(false);
        assert_eq!(chosen.get(), 2);
        let before = runs.get();
        a.set(9);
        assert_eq!((chosen.get(), runs.get()), (2, before));
        b.set(7);
        assert_eq!((chosen.get(), runs.get()), (7, before + 1));
    }
    #[test]
    fn a_derived_value_ends_with_its_last_handle() {
        let a = Value::new(1);
        let guard = Rc::new(());
        let derived = derive({
            let (a, guard) = (a.clone(), guard.clone());
            move || {
                let _ = &guard;
                a.get()
            }
        });
        assert_eq!(Rc::strong_count(&guard), 2);
        drop(derived);
        assert_eq!(Rc::strong_count(&guard), 1);
        a.set(2);
        run_derives();
    }
    #[test]
    fn a_writer_keeps_the_newest_value_and_wakes_once() {
        use std::sync::atomic::AtomicUsize;
        let value = Value::new(0);
        let wakes = Arc::new(AtomicUsize::new(0));
        set_waker({
            let wakes = wakes.clone();
            move || {
                wakes.fetch_add(1, Ordering::SeqCst);
            }
        });
        let writer = value.writer();
        for round in 1..=2 {
            let writer = writer.clone();
            std::thread::spawn(move || (1..=1000).for_each(|i| writer.set(i * round)))
                .join()
                .unwrap();
            assert!(is_written());
            settle_values();
            assert_eq!(value.get(), 1000 * round);
            assert_eq!(wakes.load(Ordering::SeqCst), round as usize);
        }
    }
}
