//! Content that is placed next to an element, above everything else.
//!
//! The content is not below its anchor in the tree. It is in a second tree, whose root covers the
//! window, so no parent cuts it and it is drawn last. At the place where the view wrote it, a
//! group without elements holds it: that group owns it, and events go on from it.
use crate::{
    follow::{self, Follower, Track, new_birth},
    input::Named,
    record::Fill,
    style::Align,
    text::TextEngine,
    tree::{Kind, NONE, Scope, Tree, What, flag, scope_follower},
    value::Value,
    window::Window,
    words::Words,
};
use std::rc::Rc;

/// The side of the anchor where a popup is, if there is room.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(missing_docs, reason = "the names say it")]
pub enum Side {
    #[default]
    Below,
    Above,
    Right,
    Left,
}
/// Where a popup is. Its anchor is the element before it, or the one around it if it is the first.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    /// The preferred side. The opposite one is used if there is more room.
    pub side: Side,
    /// Where the popup is along that side.
    pub align: Align,
    /// Distance to the anchor.
    pub gap: f32,
    /// The popup is at least as wide as its anchor.
    pub match_width: bool,
}
pub(crate) struct PopupSpec {
    pub open: Value<bool>,
    pub place: Place,
    pub fill: Fill,
}
/// A popup that is open.
pub(crate) struct Popup {
    pub element: u32,
    pub holder: u32,
    spec: Rc<PopupSpec>,
    /// What had the focus when it opened.
    before: Option<Named>,
}
/// Distance to the edge of the window.
const EDGE: f32 = 4.;

impl Tree {
    /// Whether a popup is in this window.
    fn has_popup(&self, popup: &Popup) -> bool {
        self.links[popup.element as usize].parent == self.layer
    }
    /// The parent for events. The content of a popup is inside of what holds the popup.
    pub(crate) fn event_parent(&self, e: u32) -> u32 {
        match self.links[e as usize].parent {
            parent if parent == self.layer => {
                let popup = self.popups.iter().find(|p| p.element == e);
                popup.map_or(NONE, |p| p.holder)
            }
            parent => parent,
        }
    }
    /// The element that a popup is next to: the last one before its holder.
    fn anchor(&self, holder: u32) -> u32 {
        let mut e = holder;
        loop {
            let mut before = self.links[e as usize].previous;
            while before != NONE {
                if let Some(last) = self.last_element(before) {
                    return last;
                }
                before = self.links[before as usize].previous;
            }
            e = self.links[e as usize].parent;
            if e == NONE || self.heads[e as usize].kind != Kind::Group {
                return e;
            }
        }
    }
    /// The element itself, or the last one in a group.
    fn last_element(&self, e: u32) -> Option<u32> {
        if self.heads[e as usize].kind != Kind::Group {
            return Some(e);
        }
        let mut child = self.links[e as usize].last;
        while child != NONE {
            if let Some(last) = self.last_element(child) {
                return Some(last);
            }
            child = self.links[child as usize].previous;
        }
        None
    }
    /// The popup that contains an element.
    pub(crate) fn popup_around(&self, mut e: u32) -> Option<u32> {
        while e != NONE {
            let parent = self.links[e as usize].parent;
            if parent == self.layer {
                return Some(e);
            }
            e = parent;
        }
        None
    }
    /// Removes the popup of a group that goes, or whose popup closes.
    pub(crate) fn remove_popup(&mut self, holder: u32) {
        if let Some(at) = self.popups.iter().position(|p| p.holder == holder) {
            let popup = self.popups.remove(at);
            self.focus_back = popup.before;
            self.remove(popup.element);
        }
    }
    /// Left, top, width and height in the window, from the last layout.
    pub(crate) fn window_rect(&self, e: u32) -> [f32; 4] {
        let size = self.geometry[e as usize].size;
        let (at, scale) = self.window_place(e);
        [at[0], at[1], size[0] * scale, size[1] * scale]
    }
    /// Left and top in the window from the last layout, and the scale that applies there.
    pub(crate) fn window_place(&self, mut e: u32) -> ([f32; 2], f32) {
        let (mut at, mut scale) = ([0.; 2], 1.);
        while e != NONE {
            let place = self.geometry[e as usize].place;
            let by = self.style(e).look.translate;
            at = [0, 1].map(|a| at[a] + place[a] + by[a]);
            e = self.links[e as usize].parent;
            if e == NONE {
                break;
            }
            let g = &self.geometry[e as usize];
            match self.heads[e as usize].kind {
                kind if kind.scrolls() => {
                    let scroll = self.extra(e).map_or([0.; 2], |x| x.scroll);
                    at = [at[0] - scroll[0], at[1] - scroll[1]];
                }
                Kind::Fit => {
                    let (rest, by) = self.canvas_place(e, g.size);
                    at = [0, 1].map(|a| at[a] * by + rest[a]);
                    scale *= by;
                }
                _ => {}
            }
        }
        (at, scale)
    }
    /// Lays out the popups and puts them next to their anchors.
    pub(crate) fn place_popups(&mut self, text: &mut dyn TextEngine) {
        let window = self.scene.size;
        for i in 0..self.popups.len() {
            let Popup {
                element: e, holder, ..
            } = self.popups[i];
            if !self.has_popup(&self.popups[i]) {
                // It belongs to another window.
                continue;
            }
            let place = self.popups[i].spec.place;
            let anchor = self.window_rect(self.anchor(holder));
            let main = matches!(place.side, Side::Below | Side::Above) as usize;
            let cross = 1 - main;
            let (start, end) = (anchor[main], anchor[main] + anchor[main + 2]);
            let before = (start - place.gap - EDGE).max(0.);
            let after = (window[main] - end - place.gap - EDGE).max(0.);
            let mut limit = [0.; 2];
            limit[main] = before.max(after);
            limit[cross] = (window[cross] - EDGE * 2.).max(0.);
            if place.match_width {
                let mut style = *self.style(e);
                style.layout.min[0] = anchor[2].min(window[0] - EDGE * 2.).max(0.);
                self.set_style(e, &style);
            }
            // While the anchor moves, only a popup that needs all the room has to change.
            let g = self.geometry[e as usize];
            let is_free = !self.has(e, flag::LAYOUT)
                && g.limit[cross] == limit[cross]
                && g.size[main] < g.limit[main]
                && g.size[main] <= limit[main];
            let size = match is_free {
                true => g.size,
                false => self.layout(text, e, limit),
            };
            let wants_after = matches!(place.side, Side::Below | Side::Right);
            let (room, other) = match wants_after {
                true => (after, before),
                false => (before, after),
            };
            let is_after = wants_after == (size[main] <= room || other <= room);
            let mut at = [0.; 2];
            at[main] = match is_after {
                true => end + place.gap,
                false => start - place.gap - size[main],
            };
            let rest = anchor[cross + 2] - size[cross];
            let aligned = anchor[cross] + rest * Align::share(place.align.code());
            at[cross] = aligned.min(window[cross] - EDGE - size[cross]).max(EDGE);
            self.set_place(e, at);
        }
    }
}

impl Window {
    /// Opens, closes or updates a popup.
    pub(crate) fn run_popup(&mut self, holder: u32) {
        let birth = new_birth();
        let me = scope_follower(self.home, holder, birth);
        let Some(scope) = self.tree.need_extra(holder).scope.as_mut() else {
            return;
        };
        scope.birth = birth;
        let What::Popup(spec) = &scope.what else {
            return;
        };
        let (spec, site) = (spec.clone(), scope.site);
        let (open, _) = follow::run(me, Follower::NOBODY, Track::Fresh, || spec.open.get());
        if !open {
            return self.tree.remove_popup(holder);
        }
        let what = What::Part(spec.fill.clone());
        let popup = self.tree.popups.iter_mut().find(|p| p.holder == holder);
        let element = match popup {
            Some(popup) => {
                popup.spec = spec;
                let element = popup.element;
                if let Some(scope) = &mut self.tree.need_extra(element).scope {
                    scope.what = what;
                }
                element
            }
            None => {
                let style = self.tree.styles.add(&Kind::Popup.style());
                let element = self.tree.create(Kind::Popup, style, Words::EMPTY);
                self.tree.need_extra(element).scope = Some(Box::new(Scope::new(what, site)));
                self.tree.enter(element, self.tree.layer, NONE);
                self.tree.popups.push(Popup {
                    element,
                    holder,
                    spec,
                    before: self.focus.first().copied(),
                });
                element
            }
        };
        self.run_scope(element);
    }
    /// Closes the last popup.
    pub(crate) fn close_popup(&mut self) -> bool {
        let tree = &self.tree;
        let mut mine = tree.popups.iter().rev().filter(|p| tree.has_popup(p));
        let last = mine.find(|p| p.spec.open.get());
        last.map(|p| p.spec.open.set(false)).is_some()
    }
    /// Closes the popups that a press is outside of. The anchor decides itself what a press on
    /// it means.
    pub(crate) fn close_popups_outside(&mut self, path: &[Named]) {
        let tree = &self.tree;
        for popup in tree.popups.iter().rev().filter(|p| tree.has_popup(p)) {
            let anchor = self.tree.anchor(popup.holder);
            if path.iter().any(|p| p.0 == popup.element || p.0 == anchor) {
                return;
            }
            popup.spec.open.set(false);
        }
    }
}
