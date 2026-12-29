//! Views with their state, and what listeners get.
use crate::{
    app::Rendering,
    engine::{self, InvalidFontError},
    focus::{Modifiers, held_modifiers},
    follow::{self, Follow, Followed, request_sweep},
    hot,
    input::EventState,
    key::KeyId,
    list::RowId,
    native::WindowHandle,
    react::{self, Reaction},
    refs::{ElementRef, Request, request, request_blur, request_here},
    seal::Sealed,
    send::{self, Sender},
    tasks::{self, TaskResult},
    theme::{self, Density, ThemeMode, Themes},
    timer::{self, Task},
    trace,
    value::Source,
};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    fmt,
    hash::{Hash, Hasher},
    rc::{Rc, Weak},
    time::Duration,
};

/// Something that ends with an entity, by its `Drop`.
pub(crate) trait Attached {
    /// Whether it can still do something.
    fn is_live(&self) -> bool;
}
struct Inner<V> {
    follow: Follow,
    /// Where `ui.keep` and `ui.on_mount` find something again when a part runs again. It is the ID
    /// of a view. Each control has its own.
    place: KeyId,
    /// The windows and movables that showed it, see [`follow::queue_bit`].
    shown: Cell<u64>,
    value: RefCell<V>,
    attached: RefCell<Vec<Box<dyn Attached>>>,
}
impl<V> Followed for Inner<V> {
    fn follow(&self) -> &Follow {
        &self.follow
    }
}

/// Shared state, usually a view. It ends with its last handle, and `Drop` cleans up.
///
/// ```
/// use rxui_core::*;
///
/// struct Counter {
///     count: Value<i32>,
/// }
///
/// let counter = Entity::new(Counter { count: Value::new(1) });
/// counter.update(|counter, _cx| counter.count.set(2));
/// assert_eq!(counter.read(|counter| counter.count.get()), 2);
/// ```
pub struct Entity<V>(Rc<Inner<V>>);
impl<V> Clone for Entity<V> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<V> PartialEq for Entity<V> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
impl<V> Eq for Entity<V> {}
/// By its identity, as in `==`. The state does not matter, so it can change while the entity is a
/// key of a map. Clippy cannot know this: allow its lint `mutable_key_type` there.
impl<V> Hash for Entity<V> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.follow.id.hash(state);
    }
}
impl<V> fmt::Debug for Entity<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Entity").field(&self.0.follow.id).finish()
    }
}
impl<V: 'static> Entity<V> {
    /// Makes an entity.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn new(value: V) -> Self {
        let follow = Follow::new();
        let place = KeyId::of_id(follow.id);
        Self::with_place(value, follow, place)
    }
    /// Makes an entity whose fields need something that belongs to it, such as a
    /// [`Sender`](crate::Sender). With `fn new(cx: &mut Setup<Self>) -> Self`, write
    /// `Entity::new_with(Link::new)`.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// # use rxui::{Entity, Sender, Value};
    /// struct Link {
    ///     speed: Value<f32>,
    ///     sender: Sender<f32>,
    /// }
    /// let link = Entity::new_with(|cx| {
    ///     let speed = Value::new(0.);
    ///     cx.on_change(&speed, |_, speed, _| println!("{speed}"));
    ///     Link {
    ///         speed,
    ///         sender: cx.sender(|this: &mut Link, speed, _| this.speed.set(speed)),
    ///     }
    /// });
    /// ```
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn new_with(f: impl FnOnce(&mut Setup<V>) -> V) -> Self {
        Self(Rc::new_cyclic(|entity| {
            let follow = Follow::new();
            let mut setup = Setup {
                id: follow.id,
                entity: WeakEntity(entity.clone()),
                attached: Vec::new(),
            };
            let value = f(&mut setup);
            Inner {
                place: KeyId::of_id(follow.id),
                follow,
                shown: Cell::new(0),
                value: RefCell::new(value),
                attached: RefCell::new(setup.attached),
            }
        }))
    }
    /// Makes the state of a control for its place.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub(crate) fn of_control(value: V, place: KeyId) -> Self {
        Self::with_place(value, Follow::new(), place)
    }
    /// The entity as something that a place keeps.
    pub(crate) fn state(&self) -> Rc<dyn Any> {
        self.0.clone()
    }
    pub(crate) fn from_state(state: Rc<dyn Any>) -> Option<Self> {
        state.downcast().ok().map(Self)
    }
    /// Gives a control its new value, and returns the old one.
    pub(crate) fn replace(&self, value: V) -> V {
        self.0.value.replace(value)
    }
    fn with_place(value: V, follow: Follow, place: KeyId) -> Self {
        Self(Rc::new(Inner {
            follow,
            place,
            shown: Cell::new(0),
            value: RefCell::new(value),
            attached: RefCell::default(),
        }))
    }
    /// Reads the state. A part that calls this runs again after `cx.notify()` of the entity.
    ///
    /// # Panics
    /// If the entity is being updated.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn read<R>(&self, f: impl FnOnce(&V) -> R) -> R {
        self.follow();
        self.peek(f)
    }
    /// Borrows the state for a series of reads, with the same tracking as [`Self::read`].
    /// Drop the guard before updating the entity or calling code that may do so.
    ///
    /// # Panics
    /// If the entity is being updated.
    #[track_caller]
    pub fn borrow(&self) -> std::cell::Ref<'_, V> {
        self.follow();
        self.borrow_state()
    }
    /// Changes the state.
    ///
    /// # Panics
    /// If the entity is being read or updated.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn update<R>(&self, f: impl FnOnce(&mut V, &mut Cx<'_, V>) -> R) -> R {
        let result = self.update_for(None, f);
        #[cfg(debug_assertions)]
        if self.0.shown.get() != 0 {
            follow::changed_loosely();
        }
        run_deferred();
        result
    }
    /// Returns a handle that does not keep the entity.
    pub fn downgrade(&self) -> WeakEntity<V> {
        WeakEntity(Rc::downgrade(&self.0))
    }
    #[cfg_attr(debug_assertions, track_caller)]
    pub(crate) fn update_for<R>(
        &self,
        event: Option<&EventState>,
        f: impl FnOnce(&mut V, &mut Cx<'_, V>) -> R,
    ) -> R {
        follow::touch();
        let _updating = Updating::start();
        let Ok(mut value) = self.0.value.try_borrow_mut() else {
            panic!(
                "this updates an entity while a listener, `read` or `update` of the same one runs. \
                 Use its `this`, or do it afterwards"
            );
        };
        f(
            &mut value,
            &mut Cx {
                entity: self,
                event,
            },
        )
    }
    /// Reads without following.
    #[inline]
    #[cfg_attr(debug_assertions, track_caller)]
    pub(crate) fn peek<R>(&self, f: impl FnOnce(&V) -> R) -> R {
        f(&self.borrow_state())
    }
    #[inline]
    #[cfg_attr(debug_assertions, track_caller)]
    fn borrow_state(&self) -> std::cell::Ref<'_, V> {
        let Ok(value) = self.0.value.try_borrow() else {
            follow::leave_derive();
            panic!(
                "this reads an entity while a listener or `update` of the same one runs. Use its \
                 `this`, or do it afterwards"
            );
        };
        value
    }
    pub(crate) fn attach(&self, new: impl Attached + 'static) {
        let mut attached = self.0.attached.borrow_mut();
        let mut ended = Vec::new();
        // What ended stays until the list has doubled.
        if attached.len() == attached.capacity() {
            ended = attached.extract_if(.., |a| !a.is_live()).collect();
        }
        attached.push(Box::new(new));
        drop(attached);
        // This may run code of the application.
        drop(ended);
    }
    pub(crate) fn follow(&self) {
        if self.0.follow.read() {
            request_sweep(self.0.clone());
        }
    }
    pub(crate) fn place(&self) -> KeyId {
        self.0.place
    }
    pub(crate) fn id(&self) -> u32 {
        self.0.follow.id
    }
    /// Notes that something in this window or movable can read the state.
    pub(crate) fn show_in(&self, queue: u16) {
        let shown = &self.0.shown;
        shown.set(shown.get() | follow::queue_bit(queue));
    }
}
/// A handle that does not keep its entity.
pub struct WeakEntity<V>(Weak<Inner<V>>);
impl<V> Clone for WeakEntity<V> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<V> fmt::Debug for WeakEntity<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WeakEntity")
    }
}
impl<V> WeakEntity<V> {
    /// Returns the entity if it still exists.
    pub fn upgrade(&self) -> Option<Entity<V>> {
        self.0.upgrade().map(Entity)
    }
}

/// What a view can use before it exists, see [`Entity::new_with`].
pub struct Setup<V> {
    /// Of the entity.
    id: u32,
    entity: WeakEntity<V>,
    attached: Vec<Box<dyn Attached>>,
}
impl<V> fmt::Debug for Setup<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Setup")
    }
}
impl<V: 'static> Setup<V> {
    /// A handle to the view. It gives nothing until [`Entity::new_with`] returns.
    pub fn entity(&self) -> &WeakEntity<V> {
        &self.entity
    }
    pub(crate) fn id(&self) -> u32 {
        self.id
    }
    pub(crate) fn attach(&mut self, new: impl Attached + 'static) {
        self.attached.push(Box::new(new));
    }
    /// See [`Cx::sender`].
    pub fn sender<M: Send + 'static>(
        &mut self,
        f: impl Fn(&mut V, M, &mut Cx<'_, V>) + 'static,
    ) -> Sender<M> {
        let (sender, end) = send::sender(self.entity.clone(), send::LIMIT, f);
        self.attached.push(Box::new(end));
        sender
    }
    /// See [`Cx::on_change`].
    #[track_caller]
    pub fn on_change<S: Source>(
        &mut self,
        source: &S,
        f: impl Fn(&mut V, <S::Item as ToOwned>::Owned, &mut Cx<'_, V>) + 'static,
    ) -> Reaction
    where
        S::Item: ToOwned,
    {
        let (reaction, end) = react::on_change(self.entity.clone(), source, f);
        self.attached.push(Box::new(end));
        reaction
    }
    /// See [`Cx::observe`]. The first notification can arrive before the first window opens.
    #[track_caller]
    pub fn observe<U: 'static>(
        &mut self,
        source: &Entity<U>,
        f: impl Fn(&mut V, &Entity<U>, &mut Cx<'_, V>) + 'static,
    ) -> Reaction {
        let (reaction, end) = react::observe(self.entity.clone(), source, f);
        self.attach(end);
        reaction
    }
    /// See [`Cx::after`]. The result can arrive before any window shows the entity.
    pub fn after(&mut self, time: Duration, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) -> Task {
        let (task, end) = schedule(self.entity.clone(), time, f);
        self.attach(end);
        task
    }
    /// See [`Cx::spawn`]. The result can arrive before any window shows the entity.
    pub fn spawn<T: Send + 'static>(
        &mut self,
        future: impl Future<Output = T> + Send + 'static,
        done: impl FnOnce(&mut V, TaskResult<T>, &mut Cx<'_, V>) + 'static,
    ) -> Task {
        let (task, end) = tasks::spawn(self.entity.clone(), future, done);
        self.attach(end);
        task
    }
    /// See [`Cx::spawn_blocking`]. The result can arrive before any window shows the entity.
    pub fn spawn_blocking<T: Send + 'static>(
        &mut self,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&mut V, TaskResult<T>, &mut Cx<'_, V>) + 'static,
    ) -> Task {
        let (task, end) = tasks::spawn_blocking(self.entity.clone(), work, done);
        self.attach(end);
        task
    }
    /// See [`Cx::spawn_local`]. The result can arrive before any window shows the entity.
    pub fn spawn_local<T: 'static>(
        &mut self,
        future: impl Future<Output = T> + 'static,
        done: impl FnOnce(&mut V, TaskResult<T>, &mut Cx<'_, V>) + 'static,
    ) -> Task {
        let (task, end) = tasks::spawn_local(self.entity.clone(), future, done);
        self.attach(end);
        task
    }
    /// See [`Cx::listener`].
    pub fn listener<E: 'static>(
        &self,
        f: impl Fn(&mut V, E, &mut Cx<'_, V>) + 'static,
    ) -> Listener<E> {
        Listener::new(self.entity.clone(), f)
    }
}

fn schedule<V: 'static>(
    entity: WeakEntity<V>,
    time: Duration,
    f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static,
) -> (Task, timer::End) {
    let call = move || {
        if let Some(entity) = entity.upgrade() {
            entity.update(|view, cx| hot::call(|| f(view, cx)));
        }
    };
    timer::after(time, Rc::new(call))
}

/// What a listener can do beside changing its view.
#[derive(Debug)]
pub struct Cx<'a, V> {
    entity: &'a Entity<V>,
    event: Option<&'a EventState>,
}
impl<V: 'static> Cx<'_, V> {
    /// Tells that a plain field changed. In the next frame, everything runs again that gets this view
    /// as `this`: bindings, parts, conditions and the functions of rows. Only what differs changes the
    /// elements. Several calls before a frame count once.
    ///
    /// Two things stay as they are. [`View::build`](crate::View::build) does not run again, and a
    /// function keeps what it captured. Debug builds warn about both.
    ///
    /// The frame looks at all elements of the windows that show the view. So for something that changes
    /// in each frame, a [`Value`](crate::Value) is better.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn notify(&mut self) {
        trace::notifies(self.entity.id(), self.entity.0.follow.changed());
        follow::notify(self.entity.id(), self.entity.0.shown.get());
    }
    /// A handle to the view.
    pub fn entity(&self) -> &Entity<V> {
        self.entity
    }
    /// Adds a font file while the application runs. All text is measured again, and a
    /// [`FontFamily`](crate::FontFamily) that waited for its name gets it.
    ///
    /// The font stays until the program ends.
    ///
    /// # Errors
    ///
    /// Fails if the file has no font that can be used.
    pub fn add_font(&mut self, data: impl Into<Vec<u8>>) -> Result<(), InvalidFontError> {
        engine::add_font(data.into())?;
        theme::notify();
        Ok(())
    }
    /// Replaces the themes of the application. All its windows show them in their next frame.
    pub fn set_themes(&mut self, themes: Themes) {
        theme::set_themes(themes);
    }
    /// Chooses the theme for the whole application: light, dark, high contrast, or as the system is
    /// set. The title bars follow. On Wayland, only a title bar that the application draws itself
    /// does, and a desktop such as KDE colors its own.
    pub fn set_theme_mode(&mut self, mode: ThemeMode) {
        theme::set_theme_mode(mode);
    }
    /// Changes the sizes of text and controls in all windows. Focus, scroll offsets and everything
    /// else stay.
    pub fn set_density(&mut self, density: Density) {
        theme::set_density(density);
    }
    /// What draws the application: [`Rendering::Cpu`] or [`Rendering::Gpu`]. After a wish for the
    /// GPU, this tells whether there was one that helps. While [`Self::set_rendering`] waits,
    /// this still gives the old renderer. In a [`TestUi`](crate::TestUi) it is the CPU.
    pub fn rendering(&self) -> Rendering {
        Rendering::current()
    }
    /// Makes a listener of this view for another one, such as a dialog that this listener opens.
    ///
    /// It does not keep this view, and does nothing after its end. So this view can hold the
    /// other one. [`Ui::listener`](crate::Ui::listener) makes one for a control.
    pub fn listener<E: 'static>(
        &self,
        f: impl Fn(&mut V, E, &mut Cx<'_, V>) + 'static,
    ) -> Listener<E> {
        Listener::new(self.entity.downgrade(), f)
    }
    /// Runs `f` for each message that another thread sends. This happens before the bindings of a
    /// frame, or without a frame if the window is hidden.
    ///
    /// The sender ends with the entity, with its last clone, or after [`Sender::close`]. It holds up to
    /// 65,536 messages, and refuses more. A frame
    /// handles messages for about 2 ms, and later ones wait for the next frame. Senders take
    /// turns, so an important message needs a sender of its own to overtake a flood.
    ///
    /// If only the newest value counts, use [`Value::writer`](crate::Value::writer).
    #[track_caller]
    pub fn sender<M: Send + 'static>(
        &mut self,
        f: impl Fn(&mut V, M, &mut Cx<'_, V>) + 'static,
    ) -> Sender<M> {
        let sender = self.sender_with_limit(send::LIMIT, f);
        #[cfg(debug_assertions)]
        crate::check::note_added(
            crate::record::Site::here(),
            self.entity.id(),
            sender.liveness(),
        );
        sender
    }
    pub(crate) fn sender_with_limit<M: Send + 'static>(
        &mut self,
        limit: usize,
        f: impl Fn(&mut V, M, &mut Cx<'_, V>) + 'static,
    ) -> Sender<M> {
        let (sender, end) = send::sender(self.entity.downgrade(), limit, f);
        self.entity.attach(end);
        sender
    }
    /// Runs `f` with a copy of the new value after `source` changed: a [`Value`](crate::Value), a
    /// [`Derived`](crate::Derived), a list or a [`Selection`](crate::Selection). This happens
    /// before the bindings of the frame, so what `f` sets shows in the same frame.
    ///
    /// - It does not run for the first value.
    /// - It runs once for all changes since the last frame, also if the value is back at its start.
    ///   If each change matters, use [`Self::sender`].
    /// - It ends with the entity, and also works while no window shows the entity. To end it earlier,
    ///   keep the [`Task`] of [`Reaction::into_task`]. Without that, do not call this in a function
    ///   that runs again and again, because each call adds a handler.
    /// - A handler runs at most 100 times in one frame. If handlers change values in a circle, they
    ///   stop then, and an error is logged.
    #[track_caller]
    pub fn on_change<S: Source>(
        &mut self,
        source: &S,
        f: impl Fn(&mut V, <S::Item as ToOwned>::Owned, &mut Cx<'_, V>) + 'static,
    ) -> Reaction
    where
        S::Item: ToOwned,
    {
        let (reaction, end) = react::on_change(self.entity.downgrade(), source, f);
        #[cfg(debug_assertions)]
        crate::check::note_added(
            crate::record::Site::here(),
            self.entity.id(),
            reaction.liveness(),
        );
        self.entity.attach(end);
        reaction
    }
    /// Observes [`Self::notify`] calls on another entity. The callback runs once for all
    /// notifications since the last frame, before bindings run. Reading fields or changing
    /// a `Value` in the child does not implicitly notify. Use [`Self::on_change`] for values.
    ///
    /// Neither entity keeps the other alive. The callback ends with either entity, or earlier
    /// if you keep and then drop the task from [`Reaction::into_task`].
    #[track_caller]
    pub fn observe<U: 'static>(
        &mut self,
        source: &Entity<U>,
        f: impl Fn(&mut V, &Entity<U>, &mut Cx<'_, V>) + 'static,
    ) -> Reaction {
        let (reaction, end) = react::observe(self.entity.downgrade(), source, f);
        #[cfg(debug_assertions)]
        crate::check::note_added(
            crate::record::Site::here(),
            self.entity.id(),
            reaction.liveness(),
        );
        self.entity.attach(end);
        reaction
    }
    /// The current reading of the clock used by [`Self::after`].
    ///
    /// Subtract two readings to account for a late callback. The clock starts at
    /// zero when the host first advances it. It moves with the host, including
    /// [`TestUi::advance`](crate::TestUi::advance) in a test.
    pub fn now(&self) -> Duration {
        timer::elapsed()
    }
    /// Runs `f` once after some time, before the bindings of a frame. Dropping the [`Task`] cancels it.
    /// It also ends with the entity.
    ///
    /// The host moves the clock, and tests do it with [`TestUi::advance`](crate::TestUi::advance).
    pub fn after(&mut self, time: Duration, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) -> Task {
        let (task, end) = schedule(self.entity.downgrade(), time, f);
        self.entity.attach(end);
        task
    }
    /// Runs a future on another thread, then `done` with its result.
    ///
    /// `done` runs before the bindings of a frame, at the place of messages from a [`Sender`]. If the
    /// future panics, it gets a [`TaskError`](crate::TaskError). Dropping the [`Task`] cancels, and
    /// the task ends with the entity.
    ///
    /// The threads belong to RXUI and have no driver for sockets or timers. A future that needs the
    /// one of another runtime starts there: `cx.spawn(runtime.spawn(future), ..)`. Do not block in a
    /// future, because only four threads run them all. In a browser, the thread of the page runs it.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// use rxui::{Task, TestUi, Ui, Value, View};
    ///
    /// #[derive(Default)]
    /// struct Page {
    ///     answer: Value<String>,
    ///     load: Option<Task>,
    /// }
    /// impl View for Page {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         ui.label(&self.answer);
    ///         ui.button("Ask").on_click(|this, cx| {
    ///             this.load = Some(cx.spawn(async { 6 * 7 }, |this, result, _| {
    ///                 this.answer.set(match result {
    ///                     Ok(n) => n.to_string(),
    ///                     Err(panic) => panic.to_string(),
    ///                 });
    ///             }));
    ///         });
    ///     }
    /// }
    /// let mut t = TestUi::new(Page::default(), [400., 300.]);
    /// t.click("Ask");
    /// t.finish_tasks();
    /// assert!(t.has("42"));
    /// ```
    pub fn spawn<T: Send + 'static>(
        &mut self,
        future: impl Future<Output = T> + Send + 'static,
        done: impl FnOnce(&mut V, TaskResult<T>, &mut Cx<'_, V>) + 'static,
    ) -> Task {
        let (task, end) = tasks::spawn(self.entity.downgrade(), future, done);
        self.entity.attach(end);
        task
    }
    /// Runs work that waits or computes for long on another thread, such as reading a file, then
    /// `done` with its result. See [`Self::spawn`].
    ///
    /// Up to 64 jobs run at the same time, and others wait. Work that has begun cannot be stopped,
    /// so a cancelled job only loses its result. In a browser, the page stands still while it runs.
    pub fn spawn_blocking<T: Send + 'static>(
        &mut self,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&mut V, TaskResult<T>, &mut Cx<'_, V>) + 'static,
    ) -> Task {
        let (task, end) = tasks::spawn_blocking(self.entity.downgrade(), work, done);
        self.entity.attach(end);
        task
    }
    /// Runs a future that is not [`Send`] on this thread, between frames, then `done` with its
    /// result. Futures of a browser are such. See [`Self::spawn`].
    ///
    /// Each step takes time from a frame, so steps have to be short.
    pub fn spawn_local<T: 'static>(
        &mut self,
        future: impl Future<Output = T> + 'static,
        done: impl FnOnce(&mut V, TaskResult<T>, &mut Cx<'_, V>) + 'static,
    ) -> Task {
        let (task, end) = tasks::spawn_local(self.entity.downgrade(), future, done);
        self.entity.attach(end);
        task
    }
    /// Keys that are held now, such as Shift during a click.
    pub fn modifiers(&self) -> Modifiers {
        held_modifiers()
    }
    /// Gives the keyboard focus to an element, and scrolls to it. The element can also be one that
    /// the next frame creates.
    pub fn focus(&mut self, element: &ElementRef) {
        request(element, Request::Focus);
    }
    /// Takes the keyboard focus from the element that has it, in the window of this listener. Without a
    /// window, as in a message or a timer, this does nothing and logs a warning.
    pub fn blur(&mut self) {
        request_blur();
    }
    /// Gives the keyboard focus to an element for now, as a menu bar needs it. [`Self::return_focus`]
    /// gives it back to what had it before. A popup that opens while this element has the focus gives
    /// it back too, and its commands go to the elements around the former focus.
    pub fn borrow_focus(&mut self, element: &ElementRef) {
        request(element, Request::Borrow);
    }
    /// Gives the focus back after [`Self::borrow_focus`]. It does nothing if another element has the
    /// focus by now.
    pub fn return_focus(&mut self) {
        request_here(Request::Return);
    }
    /// Scrolls until an element is visible.
    pub fn reveal(&mut self, element: &ElementRef) {
        request(element, |e| Request::Reveal(e, None));
    }
    /// Scrolls a [`crate::Ui::list`] until a row is visible. Does nothing if the row is not in the
    /// list. This looks at the rows between the visible ones and this one.
    pub fn reveal_row(&mut self, list: &ElementRef, row: RowId) {
        request(list, move |e| Request::Reveal(e, Some(row)));
    }
    /// The window of the element of this listener, or the one where a view was mounted. None if no
    /// window caused this call.
    pub fn window(&self) -> Option<WindowHandle> {
        WindowHandle::current()
    }
    /// No further element gets this event.
    pub fn stop_propagation(&mut self) {
        if let Some(event) = self.event {
            event.stopped.set(true);
        }
    }
    /// RXUI does not do what it usually does for this event, such as scrolling, moving the focus
    /// or writing into an input.
    pub fn prevent_default(&mut self) {
        if let Some(event) = self.event {
            event.prevented.set(true);
        }
    }
    /// Left, top, width and height in the window of the element of this listener, from the last
    /// layout. None outside of listeners for events.
    pub fn element_rect(&self) -> Option<[f32; 4]> {
        self.event.map(|event| event.rect.get())
    }
    /// The element of this listener gets all pointer events until the button is released.
    pub fn capture_pointer(&mut self) {
        if let Some(event) = self.event {
            event.captured.set(true);
        }
    }
}

thread_local! {
    static DEFERRED: RefCell<Vec<Rc<dyn Fn()>>> = const { RefCell::new(Vec::new()) };
    /// Entities that are being updated now, one inside the other.
    static UPDATING: Cell<u32> = const { Cell::new(0) };
}
struct Updating;
impl Updating {
    fn start() -> Self {
        UPDATING.set(UPDATING.get() + 1);
        Self
    }
}
impl Drop for Updating {
    fn drop(&mut self) {
        UPDATING.set(UPDATING.get() - 1);
    }
}
/// Whether an entity is being updated.
pub(crate) fn is_updating() -> bool {
    UPDATING.get() > 0
}
/// Runs functions now, or after the outermost update.
pub(crate) fn defer(calls: Vec<Rc<dyn Fn()>>) {
    DEFERRED.with_borrow_mut(|d| d.extend(calls));
    run_deferred();
}
/// A function of one view that another view or a control can call, from
/// [`Ui::listener`](crate::Ui::listener) or [`Cx::listener`]. It does not keep the view.
pub struct Listener<E>(Rc<dyn Fn(E)>);
impl<E> Clone for Listener<E> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<E> fmt::Debug for Listener<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Listener")
    }
}
/// What a listener can belong to: a [`Ui`](crate::Ui), a [`Cx`], a [`Setup`] or a [`WeakEntity`].
///
/// A method for a listener takes one of them and the function, as in
/// `switch(&self.on, "On").on_propose(ui, |this, on, cx| ..)`. It only tells which view the function
/// gets. The compiler needs it before the function, because a control does not know its view.
///
/// The method of a control of your own is the same:
///
/// ```
/// # extern crate rxui_core as rxui;
/// use rxui::{Control, Cx, Listener, Listens, Ui};
///
/// struct Stars {
///     choose: Option<Listener<u32>>,
/// }
/// impl Stars {
///     fn on_choose<L: Listens>(
///         mut self,
///         ui: &L,
///         f: impl Fn(&mut L::View, u32, &mut Cx<'_, L::View>) + 'static,
///     ) -> Self {
///         self.choose = Some(ui.listener(f));
///         self
///     }
/// }
/// ```
///
/// Only RXUI implements it.
pub trait Listens: Sealed {
    /// What the function gets and can change.
    type View: 'static;
    /// Makes a listener of this view. It does not keep the view, and does nothing after its end.
    fn listener<E: 'static>(
        &self,
        f: impl Fn(&mut Self::View, E, &mut Cx<'_, Self::View>) + 'static,
    ) -> Listener<E>;
}
macro_rules! listens {
    ($($owner:ty: |$this:ident| $entity:expr;)+) => {$(
        impl<V: 'static> Listens for $owner {
            type View = V;
            fn listener<E: 'static>(
                &self,
                f: impl Fn(&mut V, E, &mut Cx<'_, V>) + 'static,
            ) -> Listener<E> {
                let $this = self;
                Listener::new($entity, f)
            }
        }
    )+};
}
listens! {
    crate::Ui<'_, V>: |ui| ui.entity().downgrade();
    Cx<'_, V>: |cx| cx.entity.downgrade();
    Setup<V>: |cx| cx.entity.clone();
    WeakEntity<V>: |entity| entity.clone();
}
impl<E: 'static> Listener<E> {
    /// It does not keep the entity, as nothing does that calls back into one.
    pub(crate) fn new<V: 'static>(
        entity: WeakEntity<V>,
        f: impl Fn(&mut V, E, &mut Cx<'_, V>) + 'static,
    ) -> Self {
        Self(Rc::new(move |event| {
            if let Some(entity) = entity.upgrade() {
                entity.update_for(None, |view, cx| hot::call(|| f(view, event, cx)));
            }
        }))
    }
    /// Runs the listener directly after the current one. So both views may be the same.
    pub fn call(&self, event: E) {
        self.call_with(move || event);
    }
    /// Like [`Self::call`], with an event that is made when the listener runs.
    pub(crate) fn call_with(&self, event: impl FnOnce() -> E + 'static) {
        let (f, event) = (self.0.clone(), Cell::new(Some(event)));
        let call = move || {
            if let Some(event) = event.take() {
                f(event());
            }
        };
        DEFERRED.with_borrow_mut(|d| d.push(Rc::new(call)));
    }
}
/// Runs what handlers left to do, in order. Inside of an update, this waits for its end, because
/// a handler can be for the entity that is being updated.
pub(crate) fn run_deferred() {
    while DEFERRED.with_borrow(|d| !d.is_empty()) && UPDATING.get() == 0 {
        let calls = DEFERRED.take();
        for call in calls {
            call();
        }
    }
}
