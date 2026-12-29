//! Finds the element under the pointer and gives it events.
use crate::{
    bars::Drag,
    commands,
    drag::{self, Dragged},
    entity::run_deferred,
    focus::{KeyEvent, Modifiers, RawKeyEvent, has_mac_keys},
    menu_keys::MenuKey,
    native::{MotionEvent, WindowEvent},
    record::{Call, NodeListener, Site},
    refs::in_window,
    scene::Color,
    style::Look,
    text_target::TextEvent,
    theme,
    tree::{Kind, NONE, Tree, flag},
    wheel::Gesture,
    window::Window,
};
use std::cell::Cell;

/// A button of a pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointerButton {
    /// Usually the left one.
    Primary,
    /// Usually the right one.
    Secondary,
    /// The wheel.
    Middle,
    /// The one at the side that goes back, as in a browser. It clicks nothing.
    Back,
    /// The one at the side that goes forward again.
    Forward,
}
/// The pointer moved, or a button changed.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct PointerEvent {
    /// Logical pixels from the top left of the window.
    pub position: [f32; 2],
    /// From the top left of the element of the listener, in its own units. Inside of `ui.scaled`,
    /// these are the units of the canvas.
    pub local: [f32; 2],
    /// How far the pointer moved since the button was pressed, in the units of the element. Only
    /// events after `cx.capture_pointer()` have it. It does not depend on where the element is
    /// now, so an element that follows the pointer can use it.
    pub drag: Option<[f32; 2]>,
    /// The button that changed.
    pub button: Option<PointerButton>,
    /// True on a synthetic pointer up when a press is interrupted, for example
    /// by focus loss. A drag tool can restore its starting state instead of committing.
    pub is_cancelled: bool,
    /// The number of the shape at the pointer, if the element is a canvas; see
    /// [`Canvas::target`](crate::Canvas::target).
    pub target: Option<u32>,
    /// The byte of the document that is closest to the pointer, if the element is a canvas with
    /// lines of one; see [`Canvas::document_line`](crate::Canvas::document_line). A press puts the
    /// caret there, and a drag the end of the selection.
    pub text: Option<usize>,
    /// Keys that are held.
    pub modifiers: Modifiers,
}
impl PointerEvent {
    pub(crate) fn new(position: [f32; 2], button: Option<PointerButton>) -> Self {
        Self {
            position,
            local: position,
            drag: None,
            button,
            is_cancelled: false,
            target: None,
            text: None,
            modifiers: Modifiers::default(),
        }
    }
}
/// Where a step of the wheel is in the gesture of a touchpad. An application needs it to zoom or pan
/// by itself, for example to go back to a limit when the fingers leave.
///
/// | System | What it tells |
/// | --- | --- |
/// | macOS, touchpad | All of them |
/// | Wayland, touchpad | `Began`, `Changed` and `Ended`. The system sends no momentum |
/// | Browser, finger on the screen | `Began`, `Changed` and `Ended` |
/// | X11, a browser with a touchpad, and each wheel with notches | Only `None` |
///
/// Without phases, a pause of 150 ms is a good end of a gesture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WheelPhase {
    /// The system tells nothing about a gesture.
    #[default]
    None,
    /// Fingers came to the touchpad.
    Began,
    /// The fingers are there.
    Changed,
    /// The fingers left. On macOS, momentum can follow, but the system does not tell whether it
    /// will.
    Ended,
    /// The system goes on with the movement after the fingers left.
    Momentum,
    /// The momentum is over, by itself or because fingers came back.
    MomentumEnded,
}
/// The wheel or a touchpad moved, or a gesture on a touchpad began or ended.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct WheelEvent {
    /// Logical pixels from the top left of the window.
    pub position: [f32; 2],
    /// How far the content should move. Positive numbers show what is right and below. Both are
    /// often zero when a gesture begins or ends.
    pub delta: [f32; 2],
    /// Where this is in the gesture. The event goes to what is below the pointer now, which is not
    /// always where the gesture began.
    pub phase: WheelPhase,
    /// Keys that are held. With Shift, a wheel scrolls sideways, but `delta` is still what the
    /// wheel did.
    pub modifiers: Modifiers,
}

/// The part of a magnification gesture delivered to a pinch listener.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinchPhase {
    /// The fingers touched the trackpad.
    Began,
    /// The distance between the fingers changed.
    Changed,
    /// The fingers left the trackpad.
    Ended,
    /// The system interrupted the gesture.
    Cancelled,
}

/// A trackpad pinch at the current pointer position.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct PinchEvent {
    /// Logical pixels from the top left of the window.
    pub position: [f32; 2],
    /// Incremental magnification. Positive values zoom in. Zero can mark a phase boundary.
    pub delta: f64,
    /// Where this step is in the gesture.
    pub phase: PinchPhase,
    /// Keys held during the step.
    pub modifiers: Modifiers,
}

/// The shape of the pointer. See [`crate::Element::cursor`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
#[repr(u32)]
pub enum Cursor {
    /// The usual arrow.
    #[default]
    Arrow,
    /// A hand, for links.
    Hand,
    /// For text that can be selected or edited. Inputs have it by themselves.
    Text,
    /// For an edge between two columns.
    ColumnResize,
    /// For an edge between two rows.
    RowResize,
    /// Something here can be dragged.
    Grab,
    /// Something is being dragged.
    Grabbing,
    /// For choosing a point.
    Crosshair,
    /// The pointer cannot do anything here.
    Forbidden,
}
impl Cursor {
    fn of(number: u32) -> Self {
        let all = [
            Self::Arrow,
            Self::Hand,
            Self::Text,
            Self::ColumnResize,
            Self::RowResize,
            Self::Grab,
            Self::Grabbing,
            Self::Crosshair,
            Self::Forbidden,
        ];
        all[number as usize]
    }
}

/// The event that a listener waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum On {
    Click,
    DoubleClick,
    ContextMenu,
    Down,
    Move,
    Up,
    Wheel,
    Pinch,
    Hover,
    Key,
    RawKey,
    Focus,
    /// Enter in an input.
    Submit,
    /// A link in a text was opened.
    Link,
    Motion,
    Window,
    /// A key for a menu bar.
    MenuKey,
    /// Assistive technology opens or closes the element.
    Expand,
    Command,
    DragStart,
    DragEnd,
    DropOutside,
    DragOver,
    DragLeave,
    Drop,
    /// An element that keeps its text itself gets some.
    Text,
}
impl On {
    /// What is disabled ends such an event, also for the elements around it.
    fn is_for_controls(self) -> bool {
        matches!(self, Self::Click | Self::DoubleClick | Self::ContextMenu)
    }
    /// Such a listener does not make an element stop the pointer.
    fn ignores_pointer(self) -> bool {
        matches!(
            self,
            Self::Motion
                | Self::Window
                | Self::MenuKey
                | Self::Command
                | Self::DragEnd
                | Self::DropOutside
                | Self::Expand
        )
    }
}
#[derive(Debug)]
pub(crate) enum Data {
    /// A click by a key, and what has no data.
    None,
    /// Each element gets it with its own [`PointerEvent::local`].
    Pointer(Cell<PointerEvent>),
    Wheel(WheelEvent),
    Pinch(PinchEvent),
    Key(KeyEvent),
    RawKey(RawKeyEvent),
    Link(u32),
    Motion(MotionEvent),
    Window(WindowEvent),
    MenuKey(MenuKey),
    /// An entity gets it, and no element.
    Close,
    Command(commands::Call),
    Dragged(Dragged),
    /// Whether something took what was dragged.
    Dropped(bool),
    /// The pointer or the focus came, or left. The same for an element that opens or closes.
    Inside(bool),
    Text(TextEvent),
}
/// An event and what listeners decided about it.
#[derive(Debug)]
pub struct EventState {
    data: Data,
    pub(crate) stopped: Cell<bool>,
    pub(crate) prevented: Cell<bool>,
    pub(crate) captured: Cell<bool>,
    /// A listener got it.
    pub(crate) heard: Cell<bool>,
    /// Disabled elements get it too, because it ends something that they know.
    reaches_disabled: bool,
    /// Where the element of the running listener is in the window.
    pub(crate) rect: Cell<[f32; 4]>,
}
impl EventState {
    pub(crate) fn new(data: Data) -> Self {
        Self {
            data,
            stopped: Cell::new(false),
            prevented: Cell::new(false),
            captured: Cell::new(false),
            heard: Cell::new(false),
            reaches_disabled: false,
            rect: Cell::new([0.; 4]),
        }
    }
    /// An event that ends what an element knows, so it also reaches disabled ones.
    pub(crate) fn ending(data: Data) -> Self {
        Self {
            reaches_disabled: true,
            ..Self::new(data)
        }
    }
    pub(crate) fn pointer(&self) -> PointerEvent {
        match &self.data {
            Data::Pointer(event) => event.get(),
            other => unreachable!("a pointer listener got {other:?}"),
        }
    }
    pub(crate) fn pinch(&self) -> PinchEvent {
        match self.data {
            Data::Pinch(event) => event,
            ref other => unreachable!("a pinch listener got {other:?}"),
        }
    }
    pub(crate) fn wheel(&self) -> WheelEvent {
        match self.data {
            Data::Wheel(event) => event,
            ref other => unreachable!("a wheel listener got {other:?}"),
        }
    }
    pub(crate) fn key(&self) -> KeyEvent {
        match self.data {
            Data::Key(event) => event,
            ref other => unreachable!("a key listener got {other:?}"),
        }
    }
    /// Whether this is a shortcut, and counts. Then nothing else uses the key.
    pub(crate) fn takes(&self, shortcut: KeyEvent) -> bool {
        let is_it = self.key().is_same(shortcut);
        if is_it {
            self.stopped.set(true);
            self.prevented.set(true);
        }
        is_it && !self.key().is_repeat
    }
    pub(crate) fn raw_key(&self) -> RawKeyEvent {
        match self.data {
            Data::RawKey(event) => event,
            ref other => unreachable!("a listener for raw keys got {other:?}"),
        }
    }
    pub(crate) fn link(&self) -> u32 {
        match self.data {
            Data::Link(link) => link,
            ref other => unreachable!("a listener for links got {other:?}"),
        }
    }
    pub(crate) fn motion(&self) -> MotionEvent {
        match self.data {
            Data::Motion(event) => event,
            ref other => unreachable!("a listener for motion got {other:?}"),
        }
    }
    pub(crate) fn window(&self) -> WindowEvent {
        match self.data {
            Data::Window(change) => change,
            ref other => unreachable!("a listener for the window got {other:?}"),
        }
    }
    pub(crate) fn menu_key(&self) -> MenuKey {
        match self.data {
            Data::MenuKey(key) => key,
            ref other => unreachable!("a menu bar got {other:?}"),
        }
    }
    pub(crate) fn dragged(&self) -> &Dragged {
        match &self.data {
            Data::Dragged(drag) => drag,
            other => unreachable!("a listener for a drag got {other:?}"),
        }
    }
    pub(crate) fn was_dropped(&self) -> bool {
        match self.data {
            Data::Dropped(was_dropped) => was_dropped,
            ref other => unreachable!("a listener for the end of a drag got {other:?}"),
        }
    }
    pub(crate) fn command(&self) -> &commands::Call {
        match &self.data {
            Data::Command(call) => call,
            other => unreachable!("a listener for a command got {other:?}"),
        }
    }
    pub(crate) fn text(&self) -> &TextEvent {
        match &self.data {
            Data::Text(event) => event,
            other => unreachable!("a listener for text got {other:?}"),
        }
    }
    pub(crate) fn inside(&self) -> bool {
        match self.data {
            Data::Inside(inside) => inside,
            ref other => unreachable!("a listener for hover, focus or opening got {other:?}"),
        }
    }
}

/// Which listeners get an event. A key goes to the focused element first.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    All,
    /// Those that capture it, and those of the first element of the path.
    Focused,
    /// Only those that capture it.
    Capture,
    /// The others.
    Around,
}
/// An element and its birth number, which shows whether it still is the same one.
pub(crate) type Named = (u32, u32);
/// What a pointer did last. It belongs to the window, so a view in two places has it twice.
#[derive(Default)]
pub(crate) struct Pointer {
    pub position: Option<[f32; 2]>,
    /// From the element under the pointer to the root.
    pub hovered: Vec<Named>,
    pub pressed: Vec<Named>,
    /// The elements that got the last click. A double click needs the same ones.
    clicked: Vec<Named>,
    /// Buttons that are down, and the elements that got their press.
    pub held: Vec<(PointerButton, Vec<Named>)>,
    pub captured: Option<Named>,
    /// The button whose release ends the capture. None if none was down, and then any does.
    captured_by: Option<PointerButton>,
    /// Whether this press has asked its elements for a drag.
    pub tried_drag: bool,
    /// Where the last button was pressed.
    pub pressed_at: [f32; 2],
    /// The input whose text the pointer selects.
    pub selecting: Option<Named>,
    /// The scroll bar that the pointer drags.
    pub bar: Option<Drag>,
    pub gesture: Gesture,
    /// The element and the link that got the press.
    link: Option<(u32, u32)>,
}

impl Pointer {
    /// The elements that wait for the rest of a press or a drag.
    pub fn in_use(&self) -> impl Iterator<Item = Named> + '_ {
        let held = self.held.iter().filter_map(|held| held.1.first());
        let pressed = self.pressed.first();
        let bar = self.bar.as_ref().map(|bar| bar.area);
        let others = [self.captured, self.selecting, bar];
        held.chain(pressed)
            .copied()
            .chain(others.into_iter().flatten())
    }
    pub fn position(&self) -> Option<[f32; 2]> {
        self.position
    }
}
impl Tree {
    /// The topmost element at a position in the window.
    pub(crate) fn hit(&self, position: [f32; 2]) -> Option<u32> {
        let above = self.hit_in(self.layer, position);
        above.or_else(|| self.hit_in(self.root, position))
    }
    /// The smallest element at a position, also one that does not stop the pointer.
    #[cfg(feature = "devtools")]
    pub(crate) fn hit_any(&self, at: [f32; 2]) -> Option<u32> {
        fn inside(tree: &Tree, e: u32, at: [f32; 2]) -> Option<u32> {
            let is_group = tree.heads[e as usize].kind == Kind::Group;
            let [x, y, w, h] = tree.window_rect(e);
            let is_in = (x..x + w).contains(&at[0]) && (y..y + h).contains(&at[1]);
            if !is_group && !is_in {
                return None;
            }
            let mut child = tree.links[e as usize].last;
            while child != NONE {
                let found = inside(tree, child, at);
                if found.is_some() {
                    return found;
                }
                child = tree.links[child as usize].previous;
            }
            (!is_group).then_some(e)
        }
        // What stops the pointer hides what is below it.
        inside(self, self.hit(at).unwrap_or(self.root), at)
    }
    /// `at` is relative to the content of the parent.
    fn hit_in(&self, e: u32, at: [f32; 2]) -> Option<u32> {
        let head = &self.heads[e as usize];
        if self.style(e).look.focusable & Look::NO_POINTER != 0 {
            return None;
        }
        if head.kind == Kind::Group && self.style(e).look.grouped == 0 {
            return self.hit_children(e, at);
        }
        let g = &self.geometry[e as usize];
        let style = self.style(e);
        let move_by = style.look.translate;
        let own = [0, 1].map(|a| at[a] - g.place[a] - move_by[a]);
        let within = |by: f32| (0..2).all(|a| own[a] >= -by && own[a] < g.size[a] + by);
        let inside = within(0.);
        let cuts = style.look.clip != 0 || head.kind.has_space();
        if !inside && (cuts || !within(self.outside(e))) {
            return None;
        }
        let content = match head.kind {
            kind if kind.scrolls() => {
                let scroll = self.extra(e).map_or([0.; 2], |x| x.scroll);
                [own[0] + scroll[0], own[1] + scroll[1]]
            }
            Kind::Fit => {
                let (rest, scale) = self.canvas_place(e, g.size);
                if scale <= 0. {
                    return None;
                }
                [0, 1].map(|a| (own[a] - rest[a]) / scale)
            }
            _ => own,
        };
        // Nothing scrolls into the room of the bars.
        let shows = !head.kind.scrolls() || {
            let view = self.view_of(e);
            (0..2).all(|a| own[a] < view[a])
        };
        if shows && let Some(hit) = self.hit_children(e, content) {
            return Some(hit);
        }
        (inside && self.is_solid(e)).then_some(e)
    }
    fn hit_children(&self, e: u32, at: [f32; 2]) -> Option<u32> {
        let mut child = self.links[e as usize].last;
        while child != NONE {
            // Most of many siblings are somewhere else. One with a space can have moved.
            let g = &self.geometry[child as usize];
            let by = self.outside(child);
            let is_inside = (0..2).all(|a| {
                let own = at[a] - g.place[a];
                own >= -by && own < g.size[a] + by
            });
            if (is_inside || self.extra(child).is_some())
                && let Some(hit) = self.hit_in(child, at)
            {
                return Some(hit);
            }
            child = self.links[child as usize].previous;
        }
        None
    }
    /// All layers are untransformed children. Padding can offset the drawing area.
    fn layer_target(&self, e: u32, at: [f32; 2]) -> Option<u32> {
        let mut child = self.links[e as usize].last;
        while child != NONE {
            let g = &self.geometry[child as usize];
            let p = [0, 1].map(|i| at[i] - g.place[i]);
            if (0..2).all(|i| p[i] >= 0. && p[i] < g.size[i])
                && let Some(target) = self.drawing(child).and_then(|d| d.target_at(p))
            {
                return Some(target);
            }
            child = self.links[child as usize].previous;
        }
        None
    }
    /// Whether an element itself stops the pointer. A container without a look does not, so
    /// that a layer above others leaves them usable.
    fn is_solid(&self, e: u32) -> bool {
        let head = &self.heads[e as usize];
        let look = &self.style(e).look;
        matches!(
            head.kind,
            Kind::Label | Kind::Button | Kind::Input | Kind::Dialog
        ) || head.kind.scrolls()
            || look.focusable & Look::SELECTABLE != 0
            || look.background != Color::NONE
            || look.hover_background != Color::NONE
            || (self.extra(e)).is_some_and(|x| x.listeners.iter().any(|l| !l.on.ignores_pointer()))
            || self.row_of(e).is_some_and(|(list, record, part)| {
                self.each(list).is_some_and(|each| {
                    let listeners = &each.template_of(record).listeners;
                    let mut own = listeners.iter().filter(|l| l.0 == part);
                    own.any(|l| !l.1.on.ignores_pointer())
                })
            })
            || self.has_tooltip(e)
    }
    /// Whether an element has a listener for an event.
    pub(crate) fn listens(&self, e: u32, on: On) -> bool {
        let own = self
            .extra(e)
            .is_some_and(|x| x.listeners.iter().any(|l| l.on == on));
        own || self.row_of(e).is_some_and(|(list, record, part)| {
            self.each(list).is_some_and(|each| {
                let listeners = &each.template_of(record).listeners;
                listeners.iter().any(|l| l.0 == part && l.1.on == on)
            })
        })
    }
    /// All elements with a listener for an event.
    pub(crate) fn listening(&self, on: On) -> Vec<Named> {
        let mut found = Vec::new();
        for root in [self.root, self.layer] {
            let mut e = root;
            loop {
                if self.listens(e, on) {
                    found.push((e, self.heads[e as usize].birth));
                }
                e = self.after(e, root);
                if e == root {
                    break;
                }
            }
        }
        found
    }
    /// Whether an element gets no input, because it or one around it is disabled or inert.
    pub(crate) fn is_disabled(&self, e: u32) -> bool {
        self.is_around(e, Look::blocks_input)
    }
    /// Whether an element, or one around it, is disabled and says so.
    pub(crate) fn looks_disabled(&self, e: u32) -> bool {
        self.is_around(e, |look| look.disabled != 0)
    }
    /// Whether an element, or one around it, is inert.
    pub(crate) fn is_inert(&self, e: u32) -> bool {
        self.is_around(e, |look| look.focusable & Look::INERT != 0)
    }
    fn is_around(&self, mut e: u32, has: impl Fn(&Look) -> bool) -> bool {
        while e != NONE {
            if has(&self.style(e).look) {
                return true;
            }
            e = self.event_parent(e);
        }
        false
    }
    /// From an element to the root. From a popup, it goes on where the popup was written.
    pub(crate) fn path(&self, mut e: u32) -> Vec<Named> {
        let mut path = Vec::new();
        while e != NONE {
            path.push((e, self.heads[e as usize].birth));
            e = self.event_parent(e);
        }
        path
    }
    pub(crate) fn set_flag(&mut self, (e, birth): Named, flag: u16, on: bool) {
        // One that moved to another window has the flags of its new window.
        if !self.is_live(e, birth) || self.has(e, flag) == on || !self.is_here(e) {
            return;
        }
        self.heads[e as usize].flags ^= flag;
        if flag == flag::HOVER && self.heads[e as usize].kind.scrolls() {
            self.queue_bars(e);
        }
        let look = &self.style(e).look;
        let shown = match flag {
            flag::HOVER => look.hover_background,
            flag::FOCUS if self.has_links(e) => theme::FOCUS,
            flag::FOCUS => look.focus_border,
            _ => look.pressed_background,
        };
        if shown != Color::NONE {
            self.mark_paint(e);
        }
    }
}

impl Window {
    /// Deliver a trackpad pinch to the elements under the pointer. Returns whether
    /// a listener prevented the host's default action. Pinches never scroll a list.
    pub fn pinch(&mut self, phase: PinchPhase, delta: f64) -> bool {
        self.pinch_with(phase, delta, self.modifiers)
    }
    pub(crate) fn pinch_with(
        &mut self,
        phase: PinchPhase,
        delta: f64,
        modifiers: Modifiers,
    ) -> bool {
        let Some(position) = self.pointer.position else {
            return false;
        };
        if !delta.is_finite() {
            return false;
        }
        self.alt.is_used();
        self.dismiss_tooltip();
        let path = self.pointer.hovered.clone();
        let event = EventState::new(Data::Pinch(PinchEvent {
            position,
            delta,
            phase,
            modifiers,
        }));
        self.dispatch(&path, On::Pinch, &event)
    }

    /// Gives an event the position in one element.
    fn localize(&self, e: u32, event: &EventState) {
        let pointer = match &event.data {
            Data::Pointer(pointer) => Some(pointer),
            Data::Dragged(drag) => Some(&drag.pointer),
            _ => None,
        };
        if let Some(pointer) = pointer {
            let mut new = pointer.get();
            let (at, scale) = self.tree.window_place(e);
            (new.target, new.text) = (None, None);
            // Nothing is visible in a canvas without room.
            if scale > 0. {
                new.local = [0, 1].map(|a| (new.position[a] - at[a]) / scale);
                let from = self.pointer.pressed_at;
                new.drag = (self.pointer.captured.is_some())
                    .then(|| [0, 1].map(|a| (new.position[a] - from[a]) / scale));
                let drawing = self.tree.drawing(e);
                new.target = if self.tree.style(e).look.focusable & Look::CANVAS_LAYERS != 0 {
                    self.tree.layer_target(e, new.local)
                } else {
                    drawing.and_then(|d| d.target_at(new.local))
                };
                if drawing.is_some_and(|d| !d.lines.is_empty()) {
                    new.text = self.tree.document_position(e, new.local);
                }
            }
            pointer.set(new);
        }
    }
    /// Calls the listeners of an element. Returns whether one of a control ran, or one of an
    /// element that acts as a button.
    pub(crate) fn call(
        &self,
        (e, birth): Named,
        on: On,
        capture: bool,
        event: &EventState,
    ) -> bool {
        #[cfg(feature = "devtools")]
        let _quiet = crate::trace::Quiet::when(self.is_tool);
        if !self.tree.is_live(e, birth) {
            return false;
        }
        let is_pressable = self.tree.is_pressable(e);
        let mut of_control = false;
        let wanted = |l: &&NodeListener| l.on == on && l.capture == capture;
        event.rect.set(self.tree.window_rect(e));
        if let Some(extra) = self.tree.extra(e) {
            for listener in extra.listeners.iter().filter(wanted) {
                if let Call::View(f) = &listener.call {
                    of_control |= listener.of_control || is_pressable;
                    self.localize(e, event);
                    event.heard.set(true);
                    self.listen(e, listener.site, || {
                        f(event);
                        run_deferred();
                    });
                }
            }
        }
        if let Some((list, record, part)) = self.tree.row_of(e)
            && let Some(each) = self.tree.each(list)
        {
            let listeners = &each.template_of(record).listeners;
            for (_, listener) in listeners.iter().filter(|l| l.0 == part) {
                if let Call::Row(n) = listener.call
                    && wanted(&listener)
                {
                    of_control |= listener.of_control || is_pressable;
                    self.localize(e, event);
                    event.heard.set(true);
                    self.listen(e, listener.site, || {
                        each.rows.call(n, record, event);
                        run_deferred();
                    });
                }
            }
        }
        of_control
    }
    /// Runs a listener of an element.
    fn listen(&self, e: u32, site: Site, f: impl FnOnce()) {
        // A listener of the inspector can ask for something else.
        #[cfg(feature = "devtools")]
        self.note_input();
        let window = self.acts_for;
        let place = match self.tree.queue_of(e) {
            place if place == self.id => window,
            place => place,
        };
        #[cfg(debug_assertions)]
        self.checks.listen(site, || in_window(window, place, f));
        #[cfg(not(debug_assertions))]
        {
            let _ = site;
            in_window(window, place, f);
        }
    }
    /// Gives an event to a single element.
    pub(crate) fn dispatch_to(&mut self, e: Named, on: On, event: &EventState) {
        self.call(e, on, false, event);
    }
    /// The part of a path that gets events, because nothing around it is disabled.
    pub(crate) fn enabled<'a>(&self, path: &'a [Named]) -> &'a [Named] {
        let is_disabled = |&(e, birth): &Named| {
            self.tree.is_live(e, birth) && self.tree.style(e).look.blocks_input()
        };
        path.iter()
            .rposition(is_disabled)
            .map_or(path, |at| &path[at + 1..])
    }
    /// Gives an event to the elements of a path, first from the root and then back. Returns whether
    /// a control used it or a listener prevented it, so that it means nothing else.
    pub(crate) fn dispatch(&mut self, path: &[Named], on: On, event: &EventState) -> bool {
        let is_used = self.dispatch_part(path, on, event, Reach::All);
        self.run_requests();
        is_used || event.prevented.get()
    }
    /// Gives an event to some of the elements. The caller runs the requests. Returns whether a
    /// control used it.
    pub(crate) fn dispatch_part(
        &mut self,
        path: &[Named],
        on: On,
        event: &EventState,
        reach: Reach,
    ) -> bool {
        let focused = path.first().copied();
        // What is disabled still scrolls, and knows whether the pointer is above it.
        let path = match self.enabled(path) {
            _ if on == On::Wheel || event.reaches_disabled => path,
            enabled if on.is_for_controls() && enabled.len() < path.len() => return true,
            enabled => enabled,
        };
        let down = path.iter().rev().map(|e| (e, true));
        for (&e, capture) in down.chain(path.iter().map(|e| (e, false))) {
            let is_first = capture || Some(e) == focused;
            if reach != Reach::All
                && match reach {
                    Reach::Capture => !capture,
                    _ => is_first != (reach == Reach::Focused),
                }
            {
                continue;
            }
            // Key capture and focused delivery are separate steps. Prevention
            // still allows the other listeners in the current step.
            if event.stopped.get() || (reach == Reach::Focused && !capture && event.prevented.get())
            {
                return false;
            }
            let of_control = self.call(e, on, capture, event);
            let ends = match on {
                // It used the click, like a key that means something to it.
                On::Click => of_control,
                // The clicks before it ended there too.
                On::DoubleClick => of_control || self.is_button(e),
                // Only one menu opens.
                On::ContextMenu => event.heard.get(),
                _ => false,
            };
            if ends && !capture {
                return true;
            }
            if event.captured.take() {
                let of_event = match &event.data {
                    Data::Pointer(event) => event.get().button,
                    _ => None,
                };
                let held = self.pointer.held.first().map(|held| held.0);
                self.pointer.captured = Some(e);
                self.pointer.captured_by = of_event.or(held);
            }
        }
        false
    }
    fn is_button(&self, (e, birth): Named) -> bool {
        self.tree.is_live(e, birth) && self.tree.is_pressable(e)
    }
    /// Tells the closest element that wants to know. Without a position, a key asked for the menu,
    /// and it opens below the element with the focus. Returns whether an element listens.
    pub(crate) fn open_context_menu(&mut self, path: &[Named], at: Option<[f32; 2]>) -> bool {
        let Some(&(first, _)) = path.first() else {
            return false;
        };
        let at = at.unwrap_or_else(|| {
            let [x, y, _, height] = self.tree.window_rect(first);
            [x, y + height]
        });
        let event = PointerEvent::new(at, None);
        let state = EventState::new(Data::Pointer(Cell::new(event)));
        self.dispatch(path, On::ContextMenu, &state);
        state.heard.get()
    }
    fn target(&self) -> Vec<Named> {
        match self.pointer.captured {
            Some((e, birth)) if self.tree.is_live(e, birth) => self.tree.path(e),
            _ => self.pointer.hovered.clone(),
        }
    }
    /// The shape of the pointer at its last position.
    pub fn cursor(&self) -> Cursor {
        if let Some(cursor) = self.drag_cursor() {
            return cursor;
        }
        let is_free = self.pointer.captured.is_none();
        if self.drags_bar()
            || is_free && (self.pointer.position).is_some_and(|at| self.bar_at(at).is_some())
        {
            return Cursor::Arrow;
        }
        if is_free && self.link_below().is_some() {
            return Cursor::Hand;
        }
        let path = self.target();
        let mut found = self.enabled(&path).iter().filter_map(|&(e, birth)| {
            if !self.tree.is_live(e, birth) {
                return None;
            }
            match (self.tree.style(e).look.focusable & Look::CURSORS) >> Look::CURSOR {
                0 if self.tree.heads[e as usize].kind == Kind::Input => Some(Cursor::Text),
                0 if self.shows_text_cursor((e, birth), &path) => Some(Cursor::Text),
                0 => None,
                number => Some(Cursor::of(number - 1)),
            }
        });
        found.next().unwrap_or_default()
    }
    fn shows_text_cursor(&self, e: Named, path: &[Named]) -> bool {
        self.tree.heads[e.0 as usize].kind == Kind::Label
            && self.tree.selectable_around(path).is_some()
    }
    /// Finds the hovered elements again, and tells them.
    #[inline]
    pub(crate) fn update_hover(&mut self) {
        if self.pointer.position.is_some() || !self.pointer.hovered.is_empty() {
            self.update_hover_now();
        }
    }
    #[inline(never)]
    fn update_hover_now(&mut self) {
        // While something is dragged, nothing else is meant.
        let position = self.pointer.position.filter(|_| !drag::is_active());
        let hit = position.and_then(|at| self.tree.hit(at));
        let new = hit.map_or_else(Vec::new, |e| self.tree.path(e));
        if new == self.pointer.hovered {
            return;
        }
        let old = std::mem::replace(&mut self.pointer.hovered, new.clone());
        self.hover_tooltip();
        self.tell_difference(&old, &new, On::Hover);
    }
    /// Tells the elements that are in only one of two paths.
    pub(crate) fn tell_difference(&mut self, old: &[Named], new: &[Named], on: On) {
        for (list, other, inside) in [(old, new, false), (new, old, true)] {
            for &e in list.iter().filter(|e| !other.contains(e)) {
                if on == On::Hover {
                    self.tree.set_flag(e, flag::HOVER, inside);
                }
                self.call(e, on, false, &EventState::new(Data::Inside(inside)));
            }
        }
    }
    /// The pointer moved to a position in logical pixels.
    pub fn pointer_moved(&mut self, position: [f32; 2]) {
        self.pointer.position = Some(position);
        #[cfg(feature = "devtools")]
        if self.tool_pointer(position, None) {
            return;
        }
        if self.is_drag_source() {
            drag::note_pointer(position);
            return self.drag_to(Some(position));
        }
        if self.try_drag(position) {
            return;
        }
        self.update_hover();
        if self.drags_bar() {
            return self.drag_bar(position);
        }
        let event = self.pointer_event(position, None);
        let path = self.target();
        let state = EventState::new(Data::Pointer(Cell::new(event)));
        self.dispatch(&path, On::Move, &state);
        if !state.prevented.get() {
            self.drag_selection(position);
            self.drag_text(position);
        }
    }
    /// The pointer left the window.
    pub fn pointer_left(&mut self) {
        self.pointer.position = None;
        self.update_hover();
    }
    /// A button was pressed at the last position.
    pub fn pointer_pressed(&mut self, button: PointerButton) {
        let Some(position) = self.pointer.position else {
            return;
        };
        #[cfg(feature = "devtools")]
        if self.tool_pointer(position, Some(button)) {
            return;
        }
        if self.pointer.captured.is_none() {
            self.pointer.pressed_at = position;
        }
        self.make_active();
        self.used_key = false;
        self.alt.is_used();
        if button == PointerButton::Primary {
            self.press.add(position, self.time);
        }
        let path = self.target();
        self.dismiss_tooltip();
        self.close_popups_outside(&path);
        if self.drags_bar() {
            return;
        }
        if button == PointerButton::Primary {
            // An element that captured the pointer gets everything.
            if self.pointer.captured.is_none() && self.press_bar(position) {
                return;
            }
            for &e in &path {
                self.tree.set_flag(e, flag::PRESSED, true);
            }
            self.pointer.pressed.clone_from(&path);
            self.pointer.link = self.link_below();
            self.pointer.tried_drag = false;
        }
        let enabled = self.enabled(&path).to_vec();
        self.pointer.held.push((button, enabled));
        let event = self.pointer_event(position, Some(button));
        let state = EventState::new(Data::Pointer(Cell::new(event)));
        if button == PointerButton::Primary && self.target_composes() {
            self.accept_composition(&path);
        }
        self.dispatch(&path, On::Down, &state);
        // On a Mac, this is the second button of a mouse with one.
        let held = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        let is_second = match button {
            PointerButton::Primary => has_mac_keys() && self.modifiers == held,
            PointerButton::Secondary => true,
            _ => false,
        };
        if is_second
            && !state.prevented.get()
            && self.open_context_menu(&path, Some(position))
            && button == PointerButton::Primary
        {
            for e in std::mem::take(&mut self.pointer.pressed) {
                self.tree.set_flag(e, flag::PRESSED, false);
            }
            return;
        }
        if button == PointerButton::Primary && (state.prevented.get() || self.has_captured()) {
            self.end_text_selection();
        }
        if button == PointerButton::Primary && !state.prevented.get() {
            self.focus_by_pointer(&path);
            if let Some((e, link)) = self.pointer.link
                && self.focused() == Some(e)
            {
                self.focus_link(e, Some(link));
            }
            if !self.has_captured() {
                self.press_text(&path, position);
            }
            // The focus can stay where it was, as for a press on the background of a dialog.
            if let Some(e) = self.focused().filter(|e| path.iter().any(|p| p.0 == *e)) {
                self.press_input(e, position);
            }
        }
    }
    /// A button was released at the last position.
    pub fn pointer_released(&mut self, button: PointerButton) {
        #[cfg(feature = "devtools")]
        self.note_input();
        let Some(position) = self.pointer.position else {
            return self.pointer_cancelled(button);
        };
        if button == PointerButton::Primary && self.release_bar() {
            return;
        }
        if button == PointerButton::Primary && self.is_drag_source() {
            self.drop_drag();
            return;
        }
        let path = self.target();
        let event = self.pointer_event(position, Some(button));
        self.pointer.held.retain(|held| held.0 != button);
        let data = Data::Pointer(Cell::new(event));
        let state = match self.pointer.captured {
            // It asked for all events until now.
            Some(_) => EventState::ending(data),
            None => EventState::new(data),
        };
        self.dispatch(&path, On::Up, &state);
        self.release_capture(button);
        if button != PointerButton::Primary {
            return;
        }
        let link = self.pointer.link.take();
        self.pointer.selecting = None;
        let pressed = std::mem::take(&mut self.pointer.pressed);
        for &e in &pressed {
            self.tree.set_flag(e, flag::PRESSED, false);
        }
        let was_moved = (0..2).any(|a| (position[a] - self.pointer.pressed_at[a]).abs() > 4.);
        if self.drop_text() && was_moved {
            return;
        }
        if let Some((e, link)) = link.filter(|_| link == self.link_below()) {
            return self.open_link(e, link);
        }
        // A click belongs to the elements that contain both ends of it.
        let hovered = &self.pointer.hovered;
        let common = pressed.iter().position(|e| hovered.contains(e));
        if let Some(at) = common {
            let event = EventState::new(Data::Pointer(Cell::new(event)));
            if !self.dispatch(&pressed[at..], On::Click, &event) {
                self.choose_clicked(&pressed[at..], self.modifiers);
            }
            let clicked = std::mem::replace(&mut self.pointer.clicked, pressed[at..].to_vec());
            // Two rows beside each other can each have got one of the clicks.
            let both = pressed.iter().position(|e| clicked.contains(e));
            if self.press.count == 2
                && let Some(both) = both
            {
                let event = EventState::new(Data::None);
                self.dispatch(&pressed[both.max(at)..], On::DoubleClick, &event);
            }
        }
    }
    /// Ends a capture that belongs to a button, and returns its element.
    fn release_capture(&mut self, button: PointerButton) -> Option<Named> {
        if self.pointer.captured_by.is_some_and(|by| by != button) {
            return None;
        }
        self.pointer.captured_by = None;
        self.pointer.captured.take()
    }
    /// After an area scrolled below the pointer, what it holds is somewhere else.
    pub(crate) fn follow_scroll(&mut self) {
        match self.has_drag_above() {
            true => self.aim_again(),
            false => {
                if let Some(position) = self.pointer.position {
                    self.drag_text(position);
                }
            }
        }
    }
    /// Whether an element captured the pointer. A finger then does not scroll.
    fn has_captured(&self) -> bool {
        self.pointer.captured.is_some()
    }
    /// The same for the page.
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    pub(crate) fn is_captured(&self) -> bool {
        self.pointer.captured.is_some()
    }
    /// A button counts as released although it can still be down, because the window lost the focus
    /// or the pointer. The elements that got its press get the release, but no click.
    pub fn pointer_cancelled(&mut self, button: PointerButton) {
        if button == PointerButton::Primary {
            self.release_bar();
            for e in std::mem::take(&mut self.pointer.pressed) {
                self.tree.set_flag(e, flag::PRESSED, false);
            }
        }
        self.pointer.link = None;
        if button == PointerButton::Primary {
            self.pointer.selecting = None;
            self.drop_text();
            if self.is_drag_source() {
                self.cancel_drag();
            }
        }
        let captured = self.release_capture(button);
        let held = &mut self.pointer.held;
        let Some(at) = held.iter().position(|held| held.0 == button) else {
            return;
        };
        let mut path = held.remove(at).1;
        if let Some((e, birth)) = captured
            && self.tree.is_live(e, birth)
            && !path.contains(&(e, birth))
        {
            path = self.tree.path(e);
        }
        self.release(&path, button);
    }
    /// The window or a moving subtree lost a press before the button came up.
    pub(crate) fn release(&mut self, path: &[Named], button: PointerButton) {
        let position = self.pointer.position.unwrap_or(self.pointer.pressed_at);
        let mut event = self.pointer_event(position, Some(button));
        event.is_cancelled = true;
        let state = EventState::ending(Data::Pointer(Cell::new(event)));
        self.dispatch(path, On::Up, &state);
    }
    fn pointer_event(&self, position: [f32; 2], button: Option<PointerButton>) -> PointerEvent {
        PointerEvent {
            modifiers: self.modifiers,
            ..PointerEvent::new(position, button)
        }
    }
}
