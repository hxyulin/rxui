//! What the inspector asks of the windows of the application, and its marks in their content.
//!
//! The inspector is a view in a window of its own. That window belongs to the tools: the command
//! does not list it, nothing in it is recorded, and it does not keep the application alive.
use super::{
    actions::{self, Access},
    inspect::{self, Details, Inspection, Rect},
};
use crate::{
    Color, Entity, Key, KeyEvent, PointerButton, View, Window, WindowHandle, WindowId,
    WindowOptions,
    app::{self, Opening},
    scene::{Instance, Kind as Shape},
    trace,
    tree::Room,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

/// Time between two looks at an application that draws all the time.
const PAUSE: Duration = Duration::from_millis(100);

/// The inspector, as the hosts see it.
pub trait Tool {
    /// The user pressed the keys for it in a window.
    fn toggle(&self, window: WindowId);
    /// The other window for keyboard navigation between a tool and its subject.
    fn other_window(&self, _source: &WindowHandle) -> Option<WindowHandle> {
        None
    }
    /// The application drew something, or [`look_again`] asked. Only while it is [watched](watch).
    fn refresh(&self, desk: &mut Desk<'_>);
}
thread_local! {
    static TOOL: RefCell<Option<Rc<dyn Tool>>> = const { RefCell::new(None) };
    static IS_WATCHED: Cell<bool> = const { Cell::new(false) };
    static IS_ASKED: Cell<bool> = const { Cell::new(false) };
    /// The number of the last frame that the tool saw, and when.
    static SEEN: Cell<(u64, Option<Instant>)> = const { Cell::new((0, None)) };
    static TOGGLED: Cell<Option<WindowId>> = const { Cell::new(None) };
}
/// Sets the inspector of this thread. From now on, changes are recorded.
pub fn install(tool: Rc<dyn Tool>) {
    trace::turn_on();
    TOOL.set(Some(tool));
}
/// Keeps the tree and sources discoverable while the inspector is closed.
pub fn install_on_demand(tool: Rc<dyn Tool>) {
    trace::on_demand();
    trace::watching(IS_WATCHED.get());
    TOOL.set(Some(tool));
}
/// Opens a window for the inspector.
pub fn open<V: View>(options: WindowOptions, view: &Entity<V>) -> WindowHandle {
    let mut opening = Opening::new(options, view);
    opening.is_tool = true;
    let handle = opening.handle();
    app::request(app::Request::Open(Box::new(opening)));
    handle
}
/// Runs `f` as a listener of a window, so that an [`ElementRef`](crate::ElementRef) means the element
/// there.
pub fn inside<R>(window: &WindowHandle, f: impl FnOnce() -> R) -> R {
    window.inside(f)
}
/// Runs something that the inspector does not show, such as making its own values.
pub fn quietly<R>(f: impl FnOnce() -> R) -> R {
    trace::quietly(f)
}
/// Whether [`Tool::refresh`] runs.
pub fn watch(is_watched: bool) {
    IS_WATCHED.set(is_watched);
    trace::watching(is_watched);
    look_again();
}
/// Runs [`Tool::refresh`] soon, also if the application draws nothing.
pub fn look_again() {
    // A host looks at this before it sleeps.
    IS_ASKED.set(true);
}
/// When [`serve`] has something to do, if no event comes before.
pub(crate) fn wakes_at() -> Option<Instant> {
    if TOGGLED.get().is_some() {
        return Some(Instant::now());
    }
    if !IS_WATCHED.get() {
        return None;
    }
    let (number, at) = SEEN.get();
    if IS_ASKED.get() {
        return Some(Instant::now());
    }
    let is_new = trace::last_number() != number;
    is_new.then(|| at.map_or_else(Instant::now, |at| at + PAUSE))
}
/// Lets the inspector look at the windows, if there is something new. `is_test` leaves out the
/// pause. Returns whether it did.
pub(crate) fn serve(access: &mut dyn Access, is_test: bool) -> bool {
    let Some(tool) = TOOL.with_borrow(Clone::clone) else {
        return false;
    };
    if let Some(window) = TOGGLED.take() {
        quietly(|| tool.toggle(window));
        // The window opens or closes in the next turn.
        look_again();
        return true;
    }
    if !wakes_at().is_some_and(|at| is_test || at <= Instant::now()) {
        return false;
    }
    IS_ASKED.set(false);
    SEEN.set((trace::last_number(), Some(Instant::now())));
    quietly(|| tool.refresh(&mut Desk { access }));
    true
}

/// A window of the application.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub id: WindowId,
    pub title: String,
    pub is_active: bool,
}
/// A frame for the list of the inspector. Times are in milliseconds.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameInfo {
    pub number: u64,
    pub evaluation: f32,
    pub layout: f32,
    pub preparation: f32,
    pub painting: f32,
    /// Refreshes of the display that it missed.
    pub dropped: u32,
    pub counts: crate::embed::FrameCounts,
    /// What asked for it, such as `voltage.set at link.rs:88`.
    pub causes: Vec<String>,
    /// The elements that differ, with what changed.
    pub effects: Vec<(u32, String)>,
    /// Effects that are not in the list.
    pub more_effects: u32,
}
impl FrameInfo {
    pub fn total(&self) -> f32 {
        self.evaluation + self.layout + self.preparation + self.painting
    }
}
/// What the user points at while an element is picked.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pointed {
    pub element: Option<u32>,
    /// The user clicked, or gave up with Escape.
    pub is_over: bool,
}
/// The windows of the application, for one look at them.
pub struct Desk<'a> {
    access: &'a mut dyn Access,
}
impl std::fmt::Debug for Desk<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Desk")
    }
}
impl Desk<'_> {
    pub fn windows(&mut self) -> Vec<Listed> {
        let ids = actions::ids(self.access);
        let windows = ids.into_iter().filter_map(|id| {
            let window = self.access.contents().get(id)?;
            Some(Listed {
                id,
                title: window.title_text.clone(),
                is_active: window.known().has_focus,
            })
        });
        windows.collect()
    }
    /// A handle for the window that an inspector follows.
    pub fn handle(&mut self, window: WindowId) -> Option<WindowHandle> {
        Some(self.access.contents().get(window)?.handle())
    }
    /// Visits all elements of a window.
    pub fn inspect(&mut self, window: WindowId) -> Option<Inspection> {
        Some(self.access.contents().get(window)?.inspect())
    }
    pub fn details(&mut self, window: WindowId, element: u32) -> Option<Details> {
        self.access.contents().get(window)?.details(element)
    }
    /// The frames of a window from a number on, the oldest first.
    pub fn frames(&mut self, window: WindowId, since: u64) -> Vec<FrameInfo> {
        let ms = |time: Duration| time.as_secs_f32() * 1e3;
        let frames = trace::frames_since(window, since).0;
        let frames = frames.iter().map(|frame| FrameInfo {
            number: frame.number,
            evaluation: ms(frame.times.evaluation),
            layout: ms(frame.times.layout),
            preparation: ms(frame.times.preparation),
            painting: ms(frame.times.painting),
            dropped: frame.dropped,
            counts: frame.counts,
            causes: (inspect::causes(frame).into_iter())
                .chain(frame.reasons.iter().map(|reason| (*reason).to_owned()))
                .collect(),
            effects: (frame.effects.iter())
                .map(|effect| (effect.element, inspect::effect(effect)))
                .collect(),
            more_effects: frame.more_effects,
        });
        frames.collect()
    }
    /// Time between two frames of the display.
    pub fn interval(&mut self, window: WindowId) -> Duration {
        self.access.interval(window)
    }
    /// Marks an element in the content of its window, or none.
    pub fn mark(&mut self, window: WindowId, element: Option<u32>) {
        if let Some(window) = self.access.contents().get(window)
            && window.tools.marked != element
        {
            window.tools.marked = element;
            window.tools.is_stale = true;
            trace::asks_frame(window.identity);
        }
    }
    /// Lets the next click in a window choose an element. The application does not get it.
    pub fn pick(&mut self, window: WindowId, is_on: bool) {
        if let Some(window) = self.access.contents().get(window) {
            window.tools.pick = is_on.then(Pointed::default);
        }
    }
    /// What the user points at since [`Self::pick`].
    pub fn pointed(&mut self, window: WindowId) -> Option<Pointed> {
        self.access.contents().get(window)?.tools.pick
    }
}

/// What the tools keep for a window.
#[derive(Debug, Default)]
pub(crate) struct Tools {
    /// The birth number of an element.
    marked: Option<u32>,
    /// What the scene has for it. The next frame looks whether it moved.
    shapes: Vec<Instance>,
    /// The scene has other marks than it should.
    pub is_stale: bool,
    pick: Option<Pointed>,
}
/// Four sides of a frame between two rectangles.
fn frame(outer: Rect, [left, top, right, bottom]: [f32; 4]) -> [Rect; 4] {
    let [x, y, w, h] = outer;
    let inner = h - top - bottom;
    [
        [x, y, w, top],
        [x, y + h - bottom, w, bottom],
        [x, y + top, left, inner],
        [x + w - right, y + top, right, inner],
    ]
}
const CONTENT: Color = Color::rgba(60, 130, 246, 50);
const OUTLINE: Color = Color::rgb(60, 130, 246);
const PADDING: Color = Color::rgba(60, 190, 100, 90);
const MARGIN: Color = Color::rgba(245, 150, 40, 90);
/// Instances of a mark.
const MARKS: usize = 10;

impl Window {
    /// Whether the keys open the inspector, instead of what the application does with them.
    pub(crate) fn tool_key(&mut self, event: KeyEvent) -> bool {
        self.note_input();
        if event.key == Key::Escape && self.tools.pick.is_some_and(|pick| !pick.is_over) {
            self.point(|pick| (pick.element, pick.is_over) = (None, true));
            return true;
        }
        let is_toggle = event == Key::Char('i').with_command().with_shift();
        if !is_toggle || !TOOL.with_borrow(Option::is_some) {
            return false;
        }
        // The host looks at this after the event.
        TOGGLED.set(Some(self.identity));
        true
    }
    /// The application, menus and popups had the key first, including dock navigation.
    pub(crate) fn focus_peer(&self, event: KeyEvent) -> bool {
        if event.modifiers != Default::default()
            || !(event.key == Key::F(6) || self.is_tool && event.key == Key::Escape)
        {
            return false;
        }
        let peer = TOOL.with_borrow(|tool| tool.as_ref()?.other_window(&self.handle()));
        let Some(peer) = peer.filter(WindowHandle::is_open) else {
            return false;
        };
        if !event.is_repeat {
            peer.focus();
        }
        true
    }
    /// Takes the pointer while an element is picked. Returns whether the application gets nothing.
    pub(crate) fn tool_pointer(&mut self, at: [f32; 2], pressed: Option<PointerButton>) -> bool {
        if pressed.is_some() {
            self.note_input();
        }
        if self.tools.pick.is_none_or(|pick| pick.is_over) {
            return false;
        }
        let element = self.tree.hit_any(at);
        let element = element.map(|e| self.tree.heads[e as usize].birth);
        self.point(|pick| {
            pick.element = element;
            pick.is_over = pressed.is_some();
        });
        true
    }
    /// The user did something in the window of the inspector, such as choosing a row.
    pub(crate) fn note_input(&self) {
        if self.is_tool {
            look_again();
        }
    }
    fn point(&mut self, f: impl FnOnce(&mut Pointed)) {
        if let Some(pick) = &mut self.tools.pick {
            let before = *pick;
            f(pick);
            if *pick != before {
                look_again();
            }
        }
    }
    /// Draws the mark after everything else. The frame has counted its own work before.
    pub(crate) fn draw_mark(&mut self) {
        self.tools.is_stale = false;
        let e = self.tools.marked.and_then(|id| self.place_of(id));
        let Some(e) = e else {
            self.tools.shapes.clear();
            return;
        };
        let style = self.tree.style(e);
        let (padding, margin) = (style.layout.padding, style.layout.margin);
        let borders = style.look.borders;
        let rect @ [x, y, w, h] = self.tree.window_rect(e);
        let [left, top, right, bottom] = [0, 1, 2, 3].map(|i| padding[i] + borders[i]);
        let around = [
            x - margin[0],
            y - margin[1],
            w + margin[0] + margin[2],
            h + margin[1] + margin[3],
        ];
        let boxed = |rect: Rect, color| Instance {
            rect,
            color,
            space_kind: Instance::pack(0, Shape::Box),
            ..Instance::default()
        };
        let mut shapes = Vec::with_capacity(MARKS);
        shapes.extend(frame(around, margin).map(|side| boxed(side, MARGIN)));
        let edges = [left, top, right, bottom];
        shapes.extend(frame(rect, edges).map(|side| boxed(side, PADDING)));
        let inner = [x + left, y + top, w - left - right, h - top - bottom];
        shapes.push(boxed(inner, CONTENT));
        shapes.push(Instance {
            border: 1.,
            border_color: OUTLINE,
            ..boxed(rect, Color::NONE)
        });
        for shape in &mut shapes {
            // One with a negative side has no place for its content.
            shape.rect = shape.rect.map(|v| if v.is_finite() { v } else { 0. });
            shape.rect[2] = shape.rect[2].max(0.);
            shape.rect[3] = shape.rect[3].max(0.);
        }
        let scene = &mut self.tree.scene;
        let has_room = scene.mark_room.is_some();
        let room = *scene.mark_room.get_or_insert(Room {
            at: scene.end,
            len: MARKS as u32,
            capacity: MARKS as u32,
        });
        if !has_room {
            scene.end += room.capacity;
        }
        if !has_room || shapes != self.tools.shapes {
            scene.write(room, &shapes);
            self.tools.shapes = shapes;
        }
        self.show_mark(room.at..room.at + room.len);
    }
}
