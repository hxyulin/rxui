//! Code of an entity that runs after a value changed, before the bindings of the frame.
use crate::{
    entity::{Attached, Cx, Entity, WeakEntity},
    follow::{self, Follower, REACTIONS, Track, new_key, run_derives, take_queue},
    hot,
    record::Site,
    timer::Task,
    trace,
    value::Source,
};
use rustc_hash::FxHashMap;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    fmt,
    marker::PhantomData,
    rc::Rc,
};

/// How often a handler can run in one frame.
pub(crate) const MOST_RUNS: u32 = 100;

trait React {
    fn run(&self);
    /// Its place, if nobody has reported it yet.
    fn report(&self) -> Option<Site>;
}
struct Watch<F> {
    run: F,
    site: Site,
    is_reported: Cell<bool>,
}
impl<F: Fn()> React for Watch<F> {
    fn run(&self) {
        (self.run)();
    }
    fn report(&self) -> Option<Site> {
        (!self.is_reported.replace(true)).then_some(self.site)
    }
}
thread_local! {
    // Register the processor at first use so Wasm pages without this queue never link it.
    #[cfg(target_arch = "wasm32")]
    static RUN_HANDLERS: Cell<fn()> = const { Cell::new(|| {}) };
    /// By [`key_of`] their follower, which also gives their order.
    static HANDLERS: RefCell<FxHashMap<u64, Rc<dyn React>>> = RefCell::default();
}
/// Belongs to the entity, and ends the handler with it.
pub(crate) struct End(u64);
impl Attached for End {
    fn is_live(&self) -> bool {
        is_live(self.0)
    }
}
impl Drop for End {
    fn drop(&mut self) {
        end(self.0);
    }
}
/// The number of a handler, from both halves in its follower.
pub(crate) fn key_of(f: &Follower) -> u64 {
    u64::from(f.element) << 32 | u64::from(f.birth)
}
fn follower_of(key: u64) -> Follower {
    Follower {
        element: (key >> 32) as u32,
        binding: 0,
        window: REACTIONS,
        birth: key as u32,
    }
}
pub(crate) fn end(key: u64) {
    // The map is gone while the thread ends.
    let node = HANDLERS.try_with(|h| h.borrow_mut().remove(&key));
    // This may run code of the application.
    drop(node);
}
/// Names a handler of [`Cx::on_change`]. The handler belongs to its entity, so dropping this changes
/// nothing.
///
/// A handler keeps its source until it ends. So an entity that watches something that goes before
/// it, such as an open document, keeps [`Self::into_task`] with it:
///
/// ```
/// # extern crate rxui_core as rxui;
/// # use rxui::{Cx, Entity, Task, Value};
/// struct Editor {
///     open: Vec<(Value<String>, Task)>,
///     is_changed: bool,
/// }
/// impl Editor {
///     fn open(&mut self, text: Value<String>, cx: &mut Cx<'_, Self>) {
///         let watch = cx.on_change(&text, |this, _, _| this.is_changed = true);
///         self.open.push((text, watch.into_task()));
///     }
///     fn close(&mut self, index: usize) {
///         self.open.remove(index); // also ends the handler
///     }
/// }
/// # let editor = Entity::new(Editor { open: Vec::new(), is_changed: false });
/// # editor.update(|this, cx| this.open(Value::default(), cx));
/// # editor.update(|this, _| this.close(0));
/// ```
pub struct Reaction {
    key: u64,
    /// The handler is in this thread.
    thread: PhantomData<Rc<()>>,
}
impl Reaction {
    /// Makes a task, which ends the handler when it is dropped.
    pub fn into_task(self) -> Task {
        Task::of_reaction(self.key)
    }
    /// Tells later whether the handler still exists.
    #[cfg(debug_assertions)]
    pub(crate) fn liveness(&self) -> impl Fn() -> bool + 'static {
        let key = self.key;
        move || is_live(key)
    }
}
impl fmt::Debug for Reaction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Reaction")
    }
}

pub(crate) fn is_live(key: u64) -> bool {
    HANDLERS.with_borrow(|h| h.contains_key(&key))
}
#[track_caller]
pub(crate) fn on_change<V: 'static, S: Source>(
    entity: WeakEntity<V>,
    source: &S,
    f: impl Fn(&mut V, <S::Item as ToOwned>::Owned, &mut Cx<'_, V>) + 'static,
) -> (Reaction, End)
where
    S::Item: ToOwned,
{
    let read = source.clone();
    register(
        || source.with(|_| ()),
        move || {
            if let Some(entity) = entity.upgrade() {
                // A copy, so that the function can set the same value.
                let new = read.with(ToOwned::to_owned);
                entity.update(|view, cx| hot::call(|| f(view, new, cx)));
            }
        },
    )
}

#[track_caller]
pub(crate) fn observe<V: 'static, U: 'static>(
    entity: WeakEntity<V>,
    source: &Entity<U>,
    f: impl Fn(&mut V, &Entity<U>, &mut Cx<'_, V>) + 'static,
) -> (Reaction, End) {
    let weak = source.downgrade();
    let (reaction, end) = register(
        || source.follow(),
        move || {
            if let (Some(entity), Some(child)) = (entity.upgrade(), weak.upgrade()) {
                entity.update(|view, cx| hot::call(|| f(view, &child, cx)));
            }
        },
    );
    // Either endpoint can disappear first. Release the callback with the first one.
    source.attach(End(reaction.key));
    (reaction, end)
}

#[track_caller]
fn register(follow_source: impl FnOnce(), run: impl Fn() + 'static) -> (Reaction, End) {
    #[cfg(target_arch = "wasm32")]
    RUN_HANDLERS.set(run_handlers);
    follow::prepare_queues();
    let key = new_key();
    let me = follower_of(key);
    let node = Rc::new(Watch {
        run,
        site: Site::here(),
        is_reported: Cell::new(false),
    });
    HANDLERS.with_borrow_mut(|h| h.insert(key, node));
    follow::run(me, Follower::NOBODY, Track::Fresh, follow_source);
    let reaction = Reaction {
        key,
        thread: PhantomData,
    };
    (reaction, End(key))
}

/// Brings derived values up to date and runs handlers, until nothing changes any more.
pub(crate) fn settle() {
    if !follow::has_values_to_settle() {
        return;
    }
    run_derives();
    #[cfg(target_arch = "wasm32")]
    RUN_HANDLERS.get()();
    #[cfg(not(target_arch = "wasm32"))]
    run_handlers();
}
fn run_handlers() {
    let mut queue = Vec::new();
    let mut waiting = BTreeSet::new();
    let mut runs = FxHashMap::<u64, u32>::default();
    let mut is_loop = false;
    loop {
        take_queue(REACTIONS, &mut queue);
        waiting.extend(queue.iter().map(key_of));
        let Some(key) = waiting.pop_first() else {
            break;
        };
        let Some(node) = HANDLERS.with_borrow(|h| h.get(&key).cloned()) else {
            continue;
        };
        let count = runs.entry(key).or_default();
        if *count == MOST_RUNS {
            is_loop = true;
            continue;
        }
        *count += 1;
        if let Err(error) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            {
                let _because = trace::Because::of(&follower_of(key));
                node.run();
            }
            run_derives();
        })) {
            for key in waiting {
                follow::queue_again(follower_of(key));
            }
            std::panic::resume_unwind(error);
        }
    }
    if is_loop {
        report(runs);
    }
}
#[cold]
fn report(runs: FxHashMap<u64, u32>) {
    // Those that take part ran about equally often.
    let mut all: Vec<_> = runs.into_iter().filter(|r| r.1 > MOST_RUNS / 2).collect();
    all.sort_unstable();
    let sites: Vec<_> = HANDLERS.with_borrow(|h| {
        let nodes = all.iter().filter_map(|(key, _)| h.get(key));
        nodes.filter_map(|node| node.report()).collect()
    });
    if !sites.is_empty() {
        let places: Vec<_> = sites.iter().map(Site::to_string).collect();
        log::error!(
            "handlers of `cx.on_change` change what runs them again, so RXUI stopped after \
             {MOST_RUNS} runs in one frame: {}",
            places.join(", ")
        );
    }
}
