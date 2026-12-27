//! A bounded revision log with shared snapshots, compiled by Rust and Flux.
use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    rc::Rc,
    sync::Arc,
};

pub struct Log {
    revisions: BTreeMap<u32, Arc<Vec<u32>>>,
    active: Arc<Vec<u32>>,
    order: VecDeque<u32>,
    visits: HashMap<u32, Rc<Cell<u32>>>,
    seen: HashSet<u32>,
}

pub fn create() -> Log {
    Log {
        revisions: BTreeMap::new(),
        active: Arc::new(Vec::new()),
        order: VecDeque::new(),
        visits: HashMap::new(),
        seen: HashSet::new(),
    }
}

pub fn push(log: &mut Log, id: u32) -> u32 {
    if log.seen.insert(id) {
        log.order.push_back(id);
        log.visits.insert(id, Rc::new(Cell::new(0)));
        if log.order.len() > 32 {
            let first = log.order.pop_front().unwrap();
            log.seen.remove(&first);
            log.visits.remove(&first);
            log.revisions.remove(&first);
        }
    }
    let visits = log.visits.get(&id).cloned().unwrap();
    visits.set(visits.get() + 1);
    let active = Arc::make_mut(&mut log.active);
    if active.len() >= 16 {
        active.remove(0);
    }
    active.push(id);
    log.revisions.insert(id, log.active.clone());
    log.visits[&id].get()
}

pub fn restore(log: &mut Log, id: u32) -> bool {
    if let Some(revision) = log.revisions.get(&id) {
        log.active = revision.clone();
        return Arc::ptr_eq(&log.active, revision);
    }
    false
}

pub fn checksum(log: &Log) -> u32 {
    let mut sum = 0u32;
    for (key, version) in &log.revisions {
        sum = sum.wrapping_mul(31).wrapping_add(*key);
        sum = sum.wrapping_add(version.len() as u32);
        if Arc::ptr_eq(&log.active, version) {
            sum ^= 0xffff;
        }
    }
    sum
}

pub fn snapshot(log: &Log) -> Vec<u32> {
    log.active.as_ref().clone()
}
