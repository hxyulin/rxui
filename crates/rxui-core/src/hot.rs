//! What hot reload needs from the rest of the crate. The connection to `rxui dev` is in
//! `host/hot_reload.rs`, and docs/hot-reload.md explains the whole.
//!
//! Without the feature `hot-reload`, [`call`] is a plain call, and nothing else here exists.
#[cfg(feature = "hot-reload")]
use crate::{
    each::Each,
    key::KeyId,
    list::RowId,
    tree::{Kind, NONE, Scope, Tree, flag},
    window::Window,
};
#[cfg(feature = "hot-reload")]
use rustc_hash::FxHashMap;
#[cfg(feature = "hot-reload")]
use std::{cell::Cell, rc::Rc};

/// Calls a function of the application that RXUI got before an edit, or could have got before one.
/// Hot reload then finds the new code.
///
/// Functions that `build` gives to elements do not need this, because `build` gives new ones.
#[inline(always)]
pub(crate) fn call<R>(f: impl FnOnce() -> R) -> R {
    #[cfg(all(feature = "hot-reload", unix))]
    {
        let mut once = Once(Some(f), [0; 2]);
        // `move` puts all of `Once` into this function.
        subsecond::call(move || once.run())
    }
    #[cfg(not(all(feature = "hot-reload", unix)))]
    f()
}
/// A function that is never as large as a pointer. `subsecond` takes any closure of that size for
/// the address of a function.
#[cfg(all(feature = "hot-reload", unix))]
struct Once<F>(
    Option<F>,
    #[allow(dead_code, reason = "only its size matters")] [usize; 2],
);
#[cfg(all(feature = "hot-reload", unix))]
impl<R, F: FnOnce() -> R> Once<F> {
    fn run(&mut self) -> R {
        let f = self.0.take();
        f.expect("`subsecond` calls a function once")()
    }
}

#[cfg(feature = "hot-reload")]
thread_local! {
    static EPOCH: Cell<u32> = const { Cell::new(0) };
    static KEPT: Cell<u32> = const { Cell::new(0) };
}
/// How often the code was replaced.
#[cfg(feature = "hot-reload")]
pub(crate) fn epoch() -> u32 {
    EPOCH.get()
}
/// Notes that something panicked, so that its old elements stay.
#[cfg(feature = "hot-reload")]
pub(crate) fn note_panic() {
    KEPT.set(KEPT.get() + 1);
}
/// Builds the views of all windows again, after new code was loaded. Returns how many views, parts
/// and canvases panicked and keep their old elements.
#[cfg(all(feature = "hot-reload", any(unix, test)))]
pub(crate) fn reload(windows: &mut crate::windows::Windows) -> u32 {
    EPOCH.set(EPOCH.get() + 1);
    KEPT.set(0);
    // They run when something reads them, or before the next frame.
    crate::follow::queue_all_derives();
    let ids: Vec<_> = windows.ids().collect();
    for id in ids {
        if let Some(window) = windows.get(id) {
            window.rebuild();
        }
    }
    KEPT.take()
}

/// Which line of the code wrote each control of a part. An edit moves lines. A control then goes on
/// as the one that had its place among those with the same type.
#[cfg(feature = "hot-reload")]
#[derive(Default)]
pub(crate) struct Lines {
    /// Those of the last run.
    old: Rc<Ids>,
    new: Ids,
    /// How many lines each group has so far.
    counts: FxHashMap<KeyId, usize>,
}
/// The ID that each control had when its line was new.
#[cfg(feature = "hot-reload")]
#[derive(Default)]
pub(crate) struct Ids {
    /// When the lines were these.
    epoch: u32,
    by_line: FxHashMap<KeyId, KeyId>,
    /// By the group, and the place in it. What is around a control, and its type, are its group.
    by_order: FxHashMap<(KeyId, usize), KeyId>,
}
#[cfg(feature = "hot-reload")]
impl Lines {
    /// Goes on after the run that gave these.
    pub fn after(old: Rc<Ids>) -> Self {
        Self {
            old,
            ..Self::default()
        }
    }
    /// The ID of a control, which stays the same when its line moves.
    pub fn id(&mut self, group: KeyId, line: KeyId) -> KeyId {
        // A new line can have the number of an old one that moved.
        let line = match epoch() {
            0 => line,
            epoch => KeyId::join((line, epoch)),
        };
        if let Some(&known) = self.new.by_line.get(&line) {
            return known;
        }
        let count = self.counts.entry(group).or_default();
        let known = match self.old.epoch == epoch() {
            true => self.old.by_line.get(&line),
            false => self.old.by_order.get(&(group, *count)),
        };
        let id = known.copied().unwrap_or(line);
        self.new.by_line.insert(line, id);
        self.new.by_order.insert((group, *count), id);
        *count += 1;
        id
    }
    /// The variant of the content is another one, so nothing of the last run goes on.
    pub fn forget(&mut self) {
        self.old = Rc::default();
    }
    /// What the next run needs, if this one had any controls.
    pub fn take(&mut self) -> Option<Rc<Ids>> {
        let mut ids = std::mem::take(&mut self.new);
        ids.epoch = epoch();
        (!ids.by_line.is_empty()).then(|| Rc::new(ids))
    }
}

/// What the rows of a list take along when their template gets other elements.
#[cfg(feature = "hot-reload")]
#[derive(Default)]
pub(crate) struct Carried {
    /// The parts of each row that `row.view` or `row.when` fills, by their order in the row.
    contents: FxHashMap<(RowId, usize), Content>,
    /// The focus, if an element of the template has it, by the order among those of its kind.
    focus: Option<(RowId, Kind, usize)>,
}
#[cfg(feature = "hot-reload")]
struct Content {
    scope: Box<Scope>,
    elements: Vec<u32>,
}
#[cfg(feature = "hot-reload")]
impl Window {
    /// Takes from a list what its rows keep, before its elements go.
    pub(crate) fn carry_rows(&mut self, e: u32, old: &mut Each, new: &mut Each) {
        if old.range.is_some() && new.range.is_some() {
            new.range = old.range.take();
            new.heights = old.heights.take();
            new.has_old_sizes = old.has_old_sizes;
        }
        let carried = &mut new.carried;
        if let Some(focused) = self.focused()
            && let Some(row) = self.tree.row_around(focused, e)
            && let Some(record) = self.tree.record(row)
        {
            let base = old.records[record as usize].base;
            let parts = &old.template_of(record).parts;
            let at = focused.wrapping_sub(base) as usize;
            if let Some(part) = parts.get(at) {
                let before = parts[..at].iter().filter(|p| p.kind == part.kind);
                let id = old.records[record as usize].id;
                carried.focus = Some((id, part.kind, before.count()));
            }
        }
        for &record in &old.order {
            let at = old.records[record as usize];
            let parts = (at.base..).zip(&old.template_of(record).parts);
            let with_content = parts.filter(|(_, p)| p.content.is_some());
            for (n, (part, _)) in with_content.enumerate() {
                let Some(scope) = self.tree.extra_mut(part).and_then(|x| x.scope.take()) else {
                    continue;
                };
                let elements = self.tree.take_children(part);
                (carried.contents).insert((at.id, n), Content { scope, elements });
            }
        }
    }
    /// Gives a new row what it had.
    pub(crate) fn return_content(&mut self, each: &mut Each, record: u32) {
        let at = each.records[record as usize];
        let kind = each.kind_of(record);
        let parts = (at.base..).zip(&each.templates[kind].parts);
        let with_content = parts.filter(|(_, p)| p.content.is_some());
        for (n, (part, _)) in with_content.enumerate() {
            if let Some(content) = each.carried.contents.remove(&(at.id, n)) {
                self.tree.need_extra(part).scope = Some(content.scope);
                self.tree.put_children(part, &content.elements);
            }
        }
    }
    /// Ends the contents whose row or place in it is gone, and gives the focus back.
    pub(crate) fn end_carried(&mut self, e: u32) {
        let Some((carried, focus)) = self.with_each(e, |_, each| {
            let carried = std::mem::take(&mut each.carried);
            let focus = carried.focus.and_then(|(id, kind, n)| {
                let record = each.record_of(id)?;
                let base = each.records[record as usize].base;
                let mut same = (base..).zip(&each.template_of(record).parts);
                same.by_ref()
                    .filter(|(_, p)| p.kind == kind)
                    .nth(n)
                    .map(|(part, _)| part)
            });
            (carried, focus)
        }) else {
            return;
        };
        for content in carried.contents.into_values() {
            for element in content.elements {
                self.tree.free_tree(element);
            }
            let hooks = &content.scope.hooks;
            self.tree.queue_hooks(self.home, hooks, &[], true);
        }
        match (focus, self.focused()) {
            (Some(new), None) if self.tree.focus_back.is_none() => {
                self.tree.focus_back = Some(self.tree.path(new));
            }
            // What is around it can be new.
            (_, Some(focused)) => self.focus = self.tree.path(focused),
            _ => {}
        }
    }
}
#[cfg(feature = "hot-reload")]
impl Tree {
    /// Takes the children from an element without ending them.
    fn take_children(&mut self, parent: u32) -> Vec<u32> {
        let mut children = Vec::new();
        while self.links[parent as usize].first != NONE {
            let child = self.links[parent as usize].first;
            self.unlink(child);
            self.leave_scene(child);
            let link = &mut self.links[child as usize];
            (link.parent, link.previous, link.next) = (NONE, NONE, NONE);
            self.heads[child as usize].flags |= flag::FRESH;
            children.push(child);
        }
        children
    }
    /// Puts elements without a parent into one.
    fn put_children(&mut self, parent: u32, children: &[u32]) {
        for &child in children {
            self.enter(child, parent, NONE);
            self.enter_parts(child);
            self.mark_layout(child);
        }
    }
}
