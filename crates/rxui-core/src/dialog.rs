//! Dialogs: popups in the middle of the window that keep the pointer, the keys and the focus.
use crate::{
    entity::Cx,
    input::{Data, EventState, Named, On},
    popup::{Popup, PopupSpec},
    record::{NodeContent, Recorder},
    scene::Color,
    seal::CORE,
    source::DialogState,
    style::Look,
    tree::{Kind, NONE, Tree},
    view::{Element, Ui, kinds},
    window::Window,
};
use std::rc::Rc;

impl<V: 'static> Ui<'_, V> {
    /// Shows a dialog in the middle of the window while a value is `Some`.
    ///
    /// Until it closes, nothing behind it gets the pointer, keys or the focus. Its events end
    /// here, so the elements around this place do not get them. Listeners for the whole dialog
    /// belong to the element that this returns.
    /// While the dialog is open, the default close-window shortcut is consumed.
    /// An explicit close request or a quit request still reaches the application.
    ///
    /// Escape sets the value to `None`, unless [`Element::on_close_request`] refuses. Afterwards
    /// the focus returns to where it was.
    ///
    /// The first input gets the focus, unless [`Self::on_mount`] in `f` gives it to another
    /// element. Without an input, Enter presses the [`Element::default_button`] and Tab goes to
    /// the first element.
    ///
    /// The content belongs to the whole item, as in [`Self::switch`]. For one that changes
    /// while the dialog is open, use [`Self::dialog_by`].
    #[track_caller]
    pub fn dialog<T: Clone + PartialEq + 'static>(
        &mut self,
        item: &impl DialogState<T>,
        f: impl Fn(&V, &T, &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Dialog> {
        self.dialog_on(
            item,
            |rec, item| rec.start_variant(item, |last, item| last == *item, T::clone),
            f,
        )
    }
    /// Like [`Self::dialog`], with a key that names the item, as in [`Self::switch_by`].
    #[track_caller]
    pub fn dialog_by<T: 'static, K: PartialEq + 'static>(
        &mut self,
        item: &impl DialogState<T>,
        key: impl Fn(&T) -> K + 'static,
        f: impl Fn(&V, &T, &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Dialog> {
        let start = move |rec: &mut Recorder, item: &T| {
            rec.start_variant(key(item), PartialEq::eq, |key| key);
        };
        self.dialog_on(item, start, f)
    }
    #[track_caller]
    fn dialog_on<T: 'static>(
        &mut self,
        item: &impl DialogState<T>,
        start: impl Fn(&mut Recorder, &T) + 'static,
        f: impl Fn(&V, &T, &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Dialog> {
        let (entity, place) = (self.entity().clone(), self.place());
        let of_control = self.is_control();
        let (item, open) = (item.clone(), item.openness(CORE));
        self.group(NodeContent::Popup(Rc::new(PopupSpec {
            open,
            request: None,
            place: None,
            is_overlay: false,
            backdrop: crate::theme::SCRIM,
            of_control,
            fill: Rc::new(move |rec| {
                item.with(|item| {
                    let Some(item) = item else { return };
                    start(rec, item);
                    entity.read(|view| f(view, item, &mut Ui::at(rec, &entity, place)));
                });
            }),
        })))
    }
}
impl<V: 'static, K> Element<'_, Ui<'_, V>, K> {
    pub(crate) fn popup_spec(&mut self) -> &mut PopupSpec {
        let Some(NodeContent::Popup(spec)) = &mut self.node().content else {
            unreachable!("only popups and dialogs have this method");
        };
        Rc::get_mut(spec).expect("nobody has the new content yet")
    }
    fn set_close_request(mut self, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) -> Self {
        let entity = self.view().clone();
        self.popup_spec().request = Some(Rc::new(move |event| {
            entity.update_for(Some(event), |view, cx| f(view, cx));
        }));
        self
    }
}
impl<V: 'static> Element<'_, Ui<'_, V>, kinds::Popup> {
    /// Runs `f` before Escape or a press outside closes the popup. `cx.prevent_default()` keeps
    /// it open. If the popup follows something that cannot be written, `f` has to close it.
    pub fn on_close_request(self, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) -> Self {
        self.set_close_request(f)
    }
}
impl<V: 'static> Element<'_, Ui<'_, V>, kinds::Dialog> {
    /// Runs `f` before Escape closes the dialog. `cx.prevent_default()` keeps it open. If the
    /// dialog follows something that cannot be written, `f` has to close it.
    ///
    /// Code that changes the value itself does not cause this.
    pub fn on_close_request(self, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) -> Self {
        self.set_close_request(f)
    }
    /// The color between the dialog and what is behind it. Without a color, the dialog still
    /// keeps the pointer.
    pub fn backdrop(mut self, color: Color) -> Self {
        self.popup_spec().backdrop = color;
        self
    }
}

impl Tree {
    /// The first popup of this window from a number among all on.
    pub(crate) fn popup_from(&self, at: usize) -> u32 {
        let next = self.popups[at..].iter().find(|p| self.has_popup(p));
        next.map_or(NONE, |p| p.element)
    }
    /// The number that a new popup gets among all, from back to front. An overlay is above
    /// everything, and a dialog is above everything else. Another popup is above what contains it,
    /// and below other dialogs.
    pub(crate) fn popup_slot(&self, holder: u32, spec: &PopupSpec) -> usize {
        if spec.is_overlay {
            return self.popups.len();
        }
        let is_in_overlay = |p: &Popup| p.spec.is_overlay && self.is_inside(holder, p.element);
        let end = match self.popups.iter().any(is_in_overlay) && !spec.is_dialog() {
            true => self.popups.len(),
            false => self.first_overlay(),
        };
        match spec.is_dialog() {
            true => end,
            false => self.dialog_above(holder).unwrap_or(end),
        }
    }
    /// The lowest dialog that covers an element.
    fn dialog_above(&self, e: u32) -> Option<usize> {
        let around = |element| self.is_inside(e, element);
        let last = self.popups.iter().rposition(|p| around(p.element));
        let from = last.map_or(0, |at| at + 1);
        let covers = |p: &Popup| p.spec.is_dialog() && self.has_popup(p);
        let above = self.popups[from..].iter().position(covers);
        above.map(|at| from + at)
    }
    /// The first element in a tree, without popups, for which something is true.
    fn find_inside(&self, root: u32, wanted: &dyn Fn(u32) -> bool) -> Option<u32> {
        let mut child = self.links[root as usize].first;
        while child != NONE {
            if wanted(child) {
                return Some(child);
            }
            if let Some(found) = self.find_inside(child, wanted) {
                return Some(found);
            }
            child = self.links[child as usize].next;
        }
        None
    }
}
impl Window {
    /// The dialog in front, if nothing has asked it to close.
    pub(crate) fn front_dialog(&self) -> Option<u32> {
        let tree = &self.tree;
        let mut here = tree.popups.iter().filter(|p| tree.has_popup(p));
        let popup = here.rfind(|p| p.spec.is_dialog())?;
        popup.spec.is_open().then_some(popup.element)
    }
    /// Notes the element that gets the focus when the open dialog above it closes. Returns false
    /// if there is none, so it can have the focus now.
    pub(crate) fn focus_later(&mut self, e: u32) -> bool {
        let above = self.tree.dialog_above(e);
        let Some(at) = above.filter(|at| self.tree.popups[*at].spec.is_open()) else {
            return false;
        };
        self.tree.popups[at].before = self.tree.path(e);
        true
    }
    /// The element of a former path that gets the focus back: the one that had it, or the closest
    /// around it that can.
    pub(crate) fn focus_target(&self, path: &[Named]) -> Option<u32> {
        // It can have moved to another window, or to none.
        let live = |&&(e, birth): &&Named| self.tree.is_live(e, birth) && self.tree.is_here(e);
        if let Some(&(e, _)) = path.first().filter(live) {
            return Some(e);
        }
        let mut around = path.iter().filter(live).map(|p| p.0);
        around.find(|e| self.tree.is_focusable(*e))
    }
    /// Gives the focus to the dialog in front, if it is somewhere else.
    pub(crate) fn keep_focus_in_dialog(&mut self) {
        let Some(dialog) = self.front_dialog() else {
            return;
        };
        let focused = self.focused();
        if focused.is_some_and(|e| self.tree.is_inside(e, dialog)) {
            return;
        }
        let tree = &self.tree;
        let input = tree.find_inside(dialog, &|e| {
            tree.heads[e as usize].kind == Kind::Input && tree.is_focusable(e)
        });
        self.set_focus(Some(input.unwrap_or(dialog)), false);
    }
    /// Presses the default button of the dialog that contains the focus. Returns whether there is
    /// one that can be pressed.
    pub(crate) fn press_default_button(&mut self, is_repeated: bool) -> bool {
        let Some(button) = self.default_button() else {
            return false;
        };
        if !is_repeated {
            let path = self.tree.path(button);
            self.dispatch(&path, On::Click, &EventState::new(Data::None));
        }
        true
    }
    /// The button that Enter presses now, unless something with the focus uses the key.
    pub(crate) fn default_button(&self) -> Option<u32> {
        let dialog = self.front_dialog()?;
        let around = self.focused().and_then(|e| self.tree.popup_around(e));
        // Enter in a menu does not mean the dialog around it.
        if around != Some(dialog) {
            return None;
        }
        let tree = &self.tree;
        let is_default = |e| tree.style(e).look.focusable & Look::DEFAULT_BUTTON != 0;
        let button = tree.find_inside(dialog, &is_default);
        button.filter(|e| !tree.is_disabled(*e))
    }
}
