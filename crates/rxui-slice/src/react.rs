//! Code of an entity that runs after a value changed, before the bindings of the frame.
use crate::{
    entity::{Attached, Cx, WeakEntity},
    follow::{self, Follower, REACTIONS, Track, new_birth, run_derives, take_queue},
    record::Site,
    value::Source,
};
use rustc_hash::FxHashMap;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::Rc,
};

/// How often a handler can run in one frame.
pub(crate) const MOST_RUNS: u32 = 100;

trait React {
    fn run(&self);
    /// Its place, if nobody has reported it yet.
    fn report(&self) -> Option<Site>;
}
struct Reaction<V, S, F> {
    entity: WeakEntity<V>,
    source: S,
    f: F,
    site: Site,
    is_reported: Cell<bool>,
}
impl<V: 'static, S: Source, F> React for Reaction<V, S, F>
where
    S::Item: ToOwned,
    F: Fn(&mut V, <S::Item as ToOwned>::Owned, &mut Cx<'_, V>),
{
    fn run(&self) {
        if let Some(entity) = self.entity.upgrade() {
            // A copy, so that the function can set the same value.
            let new = self.source.read(ToOwned::to_owned);
            entity.update(|view, cx| (self.f)(view, new, cx));
        }
    }
    fn report(&self) -> Option<Site> {
        (!self.is_reported.replace(true)).then_some(self.site)
    }
}
thread_local! {
    /// By the birth number of their follower, which also gives their order.
    static HANDLERS: RefCell<FxHashMap<u32, Rc<dyn React>>> = RefCell::default();
}
/// Belongs to the entity, and ends the handler with it.
pub(crate) struct Handler(u32);
impl Attached for Handler {
    fn is_live(&self) -> bool {
        true
    }
}
impl Drop for Handler {
    fn drop(&mut self) {
        // The map is gone while the thread ends.
        let node = HANDLERS.try_with(|h| h.borrow_mut().remove(&self.0));
        // This may run code of the application.
        drop(node);
    }
}

pub(crate) fn is_live(birth: u32) -> bool {
    HANDLERS.with_borrow(|h| h.contains_key(&birth))
}
#[track_caller]
pub(crate) fn on_change<V: 'static, S: Source>(
    entity: WeakEntity<V>,
    source: &S,
    f: impl Fn(&mut V, <S::Item as ToOwned>::Owned, &mut Cx<'_, V>) + 'static,
) -> Handler
where
    S::Item: ToOwned,
{
    follow::prepare_queues();
    let birth = new_birth();
    let me = Follower {
        element: 0,
        binding: 0,
        window: REACTIONS,
        birth,
    };
    let node = Rc::new(Reaction {
        entity,
        source: source.clone(),
        f,
        site: Site::here(),
        is_reported: Cell::new(false),
    });
    HANDLERS.with_borrow_mut(|h| h.insert(birth, node));
    follow::run(me, Follower::NOBODY, Track::Fresh, || source.read(|_| ()));
    Handler(birth)
}

/// Brings derived values up to date and runs handlers, until nothing changes any more.
pub(crate) fn settle() {
    if !follow::has_values_to_settle() {
        return;
    }
    run_derives();
    let mut queue = Vec::new();
    let mut waiting = BTreeSet::new();
    let mut runs = FxHashMap::<u32, u32>::default();
    let mut is_loop = false;
    loop {
        take_queue(REACTIONS, &mut queue);
        waiting.extend(queue.iter().map(|f| f.birth));
        let Some(birth) = waiting.pop_first() else {
            break;
        };
        let Some(node) = HANDLERS.with_borrow(|h| h.get(&birth).cloned()) else {
            continue;
        };
        let count = runs.entry(birth).or_default();
        if *count == MOST_RUNS {
            is_loop = true;
            continue;
        }
        *count += 1;
        if let Err(error) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            node.run();
            run_derives();
        })) {
            for birth in waiting {
                follow::queue_again(Follower {
                    window: REACTIONS,
                    birth,
                    ..Follower::NOBODY
                });
            }
            std::panic::resume_unwind(error);
        }
    }
    if is_loop {
        report(runs);
    }
}
#[cold]
fn report(runs: FxHashMap<u32, u32>) {
    // Those that take part ran about equally often.
    let mut all: Vec<_> = runs.into_iter().filter(|r| r.1 > MOST_RUNS / 2).collect();
    all.sort_unstable();
    let sites: Vec<_> = HANDLERS.with_borrow(|h| {
        let nodes = all.iter().filter_map(|(birth, _)| h.get(birth));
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
