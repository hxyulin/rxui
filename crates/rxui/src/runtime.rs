use crate::{
    AccessError, AppContext, Context, EffectCycle, Entity, EntityId, MountId, ViewContext,
    entity::EntityCell,
    id::{IdMap, IdSet, next_runtime},
};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    fmt,
    rc::{Rc, Weak},
};

/// What an evaluation read or did that makes its result move by itself.
pub(crate) mod moves {
    /// It read the frame time, asked for a frame or wakeup, or shows a running animation.
    pub(crate) const TIME: u8 = 1;
    /// It gave an animation a new target.
    pub(crate) const TARGET: u8 = 2;
}
type EffectFn = dyn FnOnce(&mut AppContext<'_>);
pub(crate) type LifecycleHook = Box<EffectFn>;
type ObserverFn = dyn Fn(&mut AppContext<'_>);
enum Effect {
    Deferred(Box<EffectFn>),
    Changed(EntityId),
    Observer(Weak<Observer>),
}
pub(crate) enum Release {
    Entity(EntityId),
    Mount(MountId),
    Subscription(EntityId, u64),
    Unmount(LifecycleHook),
}
struct Slot {
    generation: u64,
    value: Option<Weak<dyn Any>>,
    revision: u64,
}
/// Identity of one `ViewContext::use_state` slot: call site, state type and key hash.
pub(crate) type LocalKey = (
    &'static std::panic::Location<'static>,
    std::any::TypeId,
    u64,
);
pub(crate) struct MountRecord {
    life: Weak<MountLife>,
    /// Placement-local state entities, released with the mount.
    pub(crate) local: HashMap<LocalKey, Box<dyn Any>>,
    pub(crate) dependencies: IdSet<EntityId>,
    pub(crate) scratch: IdSet<EntityId>,
    #[cfg(feature = "layout")]
    scroll_reads: Option<Box<crate::scrolling::ScrollReads>>,
    #[cfg(feature = "layout")]
    anchor_reads: Option<Box<crate::anchors::AnchorReads>>,
    pub(crate) motion_read: bool,
    evaluating: bool,
}
pub(crate) struct Bookkeeping {
    slots: Vec<Slot>,
    free: Vec<usize>,
    next_mount: u64,
    next_observer: u64,
    pub(crate) mounts: IdMap<MountId, MountRecord>,
    /// Live mounts whose view has to be evaluated.
    dirty: IdSet<MountId>,
    dependents: IdMap<EntityId, IdSet<MountId>>,
    observers: IdMap<EntityId, Vec<(u64, Weak<Observer>)>>,
    scheduled: IdSet<EntityId>,
    effects: VecDeque<Effect>,
}
#[cfg(feature = "layout")]
impl Bookkeeping {
    /// Whether a placement still exists.
    pub(crate) fn mounted(&self, mount: MountId) -> bool {
        self.mounts
            .get(&mount)
            .is_some_and(|r| r.life.strong_count() != 0)
    }
}
pub(crate) struct RuntimeInner {
    #[cfg(feature = "layout")]
    pub(crate) commands: RefCell<Vec<std::rc::Weak<crate::commands::Registration>>>,
    #[cfg(feature = "layout")]
    pub(crate) focus: RefCell<crate::ui::focus::Queue>,
    /// Command chosen in an open menu, for the `Ui` that dispatched the choice.
    #[cfg(feature = "layout")]
    pub(crate) menu_command: Cell<Option<crate::CommandId>>,
    /// Chosen command no action handled, for the host's standard fallback.
    #[cfg(any(feature = "native", all(feature = "web", target_arch = "wasm32")))]
    pub(crate) menu_fallback: Cell<Option<crate::CommandId>>,
    #[cfg(feature = "layout")]
    pub(crate) keymap: RefCell<Rc<crate::keymap::Installed>>,
    pub(crate) id: u64,
    pub(crate) state: RefCell<Bookkeeping>,
    pub(crate) releases: RefCell<Vec<Release>>,
    flushing: Cell<bool>,
    #[cfg(feature = "tasks")]
    pub(crate) tasks: RefCell<Option<crate::tasks::Tasks>>,
    #[cfg(feature = "tasks")]
    pub(crate) local_tasks: RefCell<Option<crate::tasks::local::LocalTasks>>,
    #[cfg(feature = "native")]
    pub(crate) native: RefCell<Option<std::rc::Rc<crate::native::Commands>>>,
    #[cfg(all(feature = "web", target_arch = "wasm32"))]
    pub(crate) web: RefCell<Option<std::rc::Rc<crate::web::Services>>>,
    /// Mounts that asked to be evaluated on the next frame, and the current frame time.
    pub(crate) frames: RefCell<(IdSet<MountId>, std::time::Duration)>,
    /// Frame clock and reduce-motion preference for animations.
    pub(crate) motion: Cell<crate::animation::Clock>,
    /// One committed deadline per requesting mount; empty on the idle path.
    pub(crate) wakeups: RefCell<IdMap<MountId, std::time::Duration>>,
    /// Timeout of each placement's pending key sequence, by its root mount.
    pub(crate) key_timeouts: RefCell<IdMap<MountId, std::time::Duration>>,
    /// Ui placements with retained motion in flight; each needs further frames.
    pub(crate) animating: Cell<usize>,
    /// Theme of the placement whose view is being evaluated, and whether it was read.
    #[cfg(feature = "layout")]
    pub(crate) view_theme: RefCell<Option<(crate::Theme, bool)>>,
    /// Window size of the placement whose view is being evaluated, and whether it was read.
    #[cfg(feature = "layout")]
    pub(crate) view_window: Cell<Option<([f32; 2], bool)>>,
    /// Counts the changes that can affect every view, such as a hot reload.
    #[cfg(feature = "layout")]
    pub(crate) generation: Cell<u64>,
    /// Which [`moves`] the evaluation noted.
    #[cfg(all(feature = "layout", debug_assertions))]
    pub(crate) view_moves: Cell<u8>,
}

/// The state of an application: its entities, effects and tasks.
///
/// It has no window and runs on one thread. A change marks the views that read it as
/// stale at once. Effects and observers wait until [`Self::flush`], so a host can handle a
/// batch of input first. The runtime does not keep entities alive. `Application` creates
/// and drives one; create your own in a custom host or a test.
pub struct Runtime {
    pub(crate) inner: Rc<RuntimeInner>,
}
impl Default for Runtime {
    fn default() -> Self {
        Self::new()
    }
}
impl Runtime {
    /// Creates an independent runtime identity and empty state graph.
    pub fn new() -> Self {
        Self {
            inner: Rc::new(RuntimeInner {
                #[cfg(feature = "layout")]
                commands: RefCell::new(Vec::new()),
                #[cfg(feature = "layout")]
                focus: Default::default(),
                #[cfg(feature = "layout")]
                menu_command: Cell::new(None),
                #[cfg(any(feature = "native", all(feature = "web", target_arch = "wasm32")))]
                menu_fallback: Cell::new(None),
                #[cfg(feature = "layout")]
                keymap: RefCell::default(),
                id: next_runtime(),
                state: RefCell::new(Bookkeeping {
                    slots: Vec::new(),
                    free: Vec::new(),
                    next_mount: 1,
                    next_observer: 1,
                    mounts: IdMap::default(),
                    dirty: IdSet::default(),
                    dependents: IdMap::default(),
                    observers: IdMap::default(),
                    scheduled: IdSet::default(),
                    effects: VecDeque::new(),
                }),
                releases: RefCell::new(Vec::new()),
                flushing: Cell::new(false),
                #[cfg(feature = "tasks")]
                tasks: RefCell::new(None),
                #[cfg(feature = "tasks")]
                local_tasks: RefCell::new(None),
                #[cfg(feature = "native")]
                native: RefCell::new(None),
                #[cfg(all(feature = "web", target_arch = "wasm32"))]
                web: RefCell::new(None),
                frames: RefCell::new((IdSet::default(), std::time::Duration::ZERO)),
                motion: Cell::new(Default::default()),
                wakeups: RefCell::new(IdMap::default()),
                key_timeouts: RefCell::new(IdMap::default()),
                animating: Cell::new(0),
                #[cfg(feature = "layout")]
                view_theme: RefCell::new(None),
                #[cfg(feature = "layout")]
                view_window: Cell::new(None),
                #[cfg(feature = "layout")]
                generation: Cell::new(0),
                #[cfg(all(feature = "layout", debug_assertions))]
                view_moves: Cell::new(0),
            }),
        }
    }
    /// Executes synchronous application work, retaining deferred notifications for
    /// flush. Multiple entity updates coalesce pending source notifications.
    /// The callback result is ordinary application data, with no rollback semantics.
    pub fn update<R>(&mut self, f: impl FnOnce(&mut AppContext<'_>) -> R) -> R {
        self.inner.synchronize();
        let result = f(&mut AppContext {
            runtime: &self.inner,
            dispatch_mount: None,
        });
        self.inner.synchronize();
        result
    }
    /// Evaluates a mounted owner with tracked reads and weak listener binding.
    /// A normally returned description commits its dependency set and clears dirty.
    /// Panic/access failure preserves the prior dependencies and leaves it dirty.
    /// The callback receives read-only state, and no mutable runtime capability.
    pub fn evaluate<T: 'static, R>(
        &mut self,
        mount: &Mount<T>,
        f: impl FnOnce(&T, &mut ViewContext<'_, T>) -> R,
    ) -> Result<R, AccessError> {
        self.evaluate_checked(mount, |state, cx| Ok(f(state, cx)))
    }
    pub(crate) fn evaluate_checked<T: 'static, R, E: From<AccessError>>(
        &mut self,
        mount: &Mount<T>,
        f: impl FnOnce(&T, &mut ViewContext<'_, T>) -> Result<R, E>,
    ) -> Result<R, E> {
        self.inner.synchronize();
        self.inner.validate(mount.owner.id())?;
        let scratch = {
            let mut state = self.inner.state.borrow_mut();
            let Bookkeeping { mounts, dirty, .. } = &mut *state;
            let record = mounts.get_mut(&mount.id()).ok_or(AccessError::Disposed)?;
            if record.evaluating {
                return Err(AccessError::Evaluating.into());
            }
            record.evaluating = true;
            dirty.insert(mount.id());
            std::mem::take(&mut record.scratch)
        };
        let evaluation = EvaluationLease {
            runtime: &self.inner,
            mount: mount.id(),
        };
        let mut cx = ViewContext::new(
            &self.inner,
            mount.owner.downgrade(),
            Rc::downgrade(&mount.life),
            mount.id(),
            scratch,
        );
        let value = mount
            .owner
            .cell
            .value
            .try_borrow()
            .map_err(|_| AccessError::Borrowed)?;
        let value_ref = value.as_ref().ok_or(AccessError::Borrowed)?;
        let result = f(value_ref, &mut cx)?;
        cx.commit();
        drop(value);
        drop(cx);
        drop(evaluation);
        self.inner.synchronize();
        Ok(result)
    }
    /// Starts an animation frame at `time`, a monotonic host clock such as the time
    /// since startup. Mounts whose views called `ViewContext::request_animation_frame`
    /// since the previous frame, and views whose wakeup deadline is due, become
    /// dirty, so the next `Ui::prepare` evaluates them
    /// with this frame time. Returns whether any live mount was invalidated.
    ///
    /// Calling it also starts the animation clock: until the first call, implicit
    /// transitions and `ViewContext::animate` complete immediately, so hosts that
    /// never drive frames see final values.
    pub fn begin_frame(&mut self, time: std::time::Duration) -> bool {
        self.inner.synchronize();
        let mut clock = self.inner.motion.get();
        clock.started = true;
        clock.frame = clock.frame.wrapping_add(1);
        self.inner.motion.set(clock);
        let mut requested = {
            let mut frames = self.inner.frames.borrow_mut();
            frames.1 = time;
            std::mem::take(&mut frames.0)
        };
        for wakeups in [&self.inner.wakeups, &self.inner.key_timeouts] {
            wakeups.borrow_mut().retain(|id, deadline| {
                if *deadline <= time {
                    requested.insert(*id);
                    false
                } else {
                    true
                }
            });
        }
        let mut state = self.inner.state.borrow_mut();
        let mut invalidated = false;
        for id in requested {
            if (state.mounts.get(&id)).is_some_and(|record| record.life.strong_count() != 0) {
                state.dirty.insert(id);
                invalidated = true;
            }
        }
        invalidated
    }
    /// Earliest deadline requested by a live view, in the same monotonic clock as
    /// [`Self::begin_frame`]. Hosts wake at this time, call `begin_frame`, then
    /// prepare dirty placements. A due request is consumed once; dirty state
    /// persists if its placement cannot be prepared yet.
    pub fn next_wakeup(&self) -> Option<std::time::Duration> {
        self.inner.synchronize();
        let state = self.inner.state.borrow();
        self.inner
            .wakeups
            .borrow()
            .iter()
            .chain(self.inner.key_timeouts.borrow().iter())
            .filter(|(id, _)| {
                state
                    .mounts
                    .get(id)
                    .is_some_and(|r| r.life.strong_count() != 0)
            })
            .map(|(_, at)| *at)
            .min()
    }
    /// Deadline for one live placement mount. Returns `None` for stale or foreign
    /// identities. Use `Ui::mount_ids` to aggregate only a particular window's mounts.
    pub fn mount_wakeup(&self, mount: MountId) -> Option<std::time::Duration> {
        self.inner.synchronize();
        self.inner
            .state
            .borrow()
            .mounts
            .get(&mount)
            .filter(|r| r.life.strong_count() != 0)
            .and_then(|_| {
                let view = self.inner.wakeups.borrow().get(&mount).copied();
                let keys = self.inner.key_timeouts.borrow().get(&mount).copied();
                view.into_iter().chain(keys).min()
            })
    }
    /// Whether a view asked for another frame since the last [`Self::begin_frame`],
    /// or a `Ui` placement has a transition in flight (`Ui::is_animating`).
    /// Hosts schedule a redraw when this is true after preparation, and stay idle
    /// otherwise.
    pub fn animation_frame_requested(&self) -> bool {
        !self.inner.frames.borrow().0.is_empty() || self.inner.animating.get() != 0
    }
    /// Selects the reduce-motion preference. While it is on, implicit transitions,
    /// overlay enter/exit motion and `ViewContext::animate` complete immediately,
    /// including any that are in flight at the next frame. Native hosts set it from
    /// the operating system's accessibility setting; applications may override it.
    /// A changed preference invalidates views that have read it, including static
    /// reduced-motion indicators, so they can resume without a model update.
    pub fn set_reduce_motion(&self, reduce: bool) {
        self.inner.set_reduce_motion(reduce);
    }
    /// The reduce-motion preference; off by default.
    pub fn reduce_motion(&self) -> bool {
        self.inner.motion.get().reduce_motion
    }
    /// Checks a live mount's dirty flag in O(1), without allocating a collection.
    pub fn is_dirty<T>(&self, mount: &Mount<T>) -> Result<bool, AccessError> {
        if mount.id().runtime != self.inner.id {
            return Err(AccessError::WrongRuntime);
        }
        self.inner.synchronize();
        let state = self.inner.state.borrow();
        if !state.mounts.contains_key(&mount.id()) {
            return Err(AccessError::Disposed);
        }
        Ok(state.dirty.contains(&mount.id()))
    }
    /// Collects live dirty mount identities for a host's evaluation phase.
    pub fn dirty_mounts(&self) -> Vec<MountId> {
        self.inner.synchronize();
        let state = self.inner.state.borrow();
        let live =
            |id: &MountId| (state.mounts.get(id)).is_some_and(|r| r.life.strong_count() != 0);
        state.dirty.iter().copied().filter(live).collect()
    }
    /// Monotonic entity update revision, useful for retained preparation caches.
    /// It increments once per update scope, not once per changed field, and not
    /// for scopes that call `Context::unchanged`.
    pub fn revision<T>(&self, entity: &Entity<T>) -> Result<u64, AccessError> {
        self.inner.validate(entity.id())?;
        Ok(self.inner.state.borrow().slots[entity.id().slot].revision)
    }
    /// Runs deferred effects/observers after prior update scopes have ended.
    /// A bounded callback budget stops notification cycles. Already performed
    /// mutations remain; remaining queued work can be inspected/retried or cleared.
    pub fn flush(&mut self) -> Result<(), EffectCycle> {
        self.flush_with_limit(1024)
    }
    /// Selects the maximum number of callbacks executed by this flush.
    /// Zero permits cleanup and empty queues but cannot execute pending callbacks.
    pub fn flush_with_limit(&mut self, limit: usize) -> Result<(), EffectCycle> {
        profiling::scope!("rxui::Runtime::flush");
        self.inner.synchronize();
        if self.inner.flushing.replace(true) {
            return Err(EffectCycle);
        }
        let flushing = FlushLease(&self.inner.flushing);
        let mut executed = 0;
        loop {
            // Notification expansion is internal; each live observer becomes one
            // queued callback so budget exhaustion never discards later observers.
            let next = self.inner.state.borrow_mut().effects.pop_front();
            let Some(effect) = next else { break };
            match effect {
                Effect::Changed(source) => {
                    let mut state = self.inner.state.borrow_mut();
                    let Bookkeeping {
                        scheduled,
                        observers,
                        effects,
                        ..
                    } = &mut *state;
                    scheduled.remove(&source);
                    if let Some(observers) = observers.get(&source) {
                        for (_, weak) in observers.iter().rev() {
                            effects.push_front(Effect::Observer(weak.clone()));
                        }
                    }
                }
                Effect::Observer(weak) => {
                    if let Some(observer) = weak.upgrade() {
                        if executed == limit {
                            self.inner
                                .state
                                .borrow_mut()
                                .effects
                                .push_front(Effect::Observer(weak));
                            return Err(EffectCycle);
                        }
                        executed += 1;
                        (observer.callback)(&mut AppContext {
                            runtime: &self.inner,
                            dispatch_mount: None,
                        });
                    }
                }
                Effect::Deferred(callback) => {
                    if executed == limit {
                        self.inner
                            .state
                            .borrow_mut()
                            .effects
                            .push_front(Effect::Deferred(callback));
                        return Err(EffectCycle);
                    }
                    executed += 1;
                    callback(&mut AppContext {
                        runtime: &self.inner,
                        dispatch_mount: None,
                    });
                }
            }
            self.inner.synchronize();
        }
        drop(flushing);
        Ok(())
    }
    /// Discards pending effects/notifications while keeping state and dirty mounts.
    /// Useful after a diagnosed observer cycle. It does not undo mutations.
    pub fn clear_effects(&mut self) {
        let effects = {
            let mut state = self.inner.state.borrow_mut();
            state.scheduled.clear();
            std::mem::take(&mut state.effects)
        };
        // User captures may dispose entities/subscriptions; drop outside metadata borrows.
        drop(effects);
        self.inner.synchronize();
    }
    /// Processes queued entity/mount/subscription disposal without invoking callbacks.
    pub fn synchronize(&mut self) {
        self.inner.synchronize();
    }
}

/// One mounted instance of a view.
///
/// Clones refer to the same instance. Mounting an entity twice creates two instances.
pub struct Mount<T: 'static> {
    pub(crate) owner: Entity<T>,
    pub(crate) life: Rc<MountLife>,
}
impl<T> Clone for Mount<T> {
    fn clone(&self) -> Self {
        Self {
            owner: self.owner.clone(),
            life: self.life.clone(),
        }
    }
}
impl<T> fmt::Debug for Mount<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Mount").field(&self.id()).finish()
    }
}
impl<T> Mount<T> {
    /// Captures a weak task scope for this mount, independent of sibling mounts.
    #[cfg(feature = "tasks")]
    pub fn task_scope(&self) -> crate::TaskScope {
        crate::TaskScope::new(Rc::downgrade(&self.life), self.id().runtime)
    }
    /// Placement identity; independent of the owner's identity.
    pub fn id(&self) -> MountId {
        self.life.id
    }
    /// Persistent state retained by this mount.
    pub fn entity(&self) -> &Entity<T> {
        &self.owner
    }
}
pub(crate) struct MountLife {
    pub(crate) id: MountId,
    runtime: Weak<RuntimeInner>,
    pub(crate) initialized: Cell<bool>,
    pub(crate) unmount: RefCell<Option<LifecycleHook>>,
}
impl Drop for MountLife {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.upgrade() {
            let mut releases = runtime.releases.borrow_mut();
            releases.push(Release::Mount(self.id));
            if let Some(callback) = self.unmount.get_mut().take() {
                releases.push(Release::Unmount(callback));
            }
        }
    }
}
struct Observer {
    source: EntityId,
    serial: u64,
    runtime: Weak<RuntimeInner>,
    callback: Box<ObserverFn>,
}
impl Drop for Observer {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.upgrade() {
            runtime
                .releases
                .borrow_mut()
                .push(Release::Subscription(self.source, self.serial));
        }
    }
}
/// Keeps a change observer registered.
///
/// Dropping the last clone removes the observer. It does not keep the observed entity alive.
#[must_use = "dropping the subscription immediately removes its observer"]
pub struct Subscription {
    observer: Rc<Observer>,
}
impl Clone for Subscription {
    fn clone(&self) -> Self {
        Self {
            observer: self.observer.clone(),
        }
    }
}
impl fmt::Debug for Subscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Subscription")
            .field("source", &self.observer.source)
            .finish_non_exhaustive()
    }
}

impl RuntimeInner {
    #[cfg(any(feature = "native", feature = "devtools"))]
    pub(crate) fn frame_requested(&self, mount: MountId) -> bool {
        self.frames.borrow().0.contains(&mount)
    }
    pub(crate) fn validate(&self, id: EntityId) -> Result<(), AccessError> {
        if id.runtime != self.id {
            return Err(AccessError::WrongRuntime);
        }
        let state = self.state.borrow();
        let slot = state.slots.get(id.slot).ok_or(AccessError::Disposed)?;
        if slot.generation != id.generation
            || slot.value.as_ref().is_none_or(|v| v.strong_count() == 0)
        {
            return Err(AccessError::Disposed);
        }
        Ok(())
    }
    pub(crate) fn create<T: 'static>(
        self: &Rc<Self>,
        init: impl FnOnce(&mut Context<'_, T>) -> T,
    ) -> Entity<T> {
        self.synchronize();
        let id = {
            let mut state = self.state.borrow_mut();
            let slot = if let Some(index) = state.free.pop() {
                index
            } else {
                let index = state.slots.len();
                state.slots.push(Slot {
                    generation: 1,
                    value: None,
                    revision: 0,
                });
                index
            };
            EntityId {
                runtime: self.id,
                slot,
                generation: state.slots[slot].generation,
            }
        };
        let entity = Entity {
            cell: Rc::new(EntityCell {
                id,
                runtime: Rc::downgrade(self),
                value: RefCell::new(None),
                valid: Cell::new(true),
            }),
        };
        let erased: Rc<dyn Any> = entity.cell.clone();
        self.state.borrow_mut().slots[id.slot].value = Some(Rc::downgrade(&erased));
        drop(erased);
        let mut initialization = InitializationLease {
            runtime: self,
            cell: &entity.cell,
            initialized: false,
        };
        let value = init(&mut Context::new(self, entity.downgrade()));
        *entity.cell.value.borrow_mut() = Some(value);
        initialization.initialized = true;
        drop(initialization);
        entity
    }
    pub(crate) fn set_reduce_motion(&self, reduce: bool) {
        let mut clock = self.motion.get();
        if clock.reduce_motion == reduce {
            return;
        }
        clock.reduce_motion = reduce;
        self.motion.set(clock);
        let mut state = self.state.borrow_mut();
        let Bookkeeping { mounts, dirty, .. } = &mut *state;
        dirty.extend(
            (mounts.iter())
                .filter(|(_, record)| record.motion_read)
                .map(|(id, _)| *id),
        );
    }
    pub(crate) fn mount<T: 'static>(
        self: &Rc<Self>,
        owner: &Entity<T>,
    ) -> Result<Mount<T>, AccessError> {
        self.validate(owner.id())?;
        self.synchronize();
        let id = {
            let mut state = self.state.borrow_mut();
            let serial = state.next_mount;
            state.next_mount = serial
                .checked_add(1)
                .expect("RXUI mount identity space exhausted");
            MountId {
                runtime: self.id,
                serial,
            }
        };
        let life = Rc::new(MountLife {
            id,
            runtime: Rc::downgrade(self),
            initialized: Cell::new(false),
            unmount: RefCell::new(None),
        });
        let mut state = self.state.borrow_mut();
        state.dirty.insert(id);
        state.mounts.insert(
            id,
            MountRecord {
                life: Rc::downgrade(&life),
                local: HashMap::new(),
                dependencies: IdSet::default(),
                scratch: IdSet::default(),
                #[cfg(feature = "layout")]
                scroll_reads: None,
                #[cfg(feature = "layout")]
                anchor_reads: None,
                motion_read: false,
                evaluating: false,
            },
        );
        Ok(Mount {
            owner: owner.clone(),
            life,
        })
    }
    #[cfg(feature = "layout")]
    pub(crate) fn invalidate_mount(&self, id: MountId) {
        let mut state = self.state.borrow_mut();
        if state.mounts.contains_key(&id) {
            state.dirty.insert(id);
        }
    }
    #[cfg(feature = "layout")]
    pub(crate) fn invalidate_mounts(&self) {
        self.generation.set(self.generation.get() + 1);
        let mut state = self.state.borrow_mut();
        let Bookkeeping { mounts, dirty, .. } = &mut *state;
        dirty.extend(mounts.keys());
    }
    /// Notes one of [`moves`] for the check of `ViewContext::memo` in debug builds.
    #[cfg_attr(
        not(all(feature = "layout", debug_assertions)),
        expect(unused_variables)
    )]
    #[inline]
    pub(crate) fn note_move(&self, kind: u8) {
        #[cfg(all(feature = "layout", debug_assertions))]
        self.view_moves.set(self.view_moves.get() | kind);
    }
    /// [`Runtime::is_dirty`] for a mount that its caller keeps alive in this runtime.
    #[cfg(feature = "layout")]
    #[inline]
    pub(crate) fn mount_dirty(&self, id: MountId) -> bool {
        self.synchronize();
        let state = self.state.borrow();
        !state.dirty.is_empty() && state.dirty.contains(&id)
    }
    pub(crate) fn mount_live(&self, id: MountId) -> bool {
        id.runtime == self.id
            && self
                .state
                .borrow()
                .mounts
                .get(&id)
                .is_some_and(|r| r.life.strong_count() != 0)
    }
    pub(crate) fn changed(&self, source: EntityId) {
        let mut state = self.state.borrow_mut();
        state.slots[source.slot].revision = state.slots[source.slot].revision.saturating_add(1);
        let Bookkeeping {
            dirty, dependents, ..
        } = &mut *state;
        if let Some(ids) = dependents.get(&source) {
            dirty.extend(ids);
        }
        if state.observers.contains_key(&source) && state.scheduled.insert(source) {
            state.effects.push_back(Effect::Changed(source));
        }
    }
    pub(crate) fn defer(&self, f: impl FnOnce(&mut AppContext<'_>) + 'static) {
        self.state
            .borrow_mut()
            .effects
            .push_back(Effect::Deferred(Box::new(f)));
    }
    pub(crate) fn observe<T: 'static>(
        self: &Rc<Self>,
        source: &Entity<T>,
        callback: impl Fn(&Entity<T>, &mut AppContext<'_>) + 'static,
    ) -> Result<Subscription, AccessError> {
        self.validate(source.id())?;
        self.synchronize();
        let serial = {
            let mut state = self.state.borrow_mut();
            let id = state.next_observer;
            state.next_observer = id
                .checked_add(1)
                .expect("RXUI observer identity space exhausted");
            id
        };
        let weak = source.downgrade();
        let observer = Rc::new(Observer {
            source: source.id(),
            serial,
            runtime: Rc::downgrade(self),
            callback: Box::new(move |cx| {
                if let Some(source) = weak.upgrade() {
                    callback(&source, cx);
                }
            }),
        });
        self.state
            .borrow_mut()
            .observers
            .entry(source.id())
            .or_default()
            .push((serial, Rc::downgrade(&observer)));
        Ok(Subscription { observer })
    }
    #[cfg(feature = "layout")]
    pub(crate) fn commit_scroll_reads(
        &self,
        mount: MountId,
        handles: crate::scrolling::ScrollDependencies,
    ) {
        let old = self
            .state
            .borrow_mut()
            .mounts
            .get_mut(&mount)
            .expect("evaluating mount")
            .scroll_reads
            .take();
        drop(old);
        if !handles.is_empty() {
            let reads = crate::scrolling::ScrollReads::new(mount, handles);
            self.state
                .borrow_mut()
                .mounts
                .get_mut(&mount)
                .expect("evaluating mount")
                .scroll_reads = Some(Box::new(reads));
        }
    }
    #[cfg(feature = "layout")]
    pub(crate) fn commit_anchor_reads(
        &self,
        mount: MountId,
        handles: crate::anchors::AnchorDependencies,
    ) {
        let set = |reads| {
            let mut state = self.state.borrow_mut();
            let record = state.mounts.get_mut(&mount).expect("evaluating mount");
            std::mem::replace(&mut record.anchor_reads, reads)
        };
        // Dropping the old reads unregisters this mount, so it comes first.
        drop(set(None));
        if !handles.is_empty() {
            let reads = crate::anchors::AnchorReads::new(mount, handles);
            set(Some(Box::new(reads)));
        }
    }
    pub(crate) fn commit_dependencies(&self, mount: MountId, next: IdSet<EntityId>) {
        let mut state = self.state.borrow_mut();
        let mut old = std::mem::take(
            &mut state
                .mounts
                .get_mut(&mount)
                .expect("evaluating mount")
                .dependencies,
        );
        for id in old.difference(&next) {
            if let Some(ids) = state.dependents.get_mut(id) {
                ids.remove(&mount);
                if ids.is_empty() {
                    state.dependents.remove(id);
                }
            }
        }
        for id in next.difference(&old) {
            state.dependents.entry(*id).or_default().insert(mount);
        }
        old.clear();
        let record = state.mounts.get_mut(&mount).expect("evaluating mount");
        record.dependencies = next;
        record.scratch = old;
        state.dirty.remove(&mount);
    }
    #[inline]
    pub(crate) fn synchronize(&self) {
        if !self.releases.borrow().is_empty() {
            self.release();
        }
    }
    fn release(&self) {
        // Dropping local state or cancelled callbacks can release more mounts.
        // Finish the cascade before exposing lifecycle or scheduling queries.
        loop {
            let releases = std::mem::take(&mut *self.releases.borrow_mut());
            if releases.is_empty() {
                return;
            }
            let mut state = self.state.borrow_mut();
            // Local state values run user Drop code; release them after the borrow ends.
            let mut local = Vec::new();
            #[cfg(feature = "tasks")]
            let mut disposed_owners = IdSet::default();
            for release in releases {
                match release {
                    Release::Unmount(callback) => {
                        state.effects.push_back(Effect::Deferred(callback));
                    }
                    Release::Entity(id) => {
                        let Some(slot) = state.slots.get_mut(id.slot) else {
                            continue;
                        };
                        if slot.generation != id.generation
                            || slot.value.as_ref().is_some_and(|v| v.strong_count() != 0)
                        {
                            continue;
                        }
                        slot.value = None;
                        slot.revision = 0;
                        if let Some(generation) = slot.generation.checked_add(1) {
                            slot.generation = generation;
                            state.free.push(id.slot);
                        }
                        if let Some(ids) = state.dependents.remove(&id) {
                            for mount in ids {
                                if let Some(r) = state.mounts.get_mut(&mount) {
                                    r.dependencies.remove(&id);
                                    state.dirty.insert(mount);
                                }
                            }
                        }
                        state.observers.remove(&id);
                        #[cfg(feature = "tasks")]
                        disposed_owners.insert(id);
                    }
                    Release::Mount(id) => {
                        self.wakeups.borrow_mut().remove(&id);
                        self.key_timeouts.borrow_mut().remove(&id);
                        state.dirty.remove(&id);
                        if let Some(record) = state.mounts.remove(&id) {
                            local.push(record.local);
                            for source in record.dependencies {
                                if let Some(ids) = state.dependents.get_mut(&source) {
                                    ids.remove(&id);
                                    if ids.is_empty() {
                                        state.dependents.remove(&source);
                                    }
                                }
                            }
                        }
                    }
                    Release::Subscription(source, serial) => {
                        if let Some(observers) = state.observers.get_mut(&source) {
                            observers.retain(|(id, _)| *id != serial);
                            if observers.is_empty() {
                                state.observers.remove(&source);
                            }
                        }
                    }
                }
            }
            drop(state);
            drop(local);
            #[cfg(feature = "tasks")]
            {
                let callbacks = {
                    let mut slot = self.tasks.borrow_mut();
                    if let Some(tasks) = slot.as_mut()
                        && !disposed_owners.is_empty()
                    {
                        tasks.cancel_owners(&disposed_owners)
                    } else {
                        Vec::new()
                    }
                };
                drop(callbacks);
                let callbacks = self
                    .tasks
                    .borrow_mut()
                    .as_mut()
                    .map(|tasks| tasks.cancel_mounts());
                drop(callbacks);
                let callbacks = self
                    .local_tasks
                    .borrow_mut()
                    .as_mut()
                    .map(|tasks| tasks.cancel_disposed(&disposed_owners));
                drop(callbacks);
            }
        }
    }
}
struct EvaluationLease<'a> {
    runtime: &'a Rc<RuntimeInner>,
    mount: MountId,
}
impl Drop for EvaluationLease<'_> {
    fn drop(&mut self) {
        if let Some(r) = self.runtime.state.borrow_mut().mounts.get_mut(&self.mount) {
            r.evaluating = false;
        }
    }
}
struct FlushLease<'a>(&'a Cell<bool>);
impl Drop for FlushLease<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

struct InitializationLease<'a, T> {
    runtime: &'a Rc<RuntimeInner>,
    cell: &'a EntityCell<T>,
    initialized: bool,
}
impl<T> Drop for InitializationLease<'_, T> {
    fn drop(&mut self) {
        if !self.initialized {
            self.cell.valid.set(false);
            self.runtime.state.borrow_mut().slots[self.cell.id.slot].value = None;
            self.runtime
                .releases
                .borrow_mut()
                .push(Release::Entity(self.cell.id));
        }
    }
}
