//! The tooltip of a window: which element it belongs to, and when it opens.
//!
//! There is one for each window. It is an element above everything else, whose content is a part, so
//! it follows what its text reads.
use crate::{
    access::Access,
    input::Named,
    popup::{Place, Side},
    record::Fill,
    scene::Paint,
    style::Look,
    tree::{Kind, NONE, Scope, Tree, What},
    window::Window,
    words::Words,
};
use std::{rc::Rc, time::Duration};

/// How long the pointer or the focus has to stay.
pub(crate) const OPEN_DELAY: Duration = Duration::from_millis(600);
/// After a tooltip closed, the next one opens at once for this long.
const AGAIN: Duration = Duration::from_millis(300);
/// Where a tooltip is.
pub(crate) const PLACE: Place = Place {
    side: Side::Below,
    align: crate::Align::Center,
    gap: 6.,
    match_width: false,
};
const MAX_WIDTH: f32 = 320.;

/// Which tooltip a window shows, or will show.
#[derive(Default)]
pub(crate) struct Tooltip {
    /// It stays after a press closed the tooltip, so that only another visit opens it again.
    pub target: Option<Named>,
    /// The focus chose the target, and not the pointer.
    by_key: bool,
    opens_at: Option<Duration>,
    /// When one closed because the pointer or the focus went on.
    closed_at: Option<Duration>,
    /// What the open one shows, to notice another function.
    shown: Option<Rc<Access>>,
}
impl Tooltip {
    pub fn is_due(&self, now: Duration) -> bool {
        self.opens_at.is_some_and(|at| at <= now)
    }
    /// When it opens, if nothing happens before.
    pub fn opens_at(&self) -> Option<Duration> {
        self.opens_at
    }
}

impl Tree {
    pub(crate) fn has_tooltip(&self, e: u32) -> bool {
        if let Some(access) = self.access.written.get(&e) {
            return access.has_tooltip;
        }
        self.row_of(e).is_some_and(|(list, record, part)| {
            let each = self.each(list);
            let node = each.and_then(|each| each.nodes[each.kind_of(record)].get(part as usize));
            (node.and_then(|n| n.access.as_ref())).is_some_and(|a| a.has_tooltip)
        })
    }
}
impl Window {
    fn tooltip_in(&self, path: &[Named]) -> Option<Named> {
        let live = |&&(e, birth): &&Named| self.tree.is_live(e, birth) && self.tree.has_tooltip(e);
        let found = path.iter().find(live).copied()?;
        (!self.tree.is_inert(found.0)).then_some(found)
    }
    /// The elements under the pointer changed.
    pub(crate) fn hover_tooltip(&mut self) {
        let is_busy = self.pointer.captured.is_some() || !self.pointer.pressed.is_empty();
        let new = match is_busy {
            true => None,
            false => self.tooltip_in(&self.pointer.hovered),
        };
        // An element that the focus chose keeps its tooltip while the pointer finds none.
        if new.is_some() || !self.tooltip.by_key {
            self.set_tooltip(new, false);
        }
    }
    /// The focus went to the first element of a path.
    pub(crate) fn focus_tooltip(&mut self, path: &[Named], by_key: bool) {
        let new = if by_key { self.tooltip_in(path) } else { None };
        if new.is_some() || self.tooltip.by_key {
            self.set_tooltip(new, true);
        }
    }
    fn set_tooltip(&mut self, new: Option<Named>, by_key: bool) {
        self.tooltip.by_key = by_key && new.is_some();
        if new == self.tooltip.target {
            return;
        }
        if self.tree.tooltip.is_some() {
            self.close_tooltip();
            self.tooltip.closed_at = Some(self.time);
        }
        self.tooltip.target = new;
        let is_next =
            (self.tooltip.closed_at).is_some_and(|at| self.time.saturating_sub(at) < AGAIN);
        self.tooltip.opens_at = new.map(|_| match is_next {
            true => self.time,
            false => self.time + OPEN_DELAY,
        });
    }
    /// Closes the tooltip until the pointer or the focus comes to its element again.
    pub(crate) fn dismiss_tooltip(&mut self) {
        self.close_tooltip();
        (self.tooltip.opens_at, self.tooltip.closed_at) = (None, None);
    }
    fn close_tooltip(&mut self) {
        self.tooltip.shown = None;
        if let Some((e, _)) = self.tree.tooltip.take() {
            self.tree.remove(e);
        }
    }
    /// Opens the tooltip if it is time, and closes one whose element is gone.
    pub(crate) fn update_tooltip(&mut self) {
        let Some((target, birth)) = self.tooltip.target else {
            return;
        };
        let tree = &self.tree;
        let is_usable = tree.is_live(target, birth)
            && tree.is_here(target)
            && tree.has_tooltip(target)
            && !tree.is_inert(target);
        if !is_usable {
            self.dismiss_tooltip();
            self.tooltip.target = None;
            return;
        }
        let is_due = self.tooltip.is_due(self.time);
        if !is_due && self.tree.tooltip.is_none() {
            return;
        }
        self.tooltip.opens_at = None;
        let access = self.access_of(target).cloned();
        let is_same = match (&self.tooltip.shown, &access) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            _ => false,
        };
        if is_same {
            return;
        }
        self.close_tooltip();
        let Some(asker) = self.asker(target) else {
            return;
        };
        self.tooltip.shown = access;
        let fill: Fill = Rc::new(move |rec| {
            let Some(text) = asker.ask().tooltip else {
                return;
            };
            let style = &mut rec.add(Kind::Label, Words::new(&text)).style;
            style.layout.padding = [8., 4., 8., 5.];
            style.layout.max[0] = MAX_WIDTH;
            style.layout.wrap = 1;
            style.layout.font_size = 13.;
            style.look.background = Paint::rgba(58, 58, 64, 255);
            style.look.border_color = Paint::rgba(84, 84, 92, 255);
            style.look.border = 1.;
            style.look.radius = 5.;
            style.look.shadow = 6.;
            style.look.shadow_color = Paint::rgba(0, 0, 0, 90);
        });
        let mut style = Kind::Popup.style();
        style.look.focusable = Look::NO_POINTER;
        let style = self.tree.styles.add(&style);
        let e = self.tree.create(Kind::Popup, style, Words::EMPTY);
        let site = crate::record::Site::here();
        self.tree.need_extra(e).scope = Some(Box::new(Scope::new(What::Part(fill), site)));
        self.tree.enter(e, self.tree.layer, NONE);
        self.tree.tooltip = Some((e, target));
        self.home = self.tree.queue_of(target);
        self.run_scope(e);
        self.home = self.id;
    }
}
