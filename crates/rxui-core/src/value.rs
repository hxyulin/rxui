//! Sources that elements follow.
use crate::{
    animation,
    follow::{
        self, Derive, DeriveSlot, Follow, Followed, attach_derive, prepare_queues, request_sweep,
    },
    hot,
    list::{DerivedList, ListValue, Row, RowId, derive_rows},
    react,
    record::Site,
    seal::{Sealed, identity},
    selection::{MultiSelection, Selection},
    send, timer, trace,
};
use std::{
    cell::{Cell, Ref, RefCell, RefMut},
    collections::HashMap,
    fmt,
    hash::Hash,
    rc::{Rc, Weak},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

// An edit can have changed the value even when its callback unwinds.
struct Edit<'a>(&'a Follow, Site);
impl Drop for Edit<'_> {
    fn drop(&mut self) {
        self.0.written_at(self.1);
    }
}

struct Inner<T> {
    follow: Follow,
    value: RefCell<T>,
    // Shared by all writers, without keeping an idle slot alive after a sweep.
    writer: Cell<std::sync::Weak<Slot<T>>>,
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
///
/// **`==` compares the handles, not the content:** two values are equal if they are clones of the same
/// one. So a struct with values can be the item of a [dialog](crate::Ui::dialog), and a key of a map.
/// `Rc` differs here. To compare the content, write `a.get() == b.get()`.
///
/// ```
/// # extern crate rxui_core as rxui;
/// use rxui::Value;
/// let (a, b) = (Value::new(1), Value::new(1));
/// assert!(a == a.clone() && a != b);
/// assert!(a.get() == b.get());
/// ```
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
identity! {
    <T> Value<T>: |v: &Self| Rc::as_ptr(&v.0);
    <T> Derived<T>: |v: &Self| Rc::as_ptr(&v.value.0);
}
impl<T: Default + 'static> Default for Value<T> {
    #[cfg_attr(feature = "devtools", track_caller)]
    fn default() -> Self {
        Self::new(T::default())
    }
}
impl<T: 'static> Value<T> {
    /// Makes a value without followers.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn new(value: T) -> Self {
        let inner = Rc::new(Inner {
            follow: Follow::new(),
            value: RefCell::new(value),
            writer: Cell::default(),
        });
        trace::note_source::<Self>(&inner);
        Self(inner)
    }
    /// Returns a copy. A binding or a part that calls this follows the value.
    #[cfg_attr(debug_assertions, track_caller)]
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
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        if self.0.follow.read() {
            request_sweep(self.0.clone());
        }
        f(&read_in(&self.0.value))
    }
    /// Changes the value at once. Its followers run once, in the next frame. Nothing happens if
    /// the value is equal to the last one.
    #[cfg_attr(any(debug_assertions, feature = "devtools"), track_caller)]
    pub fn set(&self, value: T)
    where
        T: PartialEq,
    {
        let mut old = change_in(&self.0.value);
        if *old != value {
            let retired = std::mem::replace(&mut *old, value);
            drop(old);
            self.0.follow.written();
            // Dropping it may run code of the application, which may read this value.
            drop(retired);
        }
    }
    /// Changes the value in place. It counts as changed in any case. Only
    /// [`Self::set`] compares.
    ///
    /// # Panics
    /// If `f` reads or sets the same value.
    #[cfg_attr(any(debug_assertions, feature = "devtools"), track_caller)]
    pub fn update<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let _edit = Edit(&self.0.follow, Site::here());
        f(&mut change_in(&self.0.value))
    }
    /// Returns the value and leaves the default one, as [`Option::take`] does. Nothing changes if it
    /// is the default one already.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// # use rxui::Value;
    /// let question = Value::new(Some("Delete?"));
    /// assert_eq!(question.take(), Some("Delete?"));
    /// assert_eq!(question.get(), None);
    /// ```
    #[cfg_attr(any(debug_assertions, feature = "devtools"), track_caller)]
    pub fn take(&self) -> T
    where
        T: Default + PartialEq,
    {
        let default = T::default();
        let mut now = change_in(&self.0.value);
        let is_changed = *now != default;
        let taken = std::mem::replace(&mut *now, default);
        drop(now);
        if is_changed {
            self.0.follow.written();
        }
        taken
    }
    /// Computes another value from this one, see [`derive()`].
    #[track_caller]
    pub fn derive<R: PartialEq + 'static>(&self, f: impl Fn(&T) -> R + 'static) -> Derived<R> {
        let value = self.clone();
        derive(move || value.with(&f))
    }
    /// Returns a handle for other threads. All writers of this value share the newest update.
    /// If each message counts, use
    /// [`Cx::sender`](crate::Cx::sender).
    pub fn writer(&self) -> Writer<T>
    where
        T: PartialEq + Send,
    {
        let weak = self.0.writer.take();
        // An in-progress drain can keep the slot alive after a sweep removed
        // its registry entry. A destructor may ask for another writer then.
        let slot = if let Some(slot) = weak.upgrade()
            && WRITERS.with_borrow(|writers| writers.contains_key(&slot.id))
        {
            self.0.writer.set(weak);
            slot
        } else {
            self.register_writer()
        };
        Writer {
            slot,
            inbox: INBOX.with(Arc::clone),
        }
    }
    fn register_writer(&self) -> Arc<Slot<T>>
    where
        T: PartialEq + Send,
    {
        let slot = Arc::new(Slot {
            id: follow::new_key(),
            newest: Mutex::new(None),
            #[cfg(feature = "devtools")]
            site: Mutex::new(None),
            queued: AtomicBool::new(false),
        });
        self.0.writer.set(Arc::downgrade(&slot));
        let end: Rc<dyn Drain> = Rc::new(WriterEnd {
            slot: slot.clone(),
            value: Rc::downgrade(&self.0),
        });
        #[cfg(target_arch = "wasm32")]
        RUN_WRITERS.set(drain_writers);
        let mut retired = Vec::new();
        WRITERS.with_borrow_mut(|writers| {
            // Ends of writers or values that are gone stay until the map has doubled.
            if writers.len() == writers.capacity() {
                retired.extend(
                    writers
                        .extract_if(|_, end| !end.is_live())
                        .map(|(_, end)| end),
                );
            }
            writers.insert(slot.id, end)
        });
        slot
    }
    /// A copy, without following the value.
    pub(crate) fn now(&self) -> T
    where
        T: Clone,
    {
        self.0.value.borrow().clone()
    }
    /// The same for all handles of a value.
    pub(crate) fn address(&self) -> *const () {
        Rc::as_ptr(&self.0).cast()
    }
    pub(crate) fn downgrade(&self) -> WeakValue<T> {
        WeakValue(Rc::downgrade(&self.0))
    }
    #[cfg(test)]
    pub(crate) fn followers(&self) -> usize {
        self.0.follow.len()
    }
}

impl Value<bool> {
    /// Changes `true` to `false`, and `false` to `true`.
    #[cfg_attr(any(debug_assertions, feature = "devtools"), track_caller)]
    pub fn toggle(&self) {
        self.update(|is_on| *is_on = !*is_on);
    }
}

/// Reads the content of a value or a list, unless a function of the application changes it now.
#[cfg_attr(debug_assertions, track_caller)]
pub(crate) fn read_in<T>(content: &RefCell<T>) -> Ref<'_, T> {
    match content.try_borrow() {
        Ok(content) => content,
        Err(_) => refuse("reads a value or a list inside of its own `update`"),
    }
}
/// Like [`read_in`], for a change.
#[cfg_attr(debug_assertions, track_caller)]
pub(crate) fn change_in<T>(content: &RefCell<T>) -> RefMut<'_, T> {
    match content.try_borrow_mut() {
        Ok(content) => content,
        Err(_) => refuse("changes a value or a list inside of its own `with` or `update`"),
    }
}
#[cold]
#[cfg_attr(debug_assertions, track_caller)]
fn refuse(what: &str) -> ! {
    panic!("this {what}. Do it before or after that call")
}

/// Does not keep the value.
pub(crate) struct WeakValue<T>(Weak<Inner<T>>);
impl<T> WeakValue<T> {
    pub fn upgrade(&self) -> Option<Value<T>> {
        self.0.upgrade().map(Value)
    }
    pub fn address(&self) -> *const () {
        self.0.as_ptr().cast()
    }
}

/// Something that can be followed: a [`Value`], a [`Derived`], a list or a
/// [`Selection`](crate::Selection).
pub trait Source: Sealed + Clone + 'static {
    /// What a function gets to read.
    type Item: ?Sized;
    /// Reads it in place. What runs now follows it.
    fn with<R>(&self, f: impl FnOnce(&Self::Item) -> R) -> R;
}
impl<T: 'static> Source for Value<T> {
    type Item = T;
    fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.with(f)
    }
}
impl<T: 'static> Source for Derived<T> {
    type Item = T;
    fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.with(f)
    }
}
impl<T: 'static> Source for ListValue<T> {
    type Item = [Row<T>];
    fn with<R>(&self, f: impl FnOnce(&[Row<T>]) -> R) -> R {
        self.with(f)
    }
}
impl<T: 'static> Source for DerivedList<T> {
    type Item = [Row<T>];
    fn with<R>(&self, f: impl FnOnce(&[Row<T>]) -> R) -> R {
        self.with(f)
    }
}
impl Source for Selection {
    type Item = Option<RowId>;
    fn with<R>(&self, f: impl FnOnce(&Option<RowId>) -> R) -> R {
        f(&self.get())
    }
}
impl Source for MultiSelection {
    type Item = [RowId];
    fn with<R>(&self, f: impl FnOnce(&[RowId]) -> R) -> R {
        f(&self.get())
    }
}

/// Two to four sources that give one value, as in `(&a, &b).derive(|a, b| a + b)`. The function gets
/// references. For others, use
/// [`derive()`].
/// Only RXUI implements it.
pub trait Sources<F, R>: Sealed {
    /// Computes a value from all of them, see [`derive()`].
    fn derive(self, f: F) -> Derived<R>;
}
macro_rules! sources {
    ($($source:ident $name:ident),*) => {
        impl<$($source: Source,)*> Sealed for ($(&$source,)*) {}
        impl<$($source: Source,)* R, F> Sources<F, R> for ($(&$source,)*)
        where
            R: PartialEq + 'static,
            F: Fn($(&$source::Item),*) -> R + 'static,
        {
            #[track_caller]
            fn derive(self, f: F) -> Derived<R> {
                let ($($name,)*) = self;
                $(let $name = $name.clone();)*
                derive(move || sources!(@read [$($name)*] f $($name)*))
            }
        }
    };
    (@read [] $f:ident $($name:ident)*) => { $f($($name),*) };
    (@read [$first:ident $($rest:ident)*] $f:ident $($name:ident)*) => {
        $first.with(|$first| sources!(@read [$($rest)*] $f $($name)*))
    };
}
sources!(A a, B b);
sources!(A a, B b, C c);
sources!(A a, B b, C c, D d);

/// A value that is computed from others. See [`derive()`]. `==` compares the handles, as for a
/// [`Value`].
pub struct Derived<T> {
    value: Value<T>,
    slot: Rc<DeriveSlot>,
}
#[cfg(any(debug_assertions, all(target_arch = "wasm32", feature = "dom")))]
impl<T> Value<T> {
    pub(crate) fn changes(&self) -> u32 {
        self.0.follow.changes()
    }
}
#[cfg(debug_assertions)]
impl<T> Derived<T> {
    pub(crate) fn changes(&self) -> u32 {
        self.value.changes()
    }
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
    fn busy(&self) -> bool {
        self.value
            .upgrade()
            .is_some_and(|value| value.value.try_borrow_mut().is_err())
    }
    fn run(&self) {
        if let Some(value) = self.value.upgrade() {
            let new = self.slot.track(|| hot::call(&self.f));
            let mut old = value.value.borrow_mut();
            if *old != new {
                let retired = std::mem::replace(&mut *old, new);
                drop(old);
                value.follow.changed_at(value.follow.info.made());
                drop(retired);
            }
        }
    }
}
/// Computes a value from others. It runs again after one of them changed, and its followers run
/// only if the result differs.
///
/// For a fixed number of sources, `value.derive(f)` and `(&a, &b).derive(f)` are shorter. If only
/// one element needs the result, a binding such as
/// [`bind_width`](crate::Element::bind_width) needs no derived value.
///
/// `f` should read values. If it reads an entity that is being updated, the derived value keeps its
/// last result until the update ends. Debug builds warn if it is read before that.
#[track_caller]
pub fn derive<T: PartialEq + 'static>(f: impl Fn() -> T + 'static) -> Derived<T> {
    prepare_queues();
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
    /// Returns the latest result. During a nested read the outer result stays visible.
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
    /// Computes another value from this one, see [`derive()`].
    #[track_caller]
    pub fn derive<R: PartialEq + 'static>(&self, f: impl Fn(&T) -> R + 'static) -> Derived<R> {
        let value = self.clone();
        derive(move || value.with(&f))
    }
}

impl<T: Clone + PartialEq + 'static> Value<Vec<T>> {
    /// Makes a list from the vector. `key` names each item: a row stays the same row as long as the
    /// vector has an item with its key, and only a row whose item differs runs its bindings again. Of
    /// items with equal keys, only the first can stay.
    ///
    /// Each change compares and may clone all items. So a [`ListValue`] suits a list that changes
    /// often or has many rows. Call this for a field or in `build`. In a part, each run makes new
    /// rows.
    #[track_caller]
    pub fn derive_list_by<K: Hash + Eq>(&self, key: impl Fn(&T) -> K + 'static) -> DerivedList<T> {
        derive_rows(self, key)
    }
}
impl<T: Clone + PartialEq + 'static> Derived<Vec<T>> {
    /// Makes a list from the vector, see [`Value::derive_list_by`].
    #[track_caller]
    pub fn derive_list_by<K: Hash + Eq>(&self, key: impl Fn(&T) -> K + 'static) -> DerivedList<T> {
        derive_rows(self, key)
    }
}

struct Slot<T> {
    id: u64,
    newest: Mutex<Option<T>>,
    /// Where the writer was called last.
    #[cfg(feature = "devtools")]
    site: Mutex<Option<Site>>,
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
            #[cfg(feature = "devtools")]
            let _sent = trace::sent_at(self.slot.site.lock().expect("lock poisoned").take());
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
pub(crate) struct Inbox {
    /// Writers with a value.
    queued: Mutex<Vec<u64>>,
    /// Senders with messages.
    announced: Mutex<Vec<u64>>,
    woken: AtomicBool,
    waker: Mutex<Option<Waker>>,
}
impl Inbox {
    fn wake(&self) {
        if !self.woken.swap(true, Ordering::SeqCst) {
            #[cfg(all(target_arch = "wasm32", feature = "dom"))]
            crate::dom::wake();
            let waker = self.waker.lock().expect("lock poisoned").clone();
            if let Some(wake) = waker {
                wake();
            }
        }
    }
    /// Forgets that somebody woke this thread, unless a writer or a sender waits.
    #[cfg(target_arch = "wasm32")]
    fn rest(&self) {
        let is_empty = |list: &Mutex<Vec<u64>>| list.lock().expect("lock poisoned").is_empty();
        if is_empty(&self.queued) && is_empty(&self.announced) {
            self.woken.store(false, Ordering::SeqCst);
        }
    }
    /// Notes a sender whose queue was empty.
    pub fn announce(&self, id: u64) {
        self.note(id);
        self.wake();
    }
    /// Notes a sender that has ended. This can wait until something else wakes the thread.
    pub fn note(&self, id: u64) {
        self.announced.lock().expect("lock poisoned").push(id);
    }
}
thread_local! {
    // Register the processor at first use so Wasm pages without this queue never link it.
    #[cfg(target_arch = "wasm32")]
    static RUN_WRITERS: Cell<fn(Vec<u64>)> = const { Cell::new(|_| {}) };
    static RECEIVED: Cell<u32> = const { Cell::new(0) };
    pub(crate) static INBOX: Arc<Inbox> = Arc::default();
    static WRITERS: RefCell<HashMap<u64, Rc<dyn Drain>>> = RefCell::default();
}

/// Sets a [`Value`] from any thread. Only the newest value counts.
///
/// ```
/// use rxui_core::*;
///
/// let level = Value::new(0.);
/// let writer = level.writer();
/// std::thread::spawn(move || writer.set(0.5));
/// ```
pub struct Writer<T> {
    slot: Arc<Slot<T>>,
    inbox: Arc<Inbox>,
}
impl<T> Clone for Writer<T> {
    fn clone(&self) -> Self {
        Self {
            slot: self.slot.clone(),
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
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn set(&self, value: T) {
        #[cfg(feature = "devtools")]
        self.slot
            .site
            .lock()
            .expect("lock poisoned")
            .replace(Site::here());
        let _retired = self
            .slot
            .newest
            .lock()
            .expect("lock poisoned")
            .replace(value);
        if self.slot.queued.swap(true, Ordering::SeqCst) {
            return;
        }
        self.inbox
            .queued
            .lock()
            .expect("lock poisoned")
            .push(self.slot.id);
        self.inbox.wake();
    }
}
/// Sets the function that wakes this thread when a [`Writer`] or a [`Sender`](crate::Sender) has
/// something. Any thread may call it.
pub fn set_waker(wake: impl Fn() + Send + Sync + 'static) {
    let _old = INBOX.with(|inbox| {
        inbox
            .waker
            .lock()
            .expect("lock poisoned")
            .replace(Arc::new(wake))
    });
}
/// Wakes this thread for a change that did not come from a [`Writer`]. In a browser, any code of
/// the page can set a value, and no event loop looks afterwards what changed.
#[cfg(target_arch = "wasm32")]
pub(crate) fn wake() {
    INBOX.with(|inbox| inbox.wake());
}
/// Runs `f`, whose changes need no frame. Only checks of debug builds need it.
#[cfg(all(target_arch = "wasm32", debug_assertions))]
pub(crate) fn without_wake<R>(f: impl FnOnce() -> R) -> R {
    let was_woken = INBOX.with(|inbox| inbox.woken.swap(true, Ordering::SeqCst));
    let result = f();
    if !was_woken {
        INBOX.with(|inbox| inbox.rest());
    }
    result
}
/// Whether a writer, a sender or a timer waits for a frame.
pub(crate) fn is_written() -> bool {
    INBOX.with(|i| i.woken.load(Ordering::SeqCst))
        || send::is_waiting()
        || timer::is_due()
        || animation::is_due()
}
/// How often [`receive`] ran.
#[cfg(any(
    all(
        any(target_os = "macos", target_os = "linux", windows),
        feature = "native"
    ),
    all(target_arch = "wasm32", feature = "web")
))]
pub(crate) fn received() -> u32 {
    RECEIVED.get()
}
/// Applies what writers sent.
fn open_inbox() {
    let queued = INBOX.with(|inbox| {
        // Threads fill the lists before they set this.
        if !inbox.woken.swap(false, Ordering::SeqCst) {
            return Vec::new();
        }
        send::add_ready(std::mem::take(
            &mut *inbox.announced.lock().expect("lock poisoned"),
        ));
        std::mem::take(&mut *inbox.queued.lock().expect("lock poisoned"))
    });
    #[cfg(target_arch = "wasm32")]
    RUN_WRITERS.get()(queued);
    #[cfg(not(target_arch = "wasm32"))]
    drain_writers(queued);
}
fn drain_writers(queued: Vec<u64>) {
    for id in queued {
        let end = WRITERS.with_borrow(|w| w.get(&id).cloned());
        if let Some(end) = end {
            end.drain();
        }
    }
}
/// Applies what writers sent, brings derived values up to date and runs handlers of changes.
pub(crate) fn settle_values() {
    open_inbox();
    react::settle();
}
/// Like [`settle_values`], after it handled messages of senders for some time.
pub(crate) fn receive(budget: Duration) {
    RECEIVED.set(RECEIVED.get().wrapping_add(1));
    open_inbox();
    send::deliver(budget);
    timer::run_due();
    animation::step_values();
    react::settle();
    // Changes that a handler made just now are done, so they need no other frame.
    #[cfg(target_arch = "wasm32")]
    INBOX.with(|inbox| inbox.rest());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::follow::run_derives;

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
    fn a_pending_sweep_does_not_keep_a_derived_value_alive() {
        let source = Value::new(1);
        let guard = Rc::new(());
        let derived = source.derive({
            let guard = guard.clone();
            move |&n| {
                let _ = &guard;
                n + 1
            }
        });
        // Nine readers schedule a sweep, even if no window is running.
        let readers: Vec<_> = (0..9).map(|_| derived.derive(|&n| n * 2)).collect();
        assert_eq!(readers[0].get(), 4);
        drop(readers);
        drop(derived);
        assert_eq!(Rc::strong_count(&guard), 1);
        follow::sweep(|_| false, |_| unreachable!());
    }
    #[test]
    fn a_write_from_drop_survives_cleanup_during_delivery() {
        #[derive(PartialEq)]
        struct Step(u32);
        thread_local! {
            static VALUE: Value<Step> = Value::new(Step(0));
        }
        impl Drop for Step {
            fn drop(&mut self) {
                if self.0 == 0 {
                    // Fill the registry until it sweeps the writer being drained.
                    for _ in 0..32 {
                        drop(Value::new(0).writer());
                    }
                    VALUE.with(|v| v.writer().set(Step(2)));
                }
            }
        }
        VALUE.with(|v| v.writer().set(Step(1)));
        settle_values();
        settle_values();
        VALUE.with(|v| assert_eq!(v.with(|step| step.0), 2));
    }

    #[test]
    fn independent_writers_share_the_newest_update_across_frames() {
        let value = Value::new(0);
        let a = value.writer();
        let b = value.clone().writer();
        a.set(1);
        b.set(2);
        a.set(3);
        settle_values();
        assert_eq!(value.get(), 3);
        b.set(4);
        a.set(5);
        b.clone().set(6);
        drop((a, b));
        settle_values();
        assert_eq!(value.get(), 6);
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
