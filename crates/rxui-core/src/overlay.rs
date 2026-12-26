//! Content that is always above everything else, in a place of the window.
//!
//! It is a popup without an anchor that nothing closes. Dialogs and the popups of other content stay
//! below it, so it does not take part in their order.
use crate::{
    input::Named,
    popup::{Popup, PopupSpec},
    record::NodeContent,
    scene::Color,
    source::Openness,
    style::Align,
    text::TextEngine,
    tree::Tree,
    view::{Element, Ui, kinds},
    window::Window,
};
use std::rc::Rc;

impl<V: 'static> Ui<'_, V> {
    /// Shows content above everything else in the window, also above dialogs, such as messages. It
    /// takes no room at the place where this is written. Events go on to the elements around that
    /// place, and if one of them is disabled, so is this.
    ///
    /// [`Element::align_self`] places it in the window, at the top left without it, and
    /// [`Element::margin`] is the distance to the edges. It is as large as its content, unless the
    /// properties for a size say something else. All other properties belong to an element inside.
    ///
    /// The content is a column. The window stays usable around it. Tab reaches it after the other
    /// elements. A dialog keeps the keyboard focus, so only the pointer and assistive technology use
    /// this above a dialog.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// use rxui::{Align, TestUi, Ui, View};
    ///
    /// struct Page;
    /// impl View for Page {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         ui.overlay(|_, ui| {
    ///             ui.label("Recording");
    ///         })
    ///         .align_self(Align::End, Align::Start)
    ///         .margin(10.);
    ///         ui.label("first");
    ///     }
    /// }
    /// let t = TestUi::new(Page, [400., 300.]);
    /// let [x, y, width, _] = t.find("Recording").rect;
    /// assert_eq!([x + width, y], [390., 10.]);
    /// assert_eq!(t.find("first").rect[1], 0.);
    /// ```
    #[track_caller]
    pub fn overlay(
        &mut self,
        f: impl Fn(&V, &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Overlay> {
        let (fill, of_control) = (self.fill(f), self.is_control());
        self.group(NodeContent::Popup(Rc::new(PopupSpec {
            open: Openness {
                is_open: Rc::new(|| true),
                close: None,
            },
            request: None,
            place: None,
            is_overlay: true,
            backdrop: Color::NONE,
            of_control,
            fill,
        })))
    }
}

impl Tree {
    /// The first overlay among all popups, or their number.
    pub(crate) fn first_overlay(&self) -> usize {
        let first = self.popups.iter().position(|p| p.spec.is_overlay);
        first.unwrap_or(self.popups.len())
    }
    /// The overlay of this window that has an element, by its number among all popups.
    pub(crate) fn overlay_around(&self, e: u32) -> Option<usize> {
        if self.popups.is_empty() {
            return None;
        }
        let around = self.popup_around(e)?;
        let is_it = |p: &Popup| p.element == around && p.spec.is_overlay;
        self.popups.iter().position(is_it)
    }
    /// Lays out an overlay and puts it into its place. `holder` has the properties.
    pub(crate) fn place_overlay(&mut self, text: &mut dyn TextEngine, e: u32, holder: u32) {
        let (own, mut style) = (self.named_style(holder).layout, *self.named_style(e));
        (style.layout.size, style.layout.min, style.layout.max) = (own.size, own.min, own.max);
        self.set_style(e, &style);
        let layout = &self.style(holder).layout;
        let (margin, align) = (layout.margin, layout.align_self);
        let room = [0, 1].map(|a| (self.scene.size[a] - margin[a] - margin[a + 2]).max(0.));
        let size = self.layout(text, e, room);
        let free = |a: usize| (room[a] - size[a]).max(0.);
        let place = [0, 1].map(|a| margin[a] + free(a) * Align::share(align[a]));
        self.set_place(e, place);
    }
    /// The next element for Tab from `from`, or from outside. Overlays come after the window.
    /// Without `wraps`, there is none after the end.
    pub(crate) fn next_stop(&self, from: Option<u32>, back: bool, wraps: bool) -> Option<u32> {
        let around = from.map_or(self.root, |e| self.popup_around(e).unwrap_or(self.root));
        let overlays = (self.popups.iter())
            .filter(|p| p.spec.is_overlay && self.has_popup(p))
            .map(|p| p.element);
        let roots: Vec<u32> = std::iter::once(self.root).chain(overlays).collect();
        let Some(at) = roots.iter().position(|root| *root == around) else {
            // In another popup, it stays there.
            return self.next_focus(from.unwrap_or(around), around, back, true);
        };
        if roots.len() == 1 {
            return self.next_focus(from.unwrap_or(around), around, back, wraps);
        }
        let count = roots.len();
        let (further, again) = match (from, back) {
            (Some(_), false) => (at + 1..count, 0..at + 1),
            (Some(_), true) => (0..at, at..count),
            (None, _) => (0..count, 0..0),
        };
        let mut places: Vec<usize> = match back {
            false => further.clone().chain(again).collect(),
            true => further.clone().rev().chain(again.rev()).collect(),
        };
        if !wraps {
            places.truncate(further.len());
        }
        let here = from.map(|from| (from, around));
        let others = places.into_iter().map(|at| (roots[at], roots[at]));
        let mut all = here.into_iter().chain(others);
        all.find_map(|(from, root)| self.next_focus(from, root, back, false))
    }
}
impl Window {
    /// Whether an overlay with this element cannot have the focus, because a dialog has it.
    /// Otherwise the overlay notes what had the focus before.
    pub(crate) fn enter_overlay(&mut self, e: u32) -> bool {
        let Some(at) = self.tree.overlay_around(e) else {
            return true;
        };
        if self.front_dialog().is_some() {
            return false;
        }
        let element = self.tree.popups[at].element;
        if !self.focus.iter().any(|p| p.0 == element) {
            self.tree.popups[at].before = self.focus.clone();
        }
        true
    }
    /// What had the focus before the overlay whose element with the focus is gone.
    pub(crate) fn focus_before_overlay(&self) -> Option<Vec<Named>> {
        let mut overlays = self.tree.popups.iter().filter(|p| p.spec.is_overlay);
        let left = overlays.find(|p| self.focus.iter().any(|named| named.0 == p.element));
        left.map(|p| p.before.clone())
    }
}
