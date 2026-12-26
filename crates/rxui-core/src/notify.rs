//! What `cx.notify()` runs again: everything in a window that can read a plain field of an entity.
//!
//! Nothing notes this in advance. Each function knows its entity, and an entity only knows the
//! queues of the windows and movables where it was shown. So all costs are in the frame after a call.
use crate::{
    follow::{CONDITION, Follower, NOTIFIED},
    trace,
    tree::{Kind, NONE, What},
    window::Window,
};

impl Window {
    /// Replaces the notes of `cx.notify()` in a sorted queue with the followers that have to run.
    #[inline]
    pub(crate) fn find_notified(&mut self, home: u16, queue: &mut Vec<Follower>) {
        if queue.last().is_some_and(|f| f.element == NOTIFIED) {
            self.queue_places(home, queue);
        }
    }
    #[cold]
    #[inline(never)]
    fn queue_places(&mut self, home: u16, queue: &mut Vec<Follower>) {
        let start = queue.partition_point(|f| f.element != NOTIFIED);
        // They are sorted, because everything else in them is equal.
        let owners: Vec<u32> = queue.drain(start..).map(|f| f.birth).collect();
        let tree = &self.tree;
        let root = match tree.homes.list.get(&home) {
            Some(home) => home.root,
            None => tree.root,
        };
        let popups = tree
            .popups
            .iter()
            .filter(|p| (home != self.id || tree.has_popup(p)) && tree.queue_of(p.holder) == home);
        let mut facts = Vec::new();
        for root in std::iter::once(root).chain(popups.map(|p| p.element)) {
            let mut e = root;
            loop {
                // What is in another movable has a queue of its own.
                let is_mine = e == root || tree.heads[e as usize].kind != Kind::Movable;
                if is_mine {
                    self.queue_place(home, e, &owners, queue);
                    if tree.access.queue.is_some() && self.access_of(e).is_some() {
                        facts.push(e);
                    }
                }
                let first = tree.links[e as usize].first;
                if is_mine && first != NONE {
                    e = first;
                    continue;
                }
                while e != root && tree.links[e as usize].next == NONE {
                    e = tree.links[e as usize].parent;
                }
                if e == root {
                    break;
                }
                e = tree.links[e as usize].next;
            }
        }
        for e in facts {
            self.tree.note(e);
        }
        // A value can have queued some of them too.
        queue.sort_unstable();
        queue.dedup();
    }
    fn queue_place(&self, window: u16, e: u32, owners: &[u32], queue: &mut Vec<Follower>) {
        let is_notified = |owner: u32| owners.binary_search(&owner).is_ok();
        let mut add = |owner, element, binding, birth| {
            let follower = Follower {
                element,
                binding,
                window,
                birth,
            };
            trace::notified(owner, &follower);
            queue.push(follower);
        };
        let Some(extra) = self.tree.extra(e) else {
            return;
        };
        for (n, bind) in extra.binds.iter().enumerate() {
            if is_notified(bind.run.owner()) {
                add(bind.run.owner(), e, n as u16, bind.birth);
            }
        }
        let Some(scope) = &extra.scope else {
            return;
        };
        if let Some(condition) = &scope.condition
            && is_notified(condition.owner)
        {
            add(condition.owner, e, CONDITION, condition.birth);
        }
        if let What::Each(each) = &scope.what
            && is_notified(each.rows.owner())
        {
            for &record in &each.order {
                let base = each.records[record as usize].base;
                let birth = self.tree.heads[base as usize].birth;
                let template = each.template_of(record);
                for n in 0..template.binds.len() as u16 {
                    if each.rows.reads_view(template.first_bind + n) {
                        let own = each.rebound.get(&(record, n));
                        add(each.rows.owner(), base, n, *own.unwrap_or(&birth));
                    }
                }
            }
        }
    }
}
