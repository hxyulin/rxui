use crate::{
    AccessError, Entity, EntityId, Listener, Mount, MountId, Subscription, WeakEntity,
    runtime::{MountLife, RuntimeInner, moves},
};
use std::{
    cell::{Cell, RefCell},
    ops::{Deref, DerefMut},
    rc::{Rc, Weak},
};

mod sealed {
    pub trait Sealed {}
}

/// Lets a context read entities. Every RXUI context implements it.
///
/// Reading in a view makes the view depend on the entity; reading in an update does not.
/// Applications cannot implement this trait.
pub trait ReadContext: sealed::Sealed {
    /// Internal handle validation used by Entity access.
    #[doc(hidden)]
    fn validate(&self, entity: EntityId) -> Result<(), AccessError>;
    /// Internal dependency recording used by Entity reads.
    #[doc(hidden)]
    fn track(&self, entity: EntityId);
    /// Internal placement resolution for layout references.
    #[doc(hidden)]
    fn placement_scope(&self) -> Option<MountId> {
        None
    }
    /// Internal metric-read tracking, distinct from ordinary event reads.
    #[doc(hidden)]
    #[cfg(feature = "layout")]
    fn track_scroll(&self, _handle: &crate::ScrollHandle, _reads: crate::scrolling::ScrollRead) {}
    /// Internal tracking of anchor geometry reads.
    #[doc(hidden)]
    #[cfg(feature = "layout")]
    fn track_anchor(&self, _handle: &crate::AnchorHandle, _seen: Option<crate::AnchorBounds>) {}
}

/// Access to entities, tasks and commands that can change application state.
///
/// It is valid during [`Runtime::update`](crate::Runtime::update), in listeners and while
/// effects run. It owns no window and no event loop.
pub struct AppContext<'a> {
    pub(crate) runtime: &'a Rc<RuntimeInner>,
    pub(crate) dispatch_mount: Option<MountId>,
}
impl sealed::Sealed for AppContext<'_> {}
impl ReadContext for AppContext<'_> {
    fn placement_scope(&self) -> Option<MountId> {
        self.dispatch_mount
    }
    fn validate(&self, entity: EntityId) -> Result<(), AccessError> {
        self.runtime.validate(entity)
    }
    fn track(&self, _entity: EntityId) {}
}
impl AppContext<'_> {
    /// The runtime's reduce-motion preference; see `Runtime::set_reduce_motion`.
    pub fn reduce_motion(&self) -> bool {
        self.runtime.motion.get().reduce_motion
    }
    /// Overrides the reduce-motion preference, for example from an application
    /// setting. Native hosts may set it again when the system setting changes.
    pub fn set_reduce_motion(&mut self, reduce: bool) {
        self.runtime.set_reduce_motion(reduce);
    }
    /// Starts a future that belongs to the application.
    ///
    /// Keep the returned [`Task`](crate::Task), because dropping it cancels the work, or call
    /// [`Task::detach`](crate::Task::detach). The completion runs on the UI thread. The future
    /// and its output must be `Send` on every platform; use [`Self::spawn_local`] otherwise:
    ///
    /// ```compile_fail
    /// use std::rc::Rc;
    /// let mut runtime = rxui::Runtime::new();
    /// runtime.update(|cx| {
    ///     let value = Rc::new(1);
    ///     cx.spawn(async move { std::future::ready(()).await; drop(value); }, |_, _| {}).detach();
    /// });
    /// ```
    ///
    /// ```compile_fail
    /// let mut runtime = rxui::Runtime::new();
    /// runtime.update(|cx| {
    ///     cx.spawn(async { std::rc::Rc::new(1) }, |_, _| {}).detach();
    /// });
    /// ```
    ///
    /// # Panics
    ///
    /// If no task executor is configured or the executor rejects the work. [`Self::try_spawn`]
    /// returns the error instead.
    #[cfg(feature = "tasks")]
    pub fn spawn<R: Send + 'static>(
        &mut self,
        future: impl std::future::Future<Output = R> + Send + 'static,
        completion: impl FnOnce(crate::TaskResult<R>, &mut AppContext<'_>) + 'static,
    ) -> crate::Task {
        self.try_spawn(future, completion)
            .unwrap_or_else(|e| panic!("cannot spawn RXUI task: {e}"))
    }
    /// Fallible application task setup. Completion executes only at poll_tasks.
    #[cfg(feature = "tasks")]
    pub fn try_spawn<R: Send + 'static>(
        &mut self,
        future: impl std::future::Future<Output = R> + Send + 'static,
        completion: impl FnOnce(crate::TaskResult<R>, &mut AppContext<'_>) + 'static,
    ) -> Result<crate::Task, crate::SpawnError> {
        crate::tasks::start(
            self.runtime,
            None,
            completion,
            crate::tasks::Work::Future(Box::pin(future)),
        )
    }
    /// Starts a local future; future and output may hold Rc across awaits.
    /// Keep the LocalTask or detach it explicitly. Panics on setup failure;
    /// try_spawn_local is fallible. Completion runs only at poll_tasks.
    #[cfg(feature = "tasks")]
    pub fn spawn_local<R: 'static>(
        &mut self,
        future: impl std::future::Future<Output = R> + 'static,
        completion: impl FnOnce(crate::TaskResult<R>, &mut AppContext<'_>) + 'static,
    ) -> crate::LocalTask {
        self.try_spawn_local(future, completion)
            .unwrap_or_else(|e| panic!("cannot spawn RXUI task: {e}"))
    }
    /// Fallible application task setup. Completion executes only at poll_tasks.
    #[cfg(feature = "tasks")]
    pub fn try_spawn_local<R: 'static>(
        &mut self,
        future: impl std::future::Future<Output = R> + 'static,
        completion: impl FnOnce(crate::TaskResult<R>, &mut AppContext<'_>) + 'static,
    ) -> Result<crate::LocalTask, crate::SpawnError> {
        crate::tasks::local::start(self.runtime, None, completion, future)
    }
    /// Launches application-scoped blocking work on the executor's separate pool.
    #[cfg(feature = "tasks")]
    pub fn spawn_blocking<R: Send + 'static>(
        &mut self,
        work: impl FnOnce() -> R + Send + 'static,
        completion: impl FnOnce(crate::TaskResult<R>, &mut AppContext<'_>) + 'static,
    ) -> crate::Task {
        self.try_spawn_blocking(work, completion)
            .unwrap_or_else(|e| panic!("cannot spawn RXUI blocking task: {e}"))
    }
    /// Fallible blocking-job setup.
    #[cfg(feature = "tasks")]
    pub fn try_spawn_blocking<R: Send + 'static>(
        &mut self,
        work: impl FnOnce() -> R + Send + 'static,
        completion: impl FnOnce(crate::TaskResult<R>, &mut AppContext<'_>) + 'static,
    ) -> Result<crate::Task, crate::SpawnError> {
        crate::tasks::start(
            self.runtime,
            None,
            completion,
            crate::tasks::Work::Blocking(Box::new(work)),
        )
    }
    /// Creates one persistent value. The typed context identifies the value before
    /// initialization completes, but attempts to read/update it then are Borrowed.
    #[expect(
        clippy::new_ret_no_self,
        reason = "cx.new is the agreed typed entity factory API"
    )]
    pub fn new<T: 'static>(&mut self, init: impl FnOnce(&mut Context<'_, T>) -> T) -> Entity<T> {
        self.runtime.create(init)
    }
    /// Creates an independent mount for this value, initially dirty.
    /// Multiple mounts can share one model while retaining independent identity.
    pub fn mount<T: 'static>(&mut self, owner: &Entity<T>) -> Result<Mount<T>, AccessError> {
        self.runtime.mount(owner)
    }
    /// Queues work for the next flush, after active state borrows have ended.
    pub fn defer(&mut self, f: impl FnOnce(&mut AppContext<'_>) + 'static) {
        self.runtime.defer(f);
    }
    /// Observes coalesced changes to a source. Keep the returned subscription alive.
    /// It retains neither the source nor runtime. Callbacks execute only at flush.
    pub fn observe<T: 'static>(
        &mut self,
        source: &Entity<T>,
        callback: impl Fn(&Entity<T>, &mut AppContext<'_>) + 'static,
    ) -> Result<Subscription, AccessError> {
        self.runtime.observe(source, callback)
    }
}

/// Access to one entity's state while it is created or updated.
///
/// It dereferences to [`AppContext`] for work on other entities.
pub struct Context<'a, T: 'static> {
    app: AppContext<'a>,
    owner: WeakEntity<T>,
    pub(crate) changed: bool,
}
impl<'a, T> Context<'a, T> {
    pub(crate) fn bind_dispatch_mount(&mut self, mount: Option<MountId>) {
        self.app.dispatch_mount = mount;
    }
    /// Starts a future whose completion receives this entity's current state.
    ///
    /// Keep the returned [`Task`](crate::Task), usually in the entity, or detach it. The
    /// completion does not run if the entity is gone. The future cannot borrow the state:
    /// copy what it needs first.
    ///
    /// ```compile_fail
    /// use rxui::Runtime;
    /// let mut runtime = Runtime::new();
    /// let model = runtime.update(|cx| cx.new(|_| String::from("hello")));
    /// runtime.update(|cx| model.update(cx, |state, cx| {
    ///     cx.spawn(async { state.len() }, |_, _, _| {}).detach();
    /// }));
    /// ```
    ///
    /// # Panics
    ///
    /// If no task executor is configured or the executor rejects the work. [`Self::try_spawn`]
    /// returns the error instead.
    #[cfg(feature = "tasks")]
    pub fn spawn<R: Send + 'static>(
        &mut self,
        future: impl std::future::Future<Output = R> + Send + 'static,
        completion: impl FnOnce(&mut T, crate::TaskResult<R>, &mut Context<'_, T>) + 'static,
    ) -> crate::Task {
        self.try_spawn(future, completion)
            .unwrap_or_else(|e| panic!("cannot spawn RXUI task: {e}"))
    }
    /// Fallible owner-scoped future setup.
    #[cfg(feature = "tasks")]
    pub fn try_spawn<R: Send + 'static>(
        &mut self,
        future: impl std::future::Future<Output = R> + Send + 'static,
        completion: impl FnOnce(&mut T, crate::TaskResult<R>, &mut Context<'_, T>) + 'static,
    ) -> Result<crate::Task, crate::SpawnError> {
        let owner = self.owner.clone();
        crate::tasks::start(
            self.app.runtime,
            Some(owner.id()),
            move |outcome, cx| {
                if let Some(entity) = owner.upgrade() {
                    entity.update(cx, |state, cx| completion(state, outcome, cx));
                }
            },
            crate::tasks::Work::Future(Box::pin(future)),
        )
    }
    /// Starts a local future; future and output may hold Rc across awaits.
    /// Keep the LocalTask or detach it explicitly. Panics on setup failure;
    /// try_spawn_local is fallible. Completion runs only at poll_tasks.
    #[cfg(feature = "tasks")]
    pub fn spawn_local<R: 'static>(
        &mut self,
        future: impl std::future::Future<Output = R> + 'static,
        completion: impl FnOnce(&mut T, crate::TaskResult<R>, &mut Context<'_, T>) + 'static,
    ) -> crate::LocalTask {
        self.try_spawn_local(future, completion)
            .unwrap_or_else(|e| panic!("cannot spawn RXUI task: {e}"))
    }
    /// Fallible owner-scoped future setup.
    #[cfg(feature = "tasks")]
    pub fn try_spawn_local<R: 'static>(
        &mut self,
        future: impl std::future::Future<Output = R> + 'static,
        completion: impl FnOnce(&mut T, crate::TaskResult<R>, &mut Context<'_, T>) + 'static,
    ) -> Result<crate::LocalTask, crate::SpawnError> {
        let owner = self.owner.clone();
        crate::tasks::local::start(
            self.app.runtime,
            Some(owner.id()),
            move |outcome, cx| {
                if let Some(entity) = owner.upgrade() {
                    entity.update(cx, |state, cx| completion(state, outcome, cx));
                }
            },
            future,
        )
    }
    /// Launches blocking work with a weak completion binding to current T.
    #[cfg(feature = "tasks")]
    pub fn spawn_blocking<R: Send + 'static>(
        &mut self,
        work: impl FnOnce() -> R + Send + 'static,
        completion: impl FnOnce(&mut T, crate::TaskResult<R>, &mut Context<'_, T>) + 'static,
    ) -> crate::Task {
        self.try_spawn_blocking(work, completion)
            .unwrap_or_else(|e| panic!("cannot spawn RXUI blocking task: {e}"))
    }
    /// Fallible owner-scoped blocking-job setup.
    #[cfg(feature = "tasks")]
    pub fn try_spawn_blocking<R: Send + 'static>(
        &mut self,
        work: impl FnOnce() -> R + Send + 'static,
        completion: impl FnOnce(&mut T, crate::TaskResult<R>, &mut Context<'_, T>) + 'static,
    ) -> Result<crate::Task, crate::SpawnError> {
        let owner = self.owner.clone();
        crate::tasks::start(
            self.app.runtime,
            Some(owner.id()),
            move |outcome, cx| {
                if let Some(entity) = owner.upgrade() {
                    entity.update(cx, |state, cx| completion(state, outcome, cx));
                }
            },
            crate::tasks::Work::Blocking(Box::new(work)),
        )
    }
    pub(crate) fn new(runtime: &'a Rc<RuntimeInner>, owner: WeakEntity<T>) -> Self {
        Self {
            app: AppContext {
                runtime,
                dispatch_mount: None,
            },
            owner,
            changed: true,
        }
    }
    /// Ends this update scope without invalidating its owner: views that read it
    /// are not evaluated again, observers are not notified, its revision stays,
    /// and a listener reports [`crate::Dispatch::Unchanged`] so hosts need not
    /// redraw. Use it when an update leaves the state as it was, such as a
    /// pointer-move listener outside a drag. Mutations made anyway are still
    /// visible to later reads, but views show them only after the next change.
    pub fn unchanged(&mut self) {
        self.changed = false;
    }
    /// Weak current-owner identity; use the supplied state reference for access
    /// during this scope rather than reentering the owner through this handle.
    pub fn entity(&self) -> WeakEntity<T> {
        self.owner.clone()
    }
    /// Observes another value through a weakly bound owner update callback.
    /// Store the subscription in the owner for automatic disposal with its state.
    pub fn observe<U: 'static>(
        &mut self,
        source: &Entity<U>,
        callback: impl Fn(&mut T, &Entity<U>, &mut Context<'_, T>) + 'static,
    ) -> Result<Subscription, AccessError> {
        let owner = self.owner.clone();
        self.app.observe(source, move |source, cx| {
            if let Some(entity) = owner.upgrade() {
                entity.update(cx, |state, cx| callback(state, source, cx));
            }
        })
    }
}
impl<'a, T> Deref for Context<'a, T> {
    type Target = AppContext<'a>;
    fn deref(&self) -> &Self::Target {
        &self.app
    }
}
impl<T> DerefMut for Context<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.app
    }
}
impl<T> sealed::Sealed for Context<'_, T> {}
impl<T> ReadContext for Context<'_, T> {
    fn placement_scope(&self) -> Option<MountId> {
        self.app.dispatch_mount
    }
    fn validate(&self, entity: EntityId) -> Result<(), AccessError> {
        self.app.validate(entity)
    }
    fn track(&self, _entity: EntityId) {}
}

/// What a view can use while it describes its UI.
///
/// It creates listeners, keeps per-placement state and records which entities the view
/// reads, so a change to one evaluates the view again. It cannot change application
/// state; do that in a listener.
pub struct ViewContext<'a, T: 'static> {
    pub(crate) runtime: &'a Rc<RuntimeInner>,
    pub(crate) owner: WeakEntity<T>,
    mount: Weak<MountLife>,
    id: MountId,
    pub(crate) dependencies: RefCell<crate::id::IdSet<EntityId>>,
    #[cfg(feature = "layout")]
    scroll_dependencies: RefCell<crate::scrolling::ScrollDependencies>,
    #[cfg(feature = "layout")]
    anchor_dependencies: RefCell<crate::anchors::AnchorDependencies>,
    wakeup: Cell<Option<std::time::Duration>>,
    committed: bool,
    mount_hook: RefCell<Option<crate::runtime::LifecycleHook>>,
    unmount_hook: RefCell<Option<crate::runtime::LifecycleHook>>,
}
impl<T> sealed::Sealed for ViewContext<'_, T> {}
impl<T> ReadContext for ViewContext<'_, T> {
    fn placement_scope(&self) -> Option<MountId> {
        Some(self.id)
    }
    #[cfg(feature = "layout")]
    fn track_scroll(&self, handle: &crate::ScrollHandle, read: crate::scrolling::ScrollRead) {
        let mut reads = self.scroll_dependencies.borrow_mut();
        match reads.iter_mut().find(|(h, _)| h.id() == handle.id()) {
            Some((_, old)) => *old = read.max(*old),
            None => reads.push((handle.clone(), read)),
        }
    }
    #[cfg(feature = "layout")]
    fn track_anchor(&self, handle: &crate::AnchorHandle, seen: Option<crate::AnchorBounds>) {
        let mut reads = self.anchor_dependencies.borrow_mut();
        if reads.iter().all(|(h, _)| h.id() != handle.id()) {
            reads.push((handle.clone(), seen));
        }
    }
    fn validate(&self, entity: EntityId) -> Result<(), AccessError> {
        self.runtime.validate(entity)
    }
    fn track(&self, entity: EntityId) {
        self.dependencies.borrow_mut().insert(entity);
    }
}
impl<'a, T> ViewContext<'a, T> {
    pub(crate) fn new(
        runtime: &'a Rc<RuntimeInner>,
        owner: WeakEntity<T>,
        mount: Weak<MountLife>,
        id: MountId,
        mut dependencies: crate::id::IdSet<EntityId>,
    ) -> Self {
        dependencies.clear();
        dependencies.insert(owner.id());
        Self {
            runtime,
            owner,
            mount,
            id,
            dependencies: RefCell::new(dependencies),
            #[cfg(feature = "layout")]
            scroll_dependencies: RefCell::new(Vec::new()),
            #[cfg(feature = "layout")]
            anchor_dependencies: RefCell::new(Vec::new()),
            wakeup: Cell::new(None),
            committed: false,
            mount_hook: RefCell::new(None),
            unmount_hook: RefCell::new(None),
        }
    }
    /// Captures a weak task scope for this placement. Starting work requires a
    /// mutation context, so evaluating a view never starts asynchronous effects.
    #[cfg(feature = "tasks")]
    pub fn task_scope(&self) -> crate::TaskScope {
        crate::TaskScope::new(self.mount.clone(), self.id.runtime)
    }
    /// Current placement identity, distinct from the owner's EntityId.
    pub fn mount_id(&self) -> MountId {
        self.id
    }
    /// Creates an event listener that receives this view's current state.
    ///
    /// The view is evaluated again after the callback. The listener does nothing once the
    /// view or this placement of it is gone. Pass it to an `on_*` builder.
    pub fn listener<E: 'static>(
        &self,
        callback: impl Fn(&mut T, &E, &mut Context<'_, T>) + 'static,
    ) -> Listener<E> {
        Listener::bound(self.owner.clone(), self.mount.clone(), callback)
    }
    /// Placement-local state for this mount, created by `init` on first use and kept
    /// across evaluations until the placement is removed. Each call site is its own
    /// slot; use [`Self::use_keyed_state`] for slots created in loops. Read it with
    /// `state.read(cx)` to re-evaluate on change, and update it from listeners
    /// through the captured handle. Two placements of one entity get separate state.
    ///
    /// ```
    /// # #[cfg(feature = "layout")]
    /// # {
    /// use rxui::prelude::*;
    /// struct Card;
    /// impl View for Card {
    ///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
    ///         let open = cx.use_state(|_| false);
    ///         let toggle = open.clone();
    ///         column()
    ///             .child(button(if *open.read(cx) { "Hide" } else { "Show" }).on_click(
    ///                 cx.listener(move |_, _, cx| toggle.update(cx, |open, _| *open = !*open)),
    ///             ))
    ///     }
    /// }
    /// # }
    /// ```
    #[track_caller]
    pub fn use_state<S: 'static>(&self, init: impl FnOnce(&mut Context<'_, S>) -> S) -> Entity<S> {
        self.local_state(std::panic::Location::caller(), 0, init)
    }
    /// Like [`Self::use_state`], with a separate slot per key at one call site.
    #[track_caller]
    pub fn use_keyed_state<S: 'static>(
        &self,
        key: impl std::hash::Hash,
        init: impl FnOnce(&mut Context<'_, S>) -> S,
    ) -> Entity<S> {
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        let hash = BuildHasherDefault::<DefaultHasher>::default().hash_one(key);
        self.local_state(std::panic::Location::caller(), hash, init)
    }
    fn local_state<S: 'static>(
        &self,
        location: &'static std::panic::Location<'static>,
        hash: u64,
        init: impl FnOnce(&mut Context<'_, S>) -> S,
    ) -> Entity<S> {
        let key = (location, std::any::TypeId::of::<S>(), hash);
        let existing = self
            .runtime
            .state
            .borrow()
            .mounts
            .get(&self.id)
            .and_then(|r| r.local.get(&key))
            .and_then(|state| state.downcast_ref::<Entity<S>>())
            .cloned();
        if let Some(entity) = existing {
            return entity;
        }
        let entity = self.runtime.create(init);
        if let Some(record) = self.runtime.state.borrow_mut().mounts.get_mut(&self.id) {
            record.local.insert(key, Box::new(entity.clone()));
        }
        entity
    }
    /// Asks for this view to be evaluated again on the next animation frame. Call it on
    /// every evaluation while animating, computing the animated values from
    /// [`Self::frame_time`]; stop calling it when the animation ends and the host goes
    /// idle. The native host schedules the redraw; custom hosts check
    /// `Runtime::animation_frame_requested` after preparing and call
    /// `Runtime::begin_frame` before the next one.
    ///
    /// ```
    /// # #[cfg(feature = "layout")]
    /// # {
    /// use rxui::prelude::*;
    /// use std::time::Duration;
    /// struct Pulse { started: Option<Duration> }
    /// impl View for Pulse {
    ///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
    ///         let elapsed = self.started.map_or(1., |at| {
    ///             (cx.frame_time().saturating_sub(at)).as_secs_f32() / 0.3
    ///         });
    ///         if elapsed < 1. {
    ///             cx.request_animation_frame();
    ///         }
    ///         column().size(40., 40.).opacity(elapsed.clamp(0., 1.)).background(ThemeColor::Accent)
    ///     }
    /// }
    /// # }
    /// ```
    pub fn request_animation_frame(&self) {
        self.runtime.note_move(moves::TIME);
        self.runtime.frames.borrow_mut().0.insert(self.id);
    }
    /// Runs once at a flush after this placement's first successful evaluation.
    /// Register during the first evaluation. Re-evaluations do not run it again,
    /// and removing the placement before the flush cancels the callback.
    /// Callbacks run after view borrows end and can update application state.
    pub fn on_mount(&self, callback: impl FnOnce(&mut AppContext<'_>) + 'static) {
        *self.mount_hook.borrow_mut() = Some(Box::new(callback));
    }
    /// Runs at a flush after the last reference to this placement is released.
    /// Each successful evaluation replaces the previous callback; omitting this
    /// hook clears it. Failed evaluations preserve the previous callback.
    /// Capture resources to release or state handles to update. Avoid capturing
    /// this placement's own `Mount`, which would keep it alive.
    /// `Runtime::synchronize` alone never invokes the callback.
    pub fn on_unmount(&self, callback: impl FnOnce(&mut AppContext<'_>) + 'static) {
        *self.unmount_hook.borrow_mut() = Some(Box::new(callback));
    }
    /// Requests evaluation at `deadline`, using the same monotonic origin as
    /// [`Self::frame_time`] and `Runtime::begin_frame`. Multiple calls in one
    /// evaluation choose the earliest deadline. A successful evaluation replaces
    /// its previous requests; omitting the call cancels them. Failed evaluations
    /// preserve the previous deadline, and unmounting cancels it.
    ///
    /// Unrelated frames before the deadline do not consume it. After it fires,
    /// request a new future deadline only if more work is needed; repeatedly
    /// requesting a past deadline causes continuous redraws. Custom hosts schedule
    /// `Runtime::next_wakeup` alongside animation and platform timers.
    pub fn request_wakeup_at(&self, deadline: std::time::Duration) {
        self.runtime.note_move(moves::TIME);
        self.wakeup.set(Some(
            self.wakeup.get().map_or(deadline, |old| old.min(deadline)),
        ));
    }
    /// Time of the current animation frame, as passed to `Runtime::begin_frame`. The
    /// native host uses the time since the application started. Zero before the first
    /// frame.
    pub fn frame_time(&self) -> std::time::Duration {
        self.runtime.note_move(moves::TIME);
        self.runtime.frames.borrow().1
    }
    /// Whether [`Self::frame_time`] is this frame's, rather than a time left over
    /// from the frame before the input being handled.
    #[cfg(feature = "layout")]
    pub(crate) fn frame_fresh(&self) -> bool {
        self.runtime.motion.get().fresh()
    }
    /// Whether motion is reduced (`Runtime::set_reduce_motion`). Views can pick a
    /// gentler alternative; [`Self::animate`] already completes immediately then.
    /// Reading subscribes this mount to future preference changes.
    pub fn reduce_motion(&self) -> bool {
        if let Some(record) = self.runtime.state.borrow_mut().mounts.get_mut(&self.id) {
            record.motion_read = true;
        }
        self.runtime.motion.get().reduce_motion
    }
    /// A value that moves toward `target` with `transition`, retained for this
    /// placement per call site and `key`. The first evaluation returns `target`;
    /// when a later evaluation passes a different target, the value moves there from
    /// where it is, continuously even mid-flight. While it moves, this requests an
    /// animation frame, so the view is evaluated again with the next
    /// [`Self::frame_time`]; once settled it requests nothing. It completes
    /// immediately with reduced motion, or when no host drives the frame clock.
    /// [`crate::Transition::Theme`] uses the placement theme's state duration.
    ///
    /// ```
    /// # #[cfg(feature = "layout")]
    /// # {
    /// use rxui::prelude::*;
    /// struct Drawer { open: bool }
    /// impl View for Drawer {
    ///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
    ///         let width = cx.animate("width", if self.open { 240. } else { 48. }, Transition::Theme);
    ///         column().width(width).fill_height().background(ThemeColor::Surface)
    ///     }
    /// }
    /// # }
    /// ```
    #[track_caller]
    pub fn animate<V: crate::Interpolate + 'static>(
        &self,
        key: impl std::hash::Hash,
        target: V,
        transition: crate::Transition,
    ) -> V {
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        let hash = BuildHasherDefault::<DefaultHasher>::default().hash_one(key);
        let slot = (
            std::panic::Location::caller(),
            std::any::TypeId::of::<crate::Animated<V>>(),
            hash,
        );
        let clock = self.runtime.motion.get();
        let animates = clock.animates();
        let now = self.runtime.frames.borrow().1;
        let transition = match transition {
            _ if !animates => crate::Transition::None,
            // Peek at the placement theme without subscribing to it.
            #[cfg(feature = "layout")]
            crate::Transition::Theme => {
                let theme = self.runtime.view_theme.borrow();
                crate::Transition::ease(theme.as_ref().map_or_else(
                    || crate::ThemeMotion::default().state,
                    |(theme, _)| theme.sizes().motion.state,
                ))
            }
            other => other,
        };
        let mut state = self.runtime.state.borrow_mut();
        let Some(record) = state.mounts.get_mut(&self.id) else {
            return target;
        };
        let animated = record
            .local
            .entry(slot)
            .or_insert_with(|| Box::new(crate::Animated::new(target.clone())))
            .downcast_mut::<crate::Animated<V>>()
            .expect("animation slot type");
        let retarget = cfg!(debug_assertions) && *animated.target() != target;
        let (value, moving) = step_animation(animated, target, transition, clock, now);
        drop(state);
        if retarget {
            self.runtime.note_move(moves::TARGET);
        } else if moving {
            self.runtime.note_move(moves::TIME);
        }
        if moving {
            self.runtime.frames.borrow_mut().0.insert(self.id);
        }
        value
    }
    /// A handle that drives an [`crate::Animated`] value for this placement after
    /// the builder that captured it has returned, for builders such as
    /// `disclosure` whose target is set by a later builder call.
    pub(crate) fn frame_clock(&self) -> FrameClock {
        FrameClock {
            runtime: self.runtime.clone(),
            mount: self.id,
        }
    }
    /// Theme of this placement, including subtree overrides from `Element::theme`.
    /// A view that reads it is evaluated again when its theme changes. Outside a
    /// `Ui` (for example in `Runtime::evaluate`), this is the default theme.
    #[cfg(feature = "layout")]
    pub fn theme(&self) -> crate::Theme {
        match &mut *self.runtime.view_theme.borrow_mut() {
            Some((theme, read)) => {
                *read = true;
                theme.clone()
            }
            None => crate::Theme::default(),
        }
    }
    /// Logical `[width, height]` of the window this placement is prepared for, or of
    /// the canvas on the web. A view that reads it is evaluated again when the size
    /// changes, before that frame is laid out. Outside a `Ui` (for example in
    /// `Runtime::evaluate`), this is zero.
    #[cfg(feature = "layout")]
    pub fn window_size(&self) -> [f32; 2] {
        let Some((size, _)) = self.runtime.view_window.get() else {
            return [0.; 2];
        };
        self.runtime.view_window.set(Some((size, true)));
        size
    }
    /// Stops this evaluation from depending on the state that it was given.
    #[cfg(feature = "layout")]
    pub(crate) fn forget_owner(&mut self) {
        let owner = self.owner.id();
        self.dependencies.get_mut().remove(&owner);
    }
    #[cfg(feature = "layout")]
    pub(crate) fn follows_owner(&self) -> bool {
        self.dependencies.borrow().contains(&self.owner.id())
    }
    pub(crate) fn commit(&mut self) {
        let next = std::mem::take(self.dependencies.get_mut());
        self.runtime.commit_dependencies(self.id, next);
        #[cfg(feature = "layout")]
        {
            let scrolls = std::mem::take(self.scroll_dependencies.get_mut());
            self.runtime.commit_scroll_reads(self.id, scrolls);
            let anchors = std::mem::take(self.anchor_dependencies.get_mut());
            self.runtime.commit_anchor_reads(self.id, anchors);
        }
        let mut wakeups = self.runtime.wakeups.borrow_mut();
        if let Some(deadline) = self.wakeup.get() {
            wakeups.insert(self.id, deadline);
        } else {
            wakeups.remove(&self.id);
        }
        drop(wakeups);
        self.committed = true;
        if let Some(life) = self.mount.upgrade() {
            if !life.initialized.replace(true)
                && let Some(callback) = self.mount_hook.get_mut().take()
            {
                let mount = self.mount.clone();
                self.runtime.defer(move |cx| {
                    if mount.upgrade().is_some() {
                        callback(cx);
                    }
                });
            }
            let previous = life.unmount.replace(self.unmount_hook.get_mut().take());
            drop(previous);
        }
    }
}
impl<T> Drop for ViewContext<'_, T> {
    fn drop(&mut self) {
        if !self.committed {
            let mut scratch = std::mem::take(self.dependencies.get_mut());
            scratch.clear();
            if let Some(record) = self.runtime.state.borrow_mut().mounts.get_mut(&self.id) {
                record.scratch = scratch;
            }
        }
    }
}

/// Moves `animated` toward `target` at frame time `now`, as
/// [`ViewContext::animate`] does, returning its value and whether it still moves.
fn step_animation<V: crate::Interpolate>(
    animated: &mut crate::Animated<V>,
    target: V,
    transition: crate::Transition,
    clock: crate::animation::Clock,
    now: std::time::Duration,
) -> (V, bool) {
    if clock.animates() {
        // Between frames the frame time is stale: a new move waits for the next one.
        if clock.fresh() {
            animated.resume(now);
        }
        let retarget = *animated.target() != target;
        animated.set(target, transition, now);
        if retarget && !clock.fresh() {
            animated.defer();
        }
    } else if animated.is_animating(now) || *animated.target() != target {
        animated.jump_to(target);
    }
    (animated.value(now), animated.is_animating(now))
}

/// The frame clock of one placement, captured from its view context; see
/// [`ViewContext::frame_clock`].
pub(crate) struct FrameClock {
    runtime: Rc<RuntimeInner>,
    mount: MountId,
}
impl FrameClock {
    /// Moves `animated` toward `target` and returns its value, requesting a
    /// frame for the placement while it moves. Motion completes immediately
    /// when reduced or when no host drives frames.
    pub(crate) fn drive<V: crate::Interpolate>(
        &self,
        animated: &mut crate::Animated<V>,
        target: V,
        transition: crate::Transition,
    ) -> V {
        let clock = self.runtime.motion.get();
        let now = self.runtime.frames.borrow().1;
        let (value, moving) = step_animation(animated, target, transition, clock, now);
        if moving {
            self.runtime.note_move(moves::TIME);
            self.runtime.frames.borrow_mut().0.insert(self.mount);
        }
        value
    }
    /// Queues `f` for the runtime's next flush, for proposals a view decides
    /// on while it is evaluated, such as an expired timeout.
    pub(crate) fn defer(&self, f: impl FnOnce(&mut AppContext<'_>) + 'static) {
        self.runtime.defer(f);
    }
}
