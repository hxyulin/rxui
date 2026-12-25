//! Content that is placed next to an element, above everything else.
//!
//! The content is not below its anchor in the tree. It is in a second tree, whose root covers the
//! window, so no parent cuts it and it is drawn last. At the place where the view wrote it, a
//! group without elements holds it: that group owns it, and events go on from it.
use crate::{
    entity::run_deferred,
    follow::{self, Follower, Track, new_birth},
    input::{Data, EventState, Named},
    record::{Content, Fill},
    refs::in_window,
    scene::Paint,
    source::{OpenState, Openness},
    style::Align,
    text::TextEngine,
    tree::{Kind, NONE, Scope, Tree, What, flag, scope_follower},
    view::{Element, Ui, kinds},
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
/// Runs for a popup that is asked to close.
pub(crate) type CloseRequest = Rc<dyn Fn(&EventState)>;
pub(crate) struct PopupSpec {
    pub open: Openness,
    /// Runs before it closes, and can refuse.
    pub request: Option<CloseRequest>,
    /// None for a dialog, which covers the window.
    pub place: Option<Place>,
    /// Color of a dialog behind its content.
    pub backdrop: Paint,
    pub fill: Fill,
}
impl PopupSpec {
    pub fn is_open(&self) -> bool {
        (self.open.is_open)()
    }
    pub fn is_dialog(&self) -> bool {
        self.place.is_none()
    }
}
/// A popup that is open.
pub(crate) struct Popup {
    pub element: u32,
    pub holder: u32,
    pub spec: Rc<PopupSpec>,
    /// The element that had the focus when it opened, and those around it.
    pub before: Vec<Named>,
}
/// Distance to the edge of the window.
const EDGE: f32 = 4.;

impl Tree {
    /// Whether a popup is in this window.
    pub(crate) fn has_popup(&self, popup: &Popup) -> bool {
        self.links[popup.element as usize].parent == self.layer
    }
    /// The parent for events. The content of a popup is inside of what holds the popup. Events in a
    /// dialog end at what holds it.
    pub(crate) fn event_parent(&self, e: u32) -> u32 {
        match self.links[e as usize].parent {
            // The popups of a hidden movable have no parent, but still a holder.
            parent if parent == self.layer || parent == NONE => {
                let popup = self.popups.iter().find(|p| p.element == e);
                popup.map_or(NONE, |p| p.holder)
            }
            _ if self.holds_dialog(e) => NONE,
            parent => parent,
        }
    }
    /// The open popup of a group.
    pub(crate) fn popup_of(&self, holder: u32) -> Option<u32> {
        let popup = self.popups.iter().find(|p| p.holder == holder);
        popup.map(|p| p.element)
    }
    fn holds_dialog(&self, e: u32) -> bool {
        self.heads[e as usize].kind == Kind::Group
            && self
                .extra(e)
                .and_then(|x| x.scope.as_ref())
                .is_some_and(|s| matches!(&s.what, What::Popup(spec) if spec.is_dialog()))
    }
    /// The element that a popup is next to: the last one before its holder.
    pub(crate) fn anchor(&self, holder: u32) -> u32 {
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
            self.note_anchor(holder);
            let is_here = self.has_popup(&popup);
            let named = (popup.element, self.heads[popup.element as usize].birth);
            for other in &mut self.popups {
                // A dialog that a menu opened gives the focus to what had it before the menu.
                if other.before.contains(&named) {
                    other.before.clone_from(&popup.before);
                }
            }
            // This also removes popups inside, whose focus went back into this one.
            self.remove(popup.element);
            // One in another window, or in none, says nothing about the focus of this one.
            if !popup.before.is_empty() && (is_here || self.focus_back.is_none()) {
                self.focus_back = Some(popup.before);
            }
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
            let Some(place) = self.popups[i].spec.place else {
                self.layout(text, e, window);
                self.set_place(e, [0.; 2]);
                continue;
            };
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

impl<V: 'static> Ui<'_, V> {
    /// Shows content next to the element before this, above everything else, while `open` is true.
    /// Without an element before it, the one around it counts. A press outside or Escape sets
    /// `open` to false, unless [`Element::on_close_request`] refuses.
    ///
    /// The content is a column. Keys and other events in it also reach the elements around this
    /// place.
    #[track_caller]
    pub fn popup(
        &mut self,
        open: &impl OpenState,
        place: Place,
        f: impl Fn(&V, &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Popup> {
        let entity = self.entity().clone();
        self.group(Content::Popup(Rc::new(PopupSpec {
            open: open.openness(),
            request: None,
            place: Some(place),
            backdrop: Paint::NONE,
            fill: Rc::new(move |rec| entity.read(|view| f(view, &mut Ui::new(rec, &entity)))),
        })))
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
        let (open, _) = follow::run(me, Follower::NOBODY, Track::Fresh, || spec.is_open());
        if !open {
            return self.tree.remove_popup(holder);
        }
        let what = What::Part(spec.fill.clone());
        let popup = self.tree.popups.iter().position(|p| p.holder == holder);
        let element = match popup {
            Some(at) => {
                self.tree.popups[at].spec = spec.clone();
                let popup = &self.tree.popups[at];
                let element = popup.element;
                if spec.is_dialog() {
                    let mut style = *self.tree.style(element);
                    style.look.background = spec.backdrop;
                    self.tree.set_style(element, &style);
                }
                if let Some(scope) = &mut self.tree.need_extra(element).scope {
                    scope.what = what;
                }
                element
            }
            None => {
                let kind = match spec.is_dialog() {
                    true => Kind::Dialog,
                    false => Kind::Popup,
                };
                let mut style = kind.style();
                style.look.background = spec.backdrop;
                let style = self.tree.styles.add(&style);
                let element = self.tree.create(kind, style, Words::EMPTY);
                self.tree.need_extra(element).scope = Some(Box::new(Scope::new(what, site)));
                let at = self.tree.popup_slot(holder, &spec);
                let next = self.tree.popup_from(at);
                self.tree.enter(element, self.tree.layer, next);
                // The popup with the focus can have closed a moment ago.
                let before = match &self.tree.focus_back {
                    Some(back) if self.focused().is_none() => back.clone(),
                    _ => self.focus.clone(),
                };
                self.tree.note_anchor(holder);
                let popup = Popup {
                    element,
                    holder,
                    spec,
                    before,
                };
                self.tree.popups.insert(at, popup);
                element
            }
        };
        self.run_scope(element);
    }
    /// Asks a popup to close. Returns whether it can be closed from outside.
    fn ask_to_close(&self, spec: &PopupSpec) -> bool {
        if spec.request.is_none() && spec.open.close.is_none() {
            return false;
        }
        let event = EventState::new(Data::None);
        in_window(self.id, || {
            if let Some(request) = &spec.request {
                request(&event);
                run_deferred();
            }
            if let (Some(close), false) = (&spec.open.close, event.prevented.get()) {
                close();
            }
        });
        true
    }
    /// Asks the popup in front to close, but none behind a dialog. Returns whether one was asked.
    pub(crate) fn close_popup(&mut self) -> bool {
        let tree = &self.tree;
        let popups = tree.popups.iter().rev();
        let open: Vec<_> = popups
            .filter(|p| tree.has_popup(p))
            .map(|p| p.spec.clone())
            .filter(|s| s.is_open())
            .collect();
        for spec in open {
            let asked = self.ask_to_close(&spec);
            if asked || spec.is_dialog() {
                self.run_requests();
                return asked;
            }
        }
        false
    }
    /// Closes the popups that a press is outside of. The anchor decides itself what a press on
    /// it means.
    pub(crate) fn close_popups_outside(&mut self, path: &[Named]) {
        let mut outside = Vec::new();
        let tree = &self.tree;
        for popup in tree.popups.iter().rev().filter(|p| tree.has_popup(p)) {
            let anchor = self.tree.anchor(popup.holder);
            if path.iter().any(|p| p.0 == popup.element || p.0 == anchor) {
                break;
            }
            if popup.spec.is_open() {
                outside.push(popup.spec.clone());
            }
        }
        for spec in &outside {
            self.ask_to_close(spec);
        }
        if !outside.is_empty() {
            self.run_requests();
        }
    }
}
