//! Which bindings and parts follow which values.
//!
//! While a binding runs, each value that it reads notes it as a [`Follower`]. A change of the
//! value puts its followers into the queue of their window. A follower whose birth number does
//! not match any more belongs to something that is gone, and is ignored.
use crate::{entity::is_updating, react, record::Site, trace};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    collections::BTreeSet,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    rc::{Rc, Weak},
};

/// Names a binding, a part or a derived value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Follower {
    /// Index of the element, or of the derived value.
    pub element: u32,
    /// Number of the binding, or [`SCOPE`], [`SELECTION`], [`SCROLL`], [`CONDITION`]
    /// or [`ACCESS`].
    pub binding: u16,
    /// Number of the window, or [`DERIVED`] or [`REACTIONS`].
    pub window: u16,
    /// A number that is used once per thread. Zero means nobody.
    pub birth: u32,
}
impl Follower {
    pub const NOBODY: Self = Self {
        element: 0,
        binding: 0,
        window: 0,
        birth: 0,
    };
}
/// The binding number of a part, a condition or a list.
pub(crate) const SCOPE: u16 = u16::MAX;
/// The binding number of a list whose rows read the selection.
pub(crate) const SELECTION: u16 = u16::MAX - 1;
/// The binding number of a scroll area, which follows the jumps of its handle.
pub(crate) const SCROLL: u16 = u16::MAX - 2;
/// The binding number of the condition of a part.
pub(crate) const CONDITION: u16 = u16::MAX - 3;
/// The binding number of the functions of an element for assistive technology.
pub(crate) const ACCESS: u16 = u16::MAX - 4;
/// The window number of derived values.
const DERIVED: u16 = 0;
/// The window number of the handlers of [`crate::Cx::on_change`].
pub(crate) const REACTIONS: u16 = 1;
/// Windows count from this number.
const FIRST_WINDOW: usize = 2;

/// The element number of a note of `cx.notify()`, whose birth number is the ID of the entity. It is
/// the last one in a sorted queue.
pub(crate) const NOTIFIED: u32 = u32::MAX;
// A low, nonzero signature is exactly one source ID. All other sequences and
// high IDs use the tagged form and require a membership check on the next run.
const MULTIPLE: u32 = 1 << 31;
#[derive(Clone, Copy)]
enum Mode {
    Off,
    Fresh,
    Again,
    Single,
    Membership,
    Missing,
}

/// What is running now, for reads of values.
struct Current {
    mode: Cell<Mode>,
    me: Cell<Follower>,
    /// The list of the running row, or nobody.
    list: Cell<Follower>,
    read_selection: Cell<bool>,
    signature: Cell<u32>,
    level: Cell<u32>,
    /// A view is built.
    #[cfg(debug_assertions)]
    builds: Cell<bool>,
}

// A write needs the queue epoch and the recording mode. Keep them in
// one thread-local slot so a closed inspector costs no extra lookup.
pub(crate) struct Changes {
    /// A source queues its followers at most once between queue drains.
    epoch: Cell<u32>,
    values_set: Cell<u32>,
    #[cfg(feature = "devtools")]
    pub wanted: Cell<trace::Wanted>,
}

thread_local! {
    // Register the processor at first use so Wasm pages without this queue never link it.
    #[cfg(target_arch = "wasm32")]
    static RUN_DERIVES: Cell<fn()> = const { Cell::new(|| {}) };
    static CURRENT: Current = const { Current {
        mode: Cell::new(Mode::Off),
        me: Cell::new(Follower::NOBODY), list: Cell::new(Follower::NOBODY),
        read_selection: Cell::new(false), signature: Cell::new(0), level: Cell::new(0),
        #[cfg(debug_assertions)]
        builds: Cell::new(false),
    } };
    static QUEUES: RefCell<Vec<Option<Vec<Follower>>>> = const { RefCell::new(Vec::new()) };
    static NEXT_ID: Cell<u32> = const { Cell::new(1) };
    static NEXT_BIRTH: Cell<u32> = const { Cell::new(1) };
    static NEXT_KEY: Cell<u64> = const { Cell::new(1) };
    pub(crate) static CHANGES: Changes = const { Changes {
        epoch: Cell::new(1),
        values_set: Cell::new(0),
        #[cfg(feature = "devtools")]
        wanted: Cell::new(trace::Wanted::Unknown),
    } };
    /// Increases with each change of state, for the check in debug builds.
    #[cfg(debug_assertions)]
    static TOUCHED: Cell<u32> = const { Cell::new(0) };
    /// Increases when something changes that was read, but not followed.
    #[cfg(debug_assertions)]
    static LOOSE: Cell<u32> = const { Cell::new(0) };
    // A window may never draw another frame. Do not retain sources for cleanup.
    static SWEEPS: RefCell<Vec<Weak<dyn Followed>>> = const { RefCell::new(Vec::new()) };
    static DERIVES: RefCell<Vec<DeriveEntry>> = const { RefCell::new(Vec::new()) };
    static FREE_DERIVES: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    static DERIVING: Cell<bool> = const { Cell::new(false) };
    /// Derived values waiting for an entity update or an outer read to end.
    static LATER: RefCell<Vec<Retry>> = const { RefCell::new(Vec::new()) };
}

#[inline]
fn next(cell: &'static std::thread::LocalKey<Cell<u32>>) -> u32 {
    let n = cell.get();
    // Zero is reserved, and numbers may repeat only after 4 billion of them. A repeated birth does
    // harm only if something old still names the same element or row, and got the same number of 4
    // billion. A follower like that runs its binding once more than needed.
    cell.set(n.checked_add(1).unwrap_or(1));
    n
}
#[inline]
pub(crate) fn new_birth() -> u32 {
    next(&NEXT_BIRTH)
}
pub(crate) fn new_id() -> u32 {
    next(&NEXT_ID)
}
/// A number that never repeats, for maps. A repeated one would replace what is in there.
pub(crate) fn new_key() -> u64 {
    let n = NEXT_KEY.get();
    // Followers have the low half as their birth, where zero is reserved.
    let next = n + 1;
    NEXT_KEY.set(if next as u32 == 0 { next + 1 } else { next });
    n
}
/// The next numbers are used already, as after 4 billion of them.
#[cfg(test)]
pub(crate) fn repeat_numbers() {
    NEXT_BIRTH.set(1);
    NEXT_ID.set(1);
    NEXT_KEY.set(NEXT_KEY.get().max(u64::from(u32::MAX) - 1));
}
#[inline]
pub(crate) fn touch() {
    #[cfg(debug_assertions)]
    TOUCHED.set(TOUCHED.get().wrapping_add(1));
}
#[cfg(debug_assertions)]
pub(crate) fn touched() -> u32 {
    TOUCHED.get()
}
/// Increases with each change of something that a build or a canvas read and does not follow.
#[cfg(debug_assertions)]
pub(crate) fn loose_changes() -> u32 {
    LOOSE.get()
}
/// An entity was updated outside of a listener, so its plain fields can differ.
#[cfg(debug_assertions)]
pub(crate) fn changed_loosely() {
    LOOSE.set(LOOSE.get().wrapping_add(1));
}
pub(crate) fn take_values_set() -> u32 {
    CHANGES.with(|c| c.values_set.replace(0))
}

/// What a run read.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reads {
    /// Zero for a missing subscription. Otherwise a filter for retiring obsolete followers.
    pub signature: u32,
    pub selection: bool,
    level: u32,
}
/// How a run treats the values that it reads.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Track {
    /// Reads are not noted anywhere.
    Off,
    /// The same for the build of a view. Debug builds look again after a change of what it read.
    Build,
    /// Check membership too. A matching hash alone cannot prove subscription.
    Signature(u32),
    /// Registers a follower that has never been registered before.
    Fresh,
    /// Registers a follower that may be registered already.
    Again,
}

/// Runs `f` as the binding `me`. The former state comes back even if `f` panics.
#[inline]
pub(crate) fn run<R>(
    me: Follower,
    list: Follower,
    track: Track,
    f: impl FnOnce() -> R,
) -> (R, Reads) {
    #[cfg(debug_assertions)]
    struct Builds(bool);
    #[cfg(debug_assertions)]
    impl Drop for Builds {
        fn drop(&mut self) {
            CURRENT.with(|c| c.builds.set(self.0));
        }
    }
    #[cfg(debug_assertions)]
    let _builds = Builds(CURRENT.with(|c| c.builds.replace(matches!(track, Track::Build))));
    struct Restore<'a>(&'a Current, Mode, bool, Follower, Follower, u32, u32);
    impl Drop for Restore<'_> {
        fn drop(&mut self) {
            let c = self.0;
            c.mode.set(self.1);
            c.read_selection.set(self.2);
            c.me.set(self.3);
            c.list.set(self.4);
            c.signature.set(self.5);
            c.level.set(self.6);
        }
    }
    let mode = match track {
        Track::Off | Track::Build => Mode::Off,
        Track::Fresh => Mode::Fresh,
        Track::Again => Mode::Again,
        Track::Signature(old) if old & MULTIPLE != 0 => Mode::Membership,
        Track::Signature(_) => Mode::Single,
    };
    // Finding the state of the thread takes a call, so this does it once.
    CURRENT.with(|c| {
        let restore = Restore(
            c,
            c.mode.replace(mode),
            c.read_selection.replace(false),
            c.me.replace(me),
            c.list.replace(list),
            c.signature.replace(0),
            c.level.replace(0),
        );
        let result = f();
        let is_missing = matches!(mode, Mode::Membership) && matches!(c.mode.get(), Mode::Missing);
        let reads = Reads {
            signature: match c.signature.get() {
                _ if is_missing => 0,
                0 => MULTIPLE,
                id => id,
            },
            selection: c.read_selection.get(),
            level: c.level.get(),
        };
        drop(restore);
        (result, reads)
    })
}
/// Whether a binding or a part runs now.
pub(crate) fn is_running() -> bool {
    CURRENT.with(|c| !matches!(c.mode.get(), Mode::Off))
}

/// The window whose binding or part runs now, or zero.
pub(crate) fn current_window() -> u16 {
    CURRENT.with(|current| current.me.get().window)
}

/// Something with followers.
pub(crate) trait Followed {
    fn follow(&self) -> &Follow;
}

#[derive(Default)]
struct Rest {
    followers: Vec<Follower>,
    // Avoid scanning a shared source once for every binding that reads it.
    index: Option<Box<rustc_hash::FxHashSet<Follower>>>,
    /// Followers that are gone are dropped when the list is this long.
    sweep_at: usize,
    /// Keeps the function of a derived value.
    owner: Option<Rc<dyn Any>>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SelectionRead {
    /// The list of the running row did not follow the selection before.
    pub is_new: bool,
    /// The followers should be swept.
    pub sweep: bool,
}
/// The followers of a value, a list or an entity.
pub(crate) struct Follow {
    pub id: u32,
    queued: Cell<u32>,
    first: Cell<Follower>,
    rest: Cell<Option<Box<Rest>>>,
    /// Something read it that does not follow it.
    #[cfg(debug_assertions)]
    is_loose: Cell<bool>,
    /// How often it changed.
    #[cfg(any(debug_assertions, all(target_arch = "wasm32", feature = "dom")))]
    changes: Cell<u32>,
    #[cfg_attr(not(feature = "devtools"), allow(dead_code, reason = "it is empty"))]
    pub info: trace::Info,
}
impl Follow {
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn new() -> Self {
        Self {
            id: new_id(),
            queued: Cell::new(0),
            first: Cell::new(Follower::NOBODY),
            rest: Cell::new(None),
            #[cfg(debug_assertions)]
            is_loose: Cell::new(false),
            #[cfg(any(debug_assertions, all(target_arch = "wasm32", feature = "dom")))]
            changes: Cell::new(0),
            info: trace::Info::new(Site::here()),
        }
    }
    #[cfg(any(debug_assertions, all(target_arch = "wasm32", feature = "dom")))]
    pub fn changes(&self) -> u32 {
        self.changes.get()
    }
    /// Notes a read by something that does not follow it, unless that is a listener.
    #[cfg(debug_assertions)]
    pub fn read_loosely(&self) {
        if CURRENT.with(|c| !matches!(c.mode.get(), Mode::Off) || c.builds.get()) {
            self.is_loose.set(true);
        }
    }
    pub fn set_owner(&self, owner: Rc<dyn Any>) {
        let mut rest = self.rest.take().unwrap_or_default();
        rest.owner = Some(owner);
        self.rest.set(Some(rest));
    }
    #[inline]
    fn note(&self, c: &Current) {
        let old = c.signature.get();
        c.signature.set(if old == 0 {
            self.id
        } else {
            MULTIPLE | (old.rotate_left(5) ^ self.id).wrapping_mul(0x9e37_79b1)
        });
    }
    /// Notes the running binding. Returns true if the list should be swept.
    #[inline]
    #[must_use]
    pub fn read(&self) -> bool {
        #[cfg(debug_assertions)]
        if CURRENT.with(|c| c.builds.get()) {
            self.is_loose.set(true);
        }
        CURRENT.with(|c| {
            !matches!(c.mode.get(), Mode::Off) && {
                self.note(c);
                if matches!(c.mode.get(), Mode::Fresh | Mode::Again) {
                    self.add(c.me.get(), matches!(c.mode.get(), Mode::Fresh))
                } else {
                    if matches!(c.mode.get(), Mode::Membership) && !self.has(c.me.get()) {
                        c.mode.set(Mode::Missing);
                    }
                    false
                }
            }
        })
    }
    /// Notes that the running row reads a selection. Only its list follows then.
    pub fn read_selection(&self) -> SelectionRead {
        let list = CURRENT.with(|c| {
            if matches!(c.mode.get(), Mode::Off) || c.list.get() == Follower::NOBODY {
                return None;
            }
            c.read_selection.set(true);
            self.note(c);
            if matches!(c.mode.get(), Mode::Membership) && !self.has(c.list.get()) {
                c.mode.set(Mode::Missing);
            }
            Some((
                c.list.get(),
                matches!(c.mode.get(), Mode::Fresh | Mode::Again),
            ))
        });
        match list {
            Some((list, true)) => {
                let is_new = !self.has(list);
                SelectionRead {
                    is_new,
                    sweep: is_new && self.add(list, true),
                }
            }
            Some((_, false)) => SelectionRead::default(),
            None => SelectionRead {
                is_new: false,
                sweep: self.read(),
            },
        }
    }
    fn has(&self, me: Follower) -> bool {
        self.first.get() == me || {
            let mut rest = self.rest.take();
            let known = rest.as_mut().is_some_and(|r| {
                if r.followers.len() < 64 {
                    return r.followers.contains(&me);
                }
                let index = r
                    .index
                    .get_or_insert_with(|| Box::new(r.followers.iter().copied().collect()));
                index.contains(&me)
            });
            self.rest.set(rest);
            known
        }
    }
    fn add(&self, me: Follower, fresh: bool) -> bool {
        let first = self.first.get();
        if first == me {
            return false;
        }
        // A value that changed before in this epoch has to queue the new follower too.
        self.queued.set(0);
        if first == Follower::NOBODY {
            self.first.set(me);
            return false;
        }
        let mut rest = self.rest.take().unwrap_or_default();
        let known = match fresh {
            true => rest.followers.last() == Some(&me),
            false => rest.followers.contains(&me),
        };
        if !known {
            rest.followers.push(me);
            if let Some(index) = &mut rest.index {
                index.insert(me);
            }
        }
        let sweep = rest.followers.len() >= rest.sweep_at.max(8);
        if sweep {
            rest.sweep_at = rest.followers.len() * 2;
        }
        self.rest.set(Some(rest));
        sweep
    }
    /// Queues all followers, once per epoch.
    #[cfg_attr(feature = "devtools", track_caller)]
    #[inline]
    pub fn changed(&self) -> trace::Why {
        self.changed_at(Site::here())
    }
    /// The same for a change that something at `site` made.
    pub fn changed_at(&self, site: Site) -> trace::Why {
        CHANGES.with(|changes| self.enqueue(changes, site))
    }
    /// A write to a source counts once, even if its followers already wait.
    #[cfg_attr(feature = "devtools", track_caller)]
    #[inline]
    pub fn written(&self) {
        self.written_at(Site::here());
    }
    pub fn written_at(&self, site: Site) {
        CHANGES.with(|changes| {
            if !self.info.is_hidden() {
                changes.values_set.set(changes.values_set.get() + 1);
                if cfg!(debug_assertions) && is_running() {
                    log::warn!("a binding or a part set a value; it shows only in the next frame");
                }
            }
            self.enqueue(changes, site);
        });
    }
    #[inline]
    fn enqueue(&self, changes: &Changes, site: Site) -> trace::Why {
        let why = trace::changed(changes, self.id, &self.info, site);
        let epoch = changes.epoch.get();
        touch();
        #[cfg(any(debug_assertions, all(target_arch = "wasm32", feature = "dom")))]
        self.changes.set(self.changes.get().wrapping_add(1));
        #[cfg(debug_assertions)]
        if self.is_loose.take() {
            LOOSE.set(LOOSE.get().wrapping_add(1));
        }
        #[cfg(target_arch = "wasm32")]
        crate::value::wake();
        let first = self.first.get();
        if self.queued.replace(epoch) == epoch || first == Follower::NOBODY {
            return why;
        }
        let rest = self.rest.take();
        QUEUES.with_borrow_mut(|queues| {
            let mut push = |f: Follower| {
                if let Some(Some(queue)) = queues.get_mut(f.window as usize) {
                    if queue.len() == queue.capacity() {
                        make_room(queue);
                    }
                    queue.push(f);
                }
            };
            push(first);
            if let Some(rest) = &rest {
                rest.followers.iter().copied().for_each(push);
            }
        });
        trace::queued(&why, || {
            let more = rest.iter().flat_map(|r| r.followers.iter().copied());
            std::iter::once(first).chain(more)
        });
        self.rest.set(rest);
        why
    }
    fn retain(&self, live: impl Fn(Follower) -> bool) {
        if self.first.get() != Follower::NOBODY && !live(self.first.get()) {
            self.first.set(Follower::NOBODY);
        }
        if let Some(mut rest) = self.rest.take() {
            rest.index = None;
            rest.followers.retain(|f| live(*f));
            if self.first.get() == Follower::NOBODY
                && let Some(f) = rest.followers.pop()
            {
                self.first.set(f);
            }
            rest.sweep_at = rest.followers.len() * 2;
            rest.followers.shrink_to(rest.sweep_at);
            if rest.owner.is_some() || !rest.followers.is_empty() {
                self.rest.set(Some(rest));
            }
        }
    }
    /// Each live follower once. The list keeps those that ended or ran again until the next sweep.
    #[cfg(feature = "devtools")]
    pub fn followers(&self) -> Vec<Follower> {
        let rest = self.rest.take();
        let more = rest.iter().flat_map(|r| r.followers.iter().copied());
        let all = std::iter::once(self.first.get()).chain(more);
        let is_alive = |f: &Follower| {
            f.window != DERIVED
                || DERIVES.with_borrow(|all| {
                    let entry = &all[f.element as usize];
                    let node = entry.node.as_ref().filter(|_| entry.birth == f.birth);
                    node.is_some_and(|node| node.strong_count() > 0)
                })
        };
        let all = all.filter(|f| *f != Follower::NOBODY && is_alive(f));
        let mut all: Vec<_> = all.collect();
        self.rest.set(rest);
        all.sort_by_key(|f| (f.window, f.element, f.binding, std::cmp::Reverse(f.birth)));
        all.dedup_by_key(|f| (f.window, f.element, f.binding));
        all
    }
    /// Whether it belongs to a derived value.
    #[cfg(feature = "devtools")]
    pub fn is_derived(&self) -> bool {
        let rest = self.rest.take();
        let is_derived = rest.as_ref().is_some_and(|r| r.owner.is_some());
        self.rest.set(rest);
        is_derived
    }
    #[cfg(test)]
    pub fn len(&self) -> usize {
        let rest = self.rest.take();
        let n = rest.as_ref().map_or(0, |r| r.followers.len());
        self.rest.set(rest);
        n + (self.first.get() != Follower::NOBODY) as usize
    }
}
/// Notes an entity for all windows and movables in `queues`, a set of their numbers modulo 64.
pub(crate) fn notify(entity: u32, queues: u64) {
    QUEUES.with_borrow_mut(|all| {
        for (window, queue) in all.iter_mut().enumerate().skip(FIRST_WINDOW) {
            if queues & queue_bit(window as u16) != 0
                && let Some(queue) = queue
            {
                let note = Follower {
                    element: NOTIFIED,
                    binding: 0,
                    window: window as u16,
                    birth: entity,
                };
                if queue.last() != Some(&note) {
                    if queue.len() == queue.capacity() {
                        make_room(queue);
                    }
                    queue.push(note);
                }
            }
        }
    });
}
/// The number of a queue in the set for [`notify`].
pub(crate) fn queue_bit(queue: u16) -> u64 {
    1 << (queue % 64)
}
/// Nobody takes the queue of something hidden, so it must not grow with each change.
#[cold]
#[inline(never)]
fn make_room(queue: &mut Vec<Follower>) {
    queue.sort_unstable();
    queue.dedup();
    queue.reserve(queue.len().max(64));
}
/// Asks the next frame to drop followers that are gone.
#[cold]
pub(crate) fn request_sweep(value: Rc<dyn Followed>) {
    SWEEPS.with_borrow_mut(|s| s.push(Rc::downgrade(&value)));
}
/// Drops followers that are gone, where a value asked for it.
pub(crate) fn sweep(is_mine: impl Fn(u16) -> bool, live: impl Fn(Follower) -> bool) {
    if SWEEPS.with_borrow(Vec::is_empty) {
        return;
    }
    let sweeps = SWEEPS.take();
    for value in sweeps.iter().filter_map(Weak::upgrade) {
        value.follow().retain(|f| {
            if is_mine(f.window) {
                live(f)
            } else if f.window == DERIVED {
                derive_is_live(f)
            } else if f.window == REACTIONS {
                react::is_live(react::key_of(&f))
            } else {
                QUEUES.with_borrow(|q| q.get(f.window as usize).is_some_and(Option::is_some))
            }
        });
    }
}

/// Makes sure that the queues that belong to no window exist.
pub(crate) fn prepare_queues() {
    QUEUES.with_borrow_mut(|queues| {
        while queues.len() < FIRST_WINDOW {
            queues.push(Some(Vec::new()));
        }
    });
}
/// Reserves a queue and returns the number of the window.
pub(crate) fn open_queue() -> u16 {
    prepare_queues();
    QUEUES.with_borrow_mut(|queues| {
        let free = queues.iter().position(Option::is_none);
        let at = free.unwrap_or_else(|| {
            queues.push(None);
            queues.len() - 1
        });
        queues[at] = Some(Vec::new());
        u16::try_from(at).expect("fewer than 65,536 windows are open")
    })
}
pub(crate) fn close_queue(window: u16) {
    // A window that never opened can end together with the thread, after the queues.
    // While the thread ends, some systems make an empty table.
    let _ = QUEUES.try_with(|q| {
        if let Some(queue) = q.borrow_mut().get_mut(window as usize) {
            *queue = None;
        }
    });
}
/// Whether a queue is not empty, without the changes that derived values can cause.
pub(crate) fn has_changes(queue: u16) -> bool {
    QUEUES.with_borrow(|q| {
        q.get(queue as usize)
            .and_then(Option::as_ref)
            .is_some_and(|q| !q.is_empty())
    })
}
/// Puts a follower back that cannot run now.
pub(crate) fn queue_again(f: Follower) {
    QUEUES.with_borrow_mut(|queues| {
        if let Some(Some(queue)) = queues.get_mut(f.window as usize) {
            queue.push(f);
        }
    });
}
/// Lets all derived values run again, because their functions can be others.
#[cfg(all(feature = "hot-reload", any(unix, test)))]
pub(crate) fn queue_all_derives() {
    let live = DERIVES.with_borrow(|derives| {
        let live = (0..).zip(derives).filter(|(_, d)| d.node.is_some());
        let live = live.map(|(element, d)| Follower {
            element,
            binding: 0,
            window: DERIVED,
            birth: d.birth,
        });
        live.collect::<Vec<_>>()
    });
    live.into_iter().for_each(queue_again);
}
/// The length of a queue.
#[cfg(test)]
pub(crate) fn queue_len(queue: u16) -> usize {
    QUEUES.with_borrow(|q| q[queue as usize].as_ref().map_or(0, Vec::len))
}
pub(crate) fn is_queued(window: u16) -> bool {
    has_changes(window) || has_changes(DERIVED) || has_reactions() || has_later()
}
/// Whether handlers of [`crate::Cx::on_change`] have to run.
pub(crate) fn has_reactions() -> bool {
    has_changes(REACTIONS)
}
/// Whether derived values or handlers have to run.
pub(crate) fn has_values_to_settle() -> bool {
    let is_waiting = |queue: &Option<Vec<Follower>>| queue.as_ref().is_some_and(|q| !q.is_empty());
    QUEUES.with_borrow(|q| q.iter().take(FIRST_WINDOW).any(is_waiting)) || has_later()
}
struct Retry {
    follower: Follower,
    // Ask for one frame immediately. After a blocked attempt, wait for the borrow to end.
    tried: bool,
}
impl Retry {
    fn ready(&self) -> bool {
        DERIVES.with_borrow(|d| {
            let entry = &d[self.follower.element as usize];
            entry.birth != self.follower.birth
                || !entry
                    .node
                    .as_ref()
                    .and_then(Weak::upgrade)
                    .is_some_and(|node| node.busy())
        })
    }
}
fn defer(element: u32, birth: u32) {
    LATER.with_borrow_mut(|later| {
        let follower = Follower {
            element,
            birth,
            binding: 0,
            window: DERIVED,
        };
        if !later.iter().any(|r| r.follower == follower) {
            later.push(Retry {
                follower,
                tried: false,
            });
        }
    });
}
fn has_later() -> bool {
    LATER.with_borrow(|l| l.iter().any(|retry| !retry.tried || retry.ready()))
}
/// Moves the queue of a window into `out`, sorted and without duplicates.
pub(crate) fn take_queue(window: u16, out: &mut Vec<Follower>) {
    out.clear();
    QUEUES.with_borrow_mut(|q| {
        if let Some(Some(queue)) = q.get_mut(window as usize) {
            std::mem::swap(queue, out);
        }
    });
    CHANGES.with(|c| c.epoch.set(c.epoch.get().wrapping_add(1).max(1)));
    // Updates in element order often produce a queue that is already unique.
    if !out.is_sorted_by(|a, b| a < b) {
        out.sort_unstable();
        out.dedup();
    }
}

/// The function of a derived value.
pub(crate) trait Derive {
    /// An outer read still holds the published result.
    fn busy(&self) -> bool;
    fn run(&self);
}
/// Lets the table find a function, which lives as long as `follow`.
pub(crate) fn attach_derive(follow: &Follow, slot: &DeriveSlot, node: Rc<dyn Derive>) {
    DERIVES.with_borrow_mut(|d| d[slot.0 as usize].node = Some(Rc::downgrade(&node)));
    follow.set_owner(Rc::new(node));
}
struct DeriveEntry {
    birth: u32,
    level: u32,
    signature: u32,
    /// Its sources changed, but it could not run yet.
    is_late: bool,
    site: &'static std::panic::Location<'static>,
    node: Option<Weak<dyn Derive>>,
}
/// The place of a derived value in the table. Dropping it frees the place.
pub(crate) struct DeriveSlot(u32);
impl Drop for DeriveSlot {
    fn drop(&mut self) {
        // The table is gone while the thread ends. Some systems then make an empty one.
        let _ = DERIVES.try_with(|d| {
            if let Some(entry) = d.borrow_mut().get_mut(self.0 as usize) {
                entry.node = None;
                entry.birth = 0;
            }
        });
        let _ = FREE_DERIVES.try_with(|f| f.borrow_mut().push(self.0));
    }
}
impl DeriveSlot {
    #[track_caller]
    pub fn new() -> Self {
        #[cfg(target_arch = "wasm32")]
        RUN_DERIVES.set(update_derives);
        let site = std::panic::Location::caller();
        DERIVES.with_borrow_mut(|d| {
            let entry = DeriveEntry {
                birth: new_birth(),
                level: 0,
                signature: 0,
                is_late: false,
                site,
                node: None,
            };
            match FREE_DERIVES.with_borrow_mut(Vec::pop) {
                Some(at) => {
                    d[at as usize] = entry;
                    Self(at)
                }
                None => {
                    d.push(entry);
                    Self(d.len() as u32 - 1)
                }
            }
        })
    }
    /// Brings derived values up to date and notes that the running one depends on this one.
    pub fn read(&self) {
        run_derives();
        let (level, late) = DERIVES.with_borrow(|d| {
            let entry = &d[self.0 as usize];
            (entry.level, entry.is_late.then_some(entry.site))
        });
        if cfg!(debug_assertions)
            && let Some(site) = late
        {
            log::warn!(
                "{site}: a derived value was read while an entity that it needs is updated, so it \
                 still has its last result. Read it before or after the update, or derive it from \
                 values"
            );
        }
        CURRENT.with(|c| c.level.set(c.level.get().max(level + 1)));
    }
    /// Runs the function of this derived value and notes what it reads.
    pub fn track<R>(&self, mut f: impl FnMut() -> R) -> R {
        let at = self.0 as usize;
        let (birth, known) = DERIVES.with_borrow(|d| (d[at].birth, d[at].signature));
        let me = |birth| Follower {
            element: self.0,
            binding: 0,
            window: DERIVED,
            birth,
        };
        let first = match known {
            0 => Track::Fresh,
            _ => Track::Signature(known),
        };
        let (mut result, mut reads) = run(me(birth), Follower::NOBODY, first, &mut f);
        if known != 0 && reads.signature != known {
            // The old followers die with the old birth number.
            let birth = new_birth();
            (result, reads) = run(me(birth), Follower::NOBODY, Track::Fresh, &mut f);
            DERIVES.with_borrow_mut(|d| d[at].birth = birth);
        }
        DERIVES.with_borrow_mut(|d| {
            d[at].signature = reads.signature;
            d[at].level = reads.level;
            d[at].is_late = false;
        });
        result
    }
}
fn derive_is_live(f: Follower) -> bool {
    DERIVES.with_borrow(|d| {
        d.get(f.element as usize)
            .is_some_and(|e| e.birth == f.birth)
    })
}
/// Ends the running function of a derived value, which runs again after the update.
struct Late;
/// Leaves the function of a derived value, because it needs an entity that is being updated. Does
/// nothing if a derived value is not running, or if it has no result yet.
#[cold]
pub(crate) fn leave_derive() {
    if DERIVING.get() {
        // Not a panic for the application, so no message shows.
        resume_unwind(Box::new(Late));
    }
}
/// Runs derived values whose sources changed, those that others depend on first.
pub(crate) fn run_derives() {
    #[cfg(target_arch = "wasm32")]
    RUN_DERIVES.get()();
    #[cfg(not(target_arch = "wasm32"))]
    update_derives();
}
fn update_derives() {
    let later = has_later() && !is_updating();
    if !(later || has_changes(DERIVED)) || DERIVING.replace(true) {
        return;
    }
    if later {
        LATER.with_borrow_mut(|later| {
            later.retain_mut(|retry| {
                retry.tried = true;
                if retry.ready() {
                    queue_again(retry.follower);
                    false
                } else {
                    true
                }
            });
        });
    }
    struct Done;
    impl Drop for Done {
        fn drop(&mut self) {
            DERIVING.set(false);
        }
    }
    let _done = Done;
    let mut queue = Vec::new();
    let mut order = BTreeSet::new();
    let mut runs = rustc_hash::FxHashMap::<u32, u32>::default();
    loop {
        take_queue(DERIVED, &mut queue);
        DERIVES.with_borrow(|d| {
            for f in &queue {
                let entry = &d[f.element as usize];
                if entry.birth == f.birth {
                    order.insert((entry.level, f.element, f.birth));
                }
            }
        });
        let Some((_, at, birth)) = order.pop_first() else {
            return;
        };
        let node = DERIVES.with_borrow(|d| {
            let entry = &d[at as usize];
            let live = entry.birth == birth;
            live.then(|| entry.node.as_ref().and_then(Weak::upgrade))
                .flatten()
        });
        let Some(node) = node else { continue };
        if node.busy() {
            // Only the next settlement can retry. The current one may be inside with().
            defer(at, birth);
            continue;
        }
        let count = runs.entry(at).or_default();
        if *count == react::MOST_RUNS {
            let site = DERIVES.with_borrow(|d| d[at as usize].site);
            log::error!("{site}: stopped derived feedback after {count} runs in one settlement");
            continue;
        }
        *count += 1;
        let me = Follower {
            element: at,
            binding: 0,
            window: DERIVED,
            birth,
        };
        if let Err(panic) = catch_unwind(AssertUnwindSafe(|| {
            let _because = trace::Because::of(&me);
            node.run();
        })) {
            if !panic.is::<Late>() {
                // The next change of a source runs it again.
                let site = DERIVES.with_borrow(|d| d[at as usize].site);
                log::error!("{site}: a derived value panicked, so it keeps its last result");
                continue;
            }
            DERIVES.with_borrow_mut(|d| d[at as usize].is_late = true);
            defer(at, birth);
        }
    }
}
