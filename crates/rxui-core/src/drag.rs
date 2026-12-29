//! Dragging something with data inside of a window, to another window of the application, or from
//! another application.
//!
//! There is one drag for the thread. A window only knows whether the drag is above it, and which of
//! its elements is the target.
use crate::{
    entity::{Cx, defer},
    focus::{Modifiers, held_modifiers},
    input::{Data, EventState, Named, On, PointerEvent},
    list::Row,
    popup::EDGE,
    record::{Call, Fill, Site, report},
    style::Look,
    text::TextEngine,
    tree::{Kind, NONE, Scope, Tree, What},
    view::{Element, RowUi, Ui},
    window::Window,
    windows::{WindowId, Windows},
    words::Words,
};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    fmt,
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

/// The pointer has to go this far with the button down. A shorter way is a click.
const START: f32 = 6.;
/// Where the preview is, seen from the pointer.
const PREVIEW: [f32; 2] = [12., 12.];
/// How close to the edge of an area the pointer scrolls it.
const SCROLL_EDGE: f32 = 32.;
/// Logical pixels in a second at the edge itself, and further outside.
const SCROLL_SPEED: f32 = 900.;

/// What is dragged, for the element that it is above. See [`Element::on_drag_over`].
#[non_exhaustive]
pub struct DragEvent<T> {
    /// The value from [`Cx::start_drag`].
    pub payload: Rc<T>,
    /// Logical pixels from the top left of the window.
    pub position: [f32; 2],
    /// From the top left of the element, in its own units.
    pub local: [f32; 2],
    /// Keys that are held, for example to copy instead of moving.
    pub modifiers: Modifiers,
}
impl<T> fmt::Debug for DragEvent<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DragEvent")
            .field("position", &self.position)
            .field("local", &self.local)
            .field("modifiers", &self.modifiers)
            .finish_non_exhaustive()
    }
}
/// Files from the system, as the payload of a [`DragEvent`].
///
/// Wayland, X11 and macOS report local paths. If the pointer position is unknown, the last known
/// one counts, or else the outermost element that takes files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Files {
    /// Where they are. Folders are possible too.
    pub paths: Vec<PathBuf>,
}

/// The drag, seen by a listener.
pub(crate) struct Dragged {
    payload: Rc<dyn Any>,
    pub pointer: Cell<PointerEvent>,
    modifiers: Modifiers,
    /// Only asks for the type.
    asks: bool,
    /// A listener takes this type.
    is_taken: Cell<bool>,
}
impl fmt::Debug for Dragged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Dragged")
    }
}
impl Dragged {
    fn state(payload: Rc<dyn Any>, position: [f32; 2], asks: bool) -> EventState {
        EventState::new(Data::Dragged(Self {
            payload,
            pointer: Cell::new(PointerEvent::new(position, None)),
            modifiers: held_modifiers(),
            asks,
            is_taken: Cell::new(false),
        }))
    }
    fn event<T: 'static>(&self) -> Option<DragEvent<T>> {
        let payload = self.payload.clone().downcast().ok()?;
        self.is_taken.set(true);
        let PointerEvent {
            position, local, ..
        } = self.pointer.get();
        (!self.asks).then_some(DragEvent {
            payload,
            position,
            local,
            modifiers: self.modifiers,
        })
    }
}

type End = Rc<dyn Fn(&EventState)>;
struct Drag {
    id: u32,
    payload: Rc<dyn Any>,
    preview: Option<Fill>,
    /// The window with the pressed button, or the destination of an external offer.
    owner: u16,
    external: bool,
    /// The last place of the pointer in the window with the pressed button, also outside of it.
    pointer: [f32; 2],
    /// The listeners for the end. They stay if their elements go.
    ends: Vec<End>,
    /// The same for a release outside of all windows.
    outside: Vec<End>,
}
thread_local! {
    static DRAG: RefCell<Option<Drag>> = const { RefCell::new(None) };
    /// What a listener for the start of a drag wants to drag.
    static WANTED: RefCell<Option<(Rc<dyn Any>, Fill)>> = const { RefCell::new(None) };
    /// The elements ask now whether something in them is dragged.
    static ASKS: Cell<bool> = const { Cell::new(false) };
    static NEXT: Cell<u32> = const { Cell::new(1) };
}
/// The number of the current drag.
fn current() -> Option<u32> {
    DRAG.with_borrow(|drag| drag.as_ref().map(|d| d.id))
}
/// Whether something is dragged now, in any window.
pub(crate) fn is_active() -> bool {
    current().is_some()
}
/// How a drag ends.
#[derive(Clone, Copy, PartialEq)]
enum Ending {
    /// An element took it.
    Taken,
    /// The user released it where nothing takes it, or cancelled it.
    Dropped,
    /// The user released it above no window.
    Outside,
}
/// Ends the drag, and tells the elements where it began.
fn finish(ending: Ending) {
    let Some(drag) = DRAG.take() else {
        return;
    };
    let mut calls: Vec<Rc<dyn Fn()>> = Vec::new();
    if ending == Ending::Outside {
        let event = Rc::new(EventState::new(Data::Dragged(Dragged {
            payload: drag.payload,
            pointer: Cell::new(PointerEvent::new(drag.pointer, None)),
            modifiers: held_modifiers(),
            asks: false,
            is_taken: Cell::new(false),
        })));
        for call in drag.outside {
            let event = event.clone();
            calls.push(Rc::new(move || call(&event)));
        }
    }
    for end in drag.ends {
        let was_dropped = ending == Ending::Taken;
        calls.push(Rc::new(move || {
            end(&EventState::new(Data::Dropped(was_dropped)));
        }));
    }
    defer(calls);
}
/// The pointer moved in the window with the pressed button.
pub(crate) fn note_pointer(position: [f32; 2]) {
    DRAG.with_borrow_mut(|drag| {
        if let Some(drag) = drag {
            drag.pointer = position;
        }
    });
}

/// What a window knows about the drag above it.
pub(crate) struct Above {
    id: u32,
    position: Option<[f32; 2]>,
    target: Option<Named>,
    is_refused: bool,
}
/// An area that scrolls because the pointer holds something near its edge.
pub(crate) struct EdgeScroll {
    area: Named,
    speed: [f32; 2],
    since: Duration,
}

impl<V: 'static> Cx<'_, V> {
    /// Drags `payload`. This belongs into [`Element::on_drag_start`]. `preview` creates what follows
    /// the pointer. It runs again when something that it reads changes, so it can say what a drop
    /// would do.
    ///
    /// Any type works, because the payload stays in the application. Elements with
    /// [`Element::on_drop`] for this type can take it, also in other windows.
    #[track_caller]
    pub fn start_drag<T: 'static>(
        &mut self,
        payload: T,
        preview: impl Fn(&V, &mut Ui<'_, V>) + 'static,
    ) {
        if !ASKS.get() {
            return report(
                Site::here(),
                "`cx.start_drag` only works in a listener of `on_drag_start`",
            );
        }
        let entity = self.entity().clone();
        let fill: Fill =
            Rc::new(move |rec| entity.read(|view| preview(view, &mut Ui::new(rec, &entity))));
        WANTED.set(Some((Rc::new(payload), fill)));
    }
}

/// Dragging something out of an element, and taking it.
impl<V: 'static, K> Element<'_, Ui<'_, V>, K> {
    /// The user drags this element: the primary button is down, and the pointer went more than 6
    /// pixels. `f` calls [`Cx::start_drag`], or nothing is dragged. The event has the place of the
    /// press.
    ///
    /// The innermost element that starts a drag counts. No click follows. A drag does not start if
    /// something captured the pointer, or if the press selects text.
    #[track_caller]
    pub fn on_drag_start(
        self,
        f: impl Fn(&mut V, &PointerEvent, &mut Cx<'_, V>) + 'static,
    ) -> Self {
        let entity = self.view().clone();
        let call = move |event: &EventState| {
            entity.update_for(Some(event), |view, cx| f(view, &event.pointer(), cx));
        };
        self.listen(On::DragStart, false, Rc::new(call))
    }
    /// A drag from this element, or from one inside of it, ended. `was_dropped` says whether an element
    /// took the payload.
    ///
    /// This always runs once for each drag, also after Escape, and if the element is gone by then.
    #[track_caller]
    pub fn on_drag_end(self, f: impl Fn(&mut V, bool, &mut Cx<'_, V>) + 'static) -> Self {
        let entity = self.view().clone();
        let call = move |event: &EventState| {
            entity.update_for(None, |view, cx| f(view, event.was_dropped(), cx));
        };
        self.listen(On::DragEnd, false, Rc::new(call))
    }
    /// The user released something with a payload of this type outside of all windows of the
    /// application, for example to give it a window of its own. The drag began in this element, or in
    /// one inside of it. Runs before [`Self::on_drag_end`], which gets `false`.
    ///
    /// The place is seen from the window where the drag began, so it can be negative.
    /// [`WindowHandle::position`](crate::WindowHandle::position) tells where that window is. Escape
    /// does not run this. While several windows are open on Wayland, the compositor has the drag. Then
    /// the place is the last one inside of the window, and Escape while the pointer is outside looks
    /// like a release.
    #[track_caller]
    pub fn on_drop_outside<T: 'static>(
        self,
        f: impl Fn(&mut V, &DragEvent<T>, &mut Cx<'_, V>) + 'static,
    ) -> Self {
        let entity = self.view().clone();
        let call = move |event: &EventState| {
            if let Some(drag) = event.dragged().event::<T>() {
                entity.update_for(None, |view, cx| f(view, &drag, cx));
            }
        };
        self.listen(On::DropOutside, false, Rc::new(call))
    }
    /// Something with a payload of this type is above the element. It runs for each movement.
    ///
    /// The innermost element that takes the type is the target, and no other one gets the event.
    /// `cx.prevent_default()` refuses the payload at this place: a release drops nothing, and the
    /// pointer shows it.
    #[track_caller]
    pub fn on_drag_over<T: 'static>(
        self,
        f: impl Fn(&mut V, &DragEvent<T>, &mut Cx<'_, V>) + 'static,
    ) -> Self {
        self.listen_drag(On::DragOver, f)
    }
    /// The drag is no longer above the element, or it ended there. Runs before [`Self::on_drop`].
    #[track_caller]
    pub fn on_drag_leave(self, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) -> Self {
        let entity = self.view().clone();
        let call = move |_: &EventState| entity.update_for(None, |view, cx| f(view, cx));
        self.listen(On::DragLeave, false, Rc::new(call))
    }
    /// The user released something with a payload of this type above the element. For files from the
    /// system, this is [`Files`].
    #[track_caller]
    pub fn on_drop<T: 'static>(
        self,
        f: impl Fn(&mut V, &DragEvent<T>, &mut Cx<'_, V>) + 'static,
    ) -> Self {
        self.listen_drag(On::Drop, f)
    }
    #[track_caller]
    fn listen_drag<T: 'static>(
        self,
        on: On,
        f: impl Fn(&mut V, &DragEvent<T>, &mut Cx<'_, V>) + 'static,
    ) -> Self {
        let entity = self.view().clone();
        let call = move |event: &EventState| {
            if let Some(drag) = event.dragged().event::<T>() {
                entity.update_for(Some(event), |view, cx| f(view, &drag, cx));
            }
        };
        self.listen(on, false, Rc::new(call))
    }
}
/// The same for rows. For the end of a drag, the element around the list has
/// [`on_drag_end`](Element::on_drag_end), because the row can be gone by then.
impl<V: 'static, T: 'static, K> Element<'_, RowUi<'_, V, T>, K> {
    /// The user drags this row, as with [`on_drag_start`](Element::on_drag_start) of other elements.
    #[track_caller]
    pub fn on_drag_start(
        self,
        f: impl Fn(&mut V, &Row<T>, &PointerEvent, &mut Cx<'_, V>) + 'static,
    ) -> Self {
        self.listen_row_event(On::DragStart, move |view, row, event, cx| {
            f(view, row, &event.pointer(), cx);
        })
    }
    /// Something with a payload of this type is above the row. `cx.prevent_default()` refuses it.
    #[track_caller]
    pub fn on_drag_over<P: 'static>(
        self,
        f: impl Fn(&mut V, &Row<T>, &DragEvent<P>, &mut Cx<'_, V>) + 'static,
    ) -> Self {
        self.listen_row_event(On::DragOver, move |view, row, event, cx| {
            if let Some(drag) = event.dragged().event::<P>() {
                f(view, row, &drag, cx);
            }
        })
    }
    /// The drag is no longer above the row, or it ended there.
    #[track_caller]
    pub fn on_drag_leave(self, f: impl Fn(&mut V, &Row<T>, &mut Cx<'_, V>) + 'static) -> Self {
        self.listen_row_event(On::DragLeave, move |view, row, _, cx| f(view, row, cx))
    }
    /// The user released something with a payload of this type above the row.
    #[track_caller]
    pub fn on_drop<P: 'static>(
        self,
        f: impl Fn(&mut V, &Row<T>, &DragEvent<P>, &mut Cx<'_, V>) + 'static,
    ) -> Self {
        self.listen_row_event(On::Drop, move |view, row, event, cx| {
            if let Some(drag) = event.dragged().event::<P>() {
                f(view, row, &drag, cx);
            }
        })
    }
}

impl Tree {
    /// Puts the preview of a drag next to the pointer.
    pub(crate) fn place_preview(&mut self, text: &mut dyn TextEngine) {
        let Some((e, pointer)) = self.preview else {
            return;
        };
        let window = self.scene.size;
        let size = self.layout(text, e, window);
        let at = [0, 1].map(|a| {
            let most = window[a] - EDGE - size[a];
            (pointer[a] + PREVIEW[a]).min(most).max(0.)
        });
        self.set_place(e, at);
    }
}

impl Window {
    /// Whether something is dragged above this window.
    pub(crate) fn has_drag_above(&self) -> bool {
        self.drag_above.is_some()
    }
    /// Whether a drag began in this window, whose button is still down.
    pub fn is_drag_source(&self) -> bool {
        DRAG.with_borrow(|drag| {
            drag.as_ref()
                .is_some_and(|d| !d.external && d.owner == self.id)
        })
    }
    /// The pointer moved with the button down. Returns whether a drag began.
    pub(crate) fn try_drag(&mut self, position: [f32; 2]) -> bool {
        let from = self.pointer.pressed_at;
        let is_far = (position[0] - from[0]).hypot(position[1] - from[1]) > START;
        let has_use = self.pointer.captured.is_some()
            || self.pointer.selecting.is_some()
            || self.is_selecting_text();
        if self.pointer.pressed.is_empty() || self.pointer.tried_drag || !is_far || has_use {
            return false;
        }
        self.pointer.tried_drag = true;
        let path = self.enabled(&self.pointer.pressed).to_vec();
        let start = Cell::new(PointerEvent::new(from, None));
        let event = EventState::new(Data::Pointer(start));
        ASKS.set(true);
        let mut wanted = None;
        let (mut ends, mut outside) = (Vec::new(), Vec::new());
        for &e in &path {
            if wanted.is_none() {
                self.dispatch_to(e, On::DragStart, &event);
                wanted = WANTED.take();
            }
            if wanted.is_some()
                && let Some(extra) = self.tree.extra(e.0).filter(|_| self.tree.is_live(e.0, e.1))
            {
                for listener in &extra.listeners {
                    let all = match listener.on {
                        On::DragEnd => &mut ends,
                        On::DropOutside => &mut outside,
                        _ => continue,
                    };
                    if let Call::View(f) = &listener.call {
                        all.push(f.clone());
                    }
                }
            }
        }
        ASKS.set(false);
        self.run_requests();
        let Some((payload, preview)) = wanted else {
            return false;
        };
        // The elements that got the press get their release, but no click.
        self.pointer_cancelled(crate::PointerButton::Primary);
        self.start_drag(Drag {
            id: 0,
            payload,
            preview: Some(preview),
            owner: self.id,
            external: false,
            pointer: position,
            ends,
            outside,
        });
        self.drag_to(Some(position));
        true
    }
    fn start_drag(&mut self, drag: Drag) {
        finish(Ending::Dropped);
        let id = NEXT.replace(NEXT.get() + 1);
        DRAG.set(Some(Drag { id, ..drag }));
        self.dismiss_tooltip();
        self.update_hover();
    }
    /// The drag is at a place in this window, or not above it any more. The host tells this for
    /// windows that do not get the pointer, because the button was pressed in another one. See
    /// [`Windows::move_drag`].
    pub fn drag_to(&mut self, position: Option<[f32; 2]>) {
        let size = self.tree.scene.size;
        let is_inside = |at: &[f32; 2]| (0..2).all(|a| at[a] >= 0. && at[a] < size[a]);
        let position = position.filter(is_inside);
        let known = self.drag_above.as_ref().map(|above| above.id);
        let Some(id) = current().filter(|_| position.is_some() && !self.files_elsewhere()) else {
            return self.leave_drag();
        };
        if known != Some(id) {
            self.leave_drag();
            self.drag_above = Some(Above {
                id,
                position,
                target: None,
                is_refused: false,
            });
            self.update_hover();
        }
        self.aim(position);
    }
    /// Finds the target at a place, and tells it. Without a place, it is the outermost one.
    fn aim(&mut self, position: Option<[f32; 2]>) {
        let payload = DRAG.with_borrow(|drag| drag.as_ref().map(|d| d.payload.clone()));
        let (Some(payload), Some(above)) = (payload, &mut self.drag_above) else {
            return;
        };
        above.position = position;
        let old = above.target;
        let new = self.find_drop(position, &payload);
        if let Some(old) = old.filter(|old| Some(*old) != new) {
            self.dispatch_to(old, On::DragLeave, &EventState::new(Data::None));
        }
        let mut is_refused = false;
        if let Some(new) = new {
            let over = Dragged::state(payload, position.unwrap_or_default(), false);
            self.dispatch_to(new, On::DragOver, &over);
            is_refused = over.prevented.get();
        }
        // A listener can have ended the drag.
        if let Some(above) = &mut self.drag_above {
            (above.target, above.is_refused) = (new, is_refused);
        }
        self.run_requests();
        self.show_preview(position);
        self.scroll_near(position);
    }
    /// Type checks do not deliver a second drag-over event on release.
    fn find_drop(&self, position: Option<[f32; 2]>, payload: &Rc<dyn Any>) -> Option<Named> {
        let dialog = self.front_dialog();
        let takes = |e: &Named| {
            if dialog.is_some_and(|root| !self.tree.is_inside(e.0, root)) {
                return false;
            }
            let question = Dragged::state(payload.clone(), [0.; 2], true);
            [On::DragOver, On::Drop].into_iter().any(|on| {
                self.call(*e, on, false, &question);
                question.dragged().is_taken.get()
            })
        };
        match position {
            Some(at) => {
                let hit = self.tree.hit(at);
                let path = hit.map_or_else(Vec::new, |e| self.tree.path(e));
                self.enabled(&path).iter().find(|e| takes(e)).copied()
            }
            None => {
                let mut all = self.tree.listening(On::Drop).into_iter();
                all.find(|e| !self.tree.is_disabled(e.0) && takes(e))
            }
        }
    }
    fn show_preview(&mut self, position: Option<[f32; 2]>) {
        let fill = DRAG.with_borrow(|drag| drag.as_ref().and_then(|d| d.preview.clone()));
        let (Some(position), Some(fill)) = (position, fill) else {
            return;
        };
        if let Some((e, at)) = &mut self.tree.preview {
            *at = position;
            let e = *e;
            self.tree.mark_layout(e);
            return;
        }
        let mut style = Kind::Popup.style();
        style.look.focusable = Look::NO_POINTER;
        let style = self.tree.styles.add(&style);
        let e = self.tree.create(Kind::Popup, style, Words::EMPTY);
        let scope = Scope::new(What::Part(fill), Site::here());
        self.tree.need_extra(e).scope = Some(Box::new(scope));
        self.tree.enter(e, self.tree.layer, NONE);
        self.tree.preview = Some((e, position));
        self.home = self.id;
        self.run_scope(e);
    }
    /// The drag is no longer above this window.
    fn leave_drag(&mut self) {
        let Some(above) = self.drag_above.take() else {
            return;
        };
        if let Some((e, _)) = self.tree.preview.take() {
            self.tree.remove(e);
        }
        self.edge_scroll = None;
        if let Some(target) = above.target {
            self.dispatch_to(target, On::DragLeave, &EventState::new(Data::None));
            self.run_requests();
        }
        self.update_hover();
    }
    pub(crate) fn drop_target(&self) -> Option<(Named, Option<[f32; 2]>)> {
        self.drag_above
            .as_ref()
            .filter(|above| Some(above.id) == current() && !above.is_refused)
            .and_then(|above| Some((above.target?, above.position)))
    }
    /// File offers belong to one window until the system offers them elsewhere.
    /// Late motion, leave and release events cannot take over another offer.
    fn files_elsewhere(&self) -> bool {
        DRAG.with_borrow(|drag| {
            drag.as_ref()
                .is_some_and(|d| d.external && d.owner != self.id)
        })
    }
    /// The button is up, or the system dropped its files. Returns whether an element took the
    /// payload.
    pub fn drop_drag(&mut self) -> bool {
        if self.has_old_drag() || self.files_elsewhere() {
            self.leave_drag();
            return false;
        }
        let payload = DRAG.with_borrow(|drag| drag.as_ref().map(|d| d.payload.clone()));
        let is_outside = self.drag_above.is_none();
        let target = self.drop_target();
        self.leave_drag();
        let mut was_dropped = false;
        // Layout, disabled state or the front dialog can change after hover.
        // Never redirect a drop to a target that did not accept the hover.
        if let (Some(payload), Some((target, position))) = (payload, target)
            && self.find_drop(position, &payload) == Some(target)
        {
            let event = Dragged::state(payload, position.unwrap_or_default(), false);
            self.dispatch_to(target, On::Drop, &event);
            was_dropped = event.dragged().is_taken.get();
        }
        finish(match was_dropped {
            true => Ending::Taken,
            false if is_outside => Ending::Outside,
            false => Ending::Dropped,
        });
        self.run_requests();
        self.update_hover();
        was_dropped
    }
    /// Ends the drag without a drop. Returns whether there was one.
    pub fn cancel_drag(&mut self) -> bool {
        if self.has_old_drag() || self.files_elsewhere() {
            self.leave_drag();
            return false;
        }
        let had_one = current().is_some();
        self.leave_drag();
        finish(Ending::Dropped);
        self.run_requests();
        self.update_hover();
        had_one
    }
    /// The user drags files of the system above this window. `position` is None if the system does
    /// not tell it.
    pub fn files_over(&mut self, paths: Vec<PathBuf>, position: Option<[f32; 2]>) {
        self.start_drag(Drag {
            id: 0,
            payload: Rc::new(Files { paths }),
            preview: None,
            owner: self.id,
            external: true,
            pointer: [0.; 2],
            ends: Vec::new(),
            outside: Vec::new(),
        });
        // The files can be other ones than before.
        self.leave_drag();
        self.drag_above = current().map(|id| Above {
            id,
            position: None,
            target: None,
            is_refused: false,
        });
        self.aim(position.or(self.pointer.position()));
        // The last known place can be somewhere without a target.
        let has_target = self.drag_above.as_ref().is_some_and(|a| a.target.is_some());
        if position.is_none() && !has_target {
            self.aim(None);
        }
    }
    /// The shape of the pointer during a drag above this window.
    pub(crate) fn drag_cursor(&self) -> Option<crate::Cursor> {
        let above = self.drag_above.as_ref()?;
        Some(match above.is_refused {
            true => crate::Cursor::Forbidden,
            false => crate::Cursor::Grabbing,
        })
    }
    /// Something else can be below the pointer now, or other keys are held.
    pub(crate) fn aim_again(&mut self) {
        let Some(above) = &self.drag_above else {
            return;
        };
        match Some(above.id) == current() {
            true => self.aim(above.position),
            // It ended in another window.
            false => self.leave_drag(),
        }
    }
    /// Whether the drag above this window ended in another one.
    pub(crate) fn has_old_drag(&self) -> bool {
        (self.drag_above.as_ref()).is_some_and(|above| Some(above.id) != current())
    }
    /// External files have no source window. Closing their destination ends that drag too.
    pub(crate) fn drop_source(&self) {
        let owns_drag = DRAG.with_borrow(|drag| drag.as_ref().is_some_and(|d| d.owner == self.id));
        if owns_drag {
            finish(Ending::Dropped);
        }
    }

    /// Scrolls while the pointer stays near the edge of an area, or outside of it for a selection.
    pub(crate) fn scroll_near(&mut self, position: Option<[f32; 2]>) {
        let old = self.edge_scroll.take();
        let Some(at) = position else {
            return;
        };
        let (path, is_held) = match self.selected_label() {
            Some(e) if !self.has_drag_above() => (self.tree.path(e), true),
            _ => {
                let hit = self.tree.hit(at);
                (hit.map_or_else(Vec::new, |e| self.tree.path(e)), false)
            }
        };
        for (e, birth) in path {
            let kind = self.tree.heads[e as usize].kind;
            if !kind.scrolls() {
                continue;
            }
            let [x, y, w, h] = self.tree.window_rect(e);
            let (now, most) = (self.tree.offset(e), self.tree.most_scroll(e));
            let can_scroll = self.tree.scrolling(e);
            let speed = [0, 1].map(|a| {
                let ([from, to], at) = ([[x, x + w], [y, y + h]][a], at[a]);
                // A text needs no edge inside, where the user selects precisely.
                let edge = if is_held {
                    1.
                } else {
                    SCROLL_EDGE.min((to - from) / 4.)
                };
                let (before, after) = (from + edge - at, at - (to - edge));
                let part = |v: f32| (v / SCROLL_EDGE).clamp(0.1, 1.) * SCROLL_SPEED;
                match () {
                    () if !can_scroll[a] => 0.,
                    () if before > 0. && now[a] > 0. => -part(before),
                    () if after > 0. && now[a] < most[a] => part(after),
                    () => 0.,
                }
            });
            if speed != [0.; 2] {
                self.edge_scroll = Some(EdgeScroll {
                    area: (e, birth),
                    speed,
                    since: old.map_or(self.time, |old| old.since),
                });
                return;
            }
        }
    }
    /// Moves the area at whose edge the pointer is, by the time since the last frame.
    pub(crate) fn run_edge_scroll(&mut self) {
        let Some(scroll) = &mut self.edge_scroll else {
            return;
        };
        let time = self.time.saturating_sub(scroll.since);
        // After a pause of the window, it does not jump.
        let time = time.min(Duration::from_millis(100)).as_secs_f32();
        scroll.since = self.time;
        let ((e, birth), by) = (scroll.area, scroll.speed.map(|v| v * time));
        if time > 0. && self.tree.is_live(e, birth) {
            self.tree.scroll_by(e, by.map(f64::from));
            self.follow_scroll();
        }
    }
    pub(crate) fn needs_edge_scroll(&self) -> bool {
        (self.edge_scroll.as_ref()).is_some_and(|s| s.since < self.time)
    }
    /// When the area has to move again.
    pub(crate) fn scrolls_at(&self) -> Option<Duration> {
        (self.edge_scroll.as_ref()).map(|s| s.since + Duration::from_millis(8))
    }
}

impl Windows {
    /// Tells where the drag is, if the system tells it for all windows: in one of them, or in none.
    /// The host does this instead of [`Window::pointer_moved`] while [`Window::is_drag_source`].
    pub fn move_drag(&mut self, to: Option<(WindowId, [f32; 2])>) {
        let ids: Vec<_> = self.ids().collect();
        for id in ids {
            let at = to.filter(|to| to.0 == id).map(|to| to.1);
            let window = self.get(id).expect("it is one of them");
            if at.is_some() || window.has_drag_above() {
                window.drag_to(at);
            }
        }
    }
    /// Whether the drag is above one of the windows.
    #[cfg(all(target_os = "linux", feature = "native"))]
    pub(crate) fn has_drag_above(&mut self) -> bool {
        let ids: Vec<_> = self.ids().collect();
        ids.into_iter()
            .any(|id| self.get(id).is_some_and(|window| window.has_drag_above()))
    }
    /// Drops what is dragged into the window that it is above. Returns whether an element took it.
    pub fn drop_drag(&mut self) -> bool {
        let ids: Vec<_> = self.ids().collect();
        for id in ids {
            let window = self.get(id).expect("it is one of them");
            if window.has_old_drag() {
                window.leave_drag();
            } else if window.has_drag_above() {
                return window.drop_drag();
            }
        }
        finish(Ending::Outside);
        false
    }
}
