//! Tests of the core with a fake text engine and a fake backend.
pub(crate) use crate::test_ui::FixedText as FakeText;
use crate::{
    Entity, FrameCounts, View, Window,
    scene::{Color, Draw, Frame, Instance, Kind as Shape, Space},
    tree::{Kind, NONE},
};
use std::cell::RefCell;

#[cfg(feature = "accessibility")]
mod access;
mod animation;
mod app;
mod areas;
mod boxes;
mod buttons;
mod canvas;
mod cases;
mod choosing;
mod commands;
#[path = "../../rxui/tools/shared/controls.rs"]
mod controls;
#[path = "../../rxui/tools/shared/dashboard.rs"]
mod dashboard;
mod depth;
mod dialogs;
mod disabled;
mod docking;
mod drag;
mod edits;
mod hazards;
mod heights;
mod icons;
mod idle;
mod images;
mod input;
mod kept;
mod keys;
mod layout;
mod library;
mod lists;
mod look;
mod names;
mod overlays;
mod page;
mod places;
mod popups;
mod random;
mod ranges;
mod reactions;
#[cfg(feature = "hot-reload")]
mod reload;
mod reuse;
mod scrolling;
mod select;
mod setup;
mod sources;
mod spaces;
mod spans;
mod targets;
mod tasks;
mod tooltips;
mod traps;
mod undo;
mod updates;
mod variants;
#[cfg(debug_assertions)]
mod warnings;

/// Keeps what a backend keeps, and checks each frame.
#[derive(Default)]
pub(crate) struct Screen {
    buffer: Vec<Instance>,
    spaces: Vec<Space>,
    colors: Vec<[f32; 4]>,
    draws: Vec<Draw>,
}
/// Garbage in a table that grows.
const UNKNOWN: Space = Space {
    offset: [999.; 2],
    scale: 9.,
    opacity: 9.,
    clip: [0.; 4],
};
/// The kind of the first video in [`Shown`].
pub(crate) const VIDEO: u32 = 1000;
/// The kind of the first image of the program in [`Shown`].
pub(crate) const IMAGE: u32 = 1_000_000;
/// Something visible, in logical pixels of the window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shown {
    pub kind: u32,
    pub rect: [f32; 4],
    pub glyph: char,
    pub color: Color,
    pub opacity: f32,
}
impl Screen {
    pub fn draw(&mut self, frame: &Frame<'_>) {
        if self.buffer.len() < frame.instances as usize {
            // Garbage shows whether the core relies on a cleared buffer.
            let garbage = Instance {
                rect: [0., 0., 999., 999.],
                space_kind: Instance::pack(0, Shape::Box),
                ..Instance::default()
            };
            self.buffer.resize(frame.instances as usize, garbage);
        }
        let mut ranges = Vec::new();
        for write in frame.writes {
            let data = &frame.data[write.data.start as usize..write.data.end as usize];
            let at = write.at as usize;
            assert!(at + data.len() <= frame.instances as usize, "{write:?}");
            self.buffer[at..at + data.len()].copy_from_slice(data);
            ranges.push(at..at + data.len());
        }
        ranges.sort_by_key(|r| r.start);
        for pair in ranges.windows(2) {
            assert!(pair[0].end <= pair[1].start, "writes overlap: {pair:?}");
        }
        let mut end = 0;
        self.spaces.resize(frame.spaces.len(), UNKNOWN);
        for range in frame.changed_spaces {
            assert!(end <= range.start && !range.is_empty(), "{range:?}");
            end = range.end;
            let range = range.start as usize..range.end as usize;
            self.spaces[range.clone()].copy_from_slice(&frame.spaces[range]);
        }
        assert_eq!(self.spaces, frame.spaces, "the frame has all changes");
        if let Some(colors) = frame.colors {
            self.colors = colors.to_vec();
        }
        self.draws = frame.draws.to_vec();
    }
    /// Everything that is visible, from back to front.
    pub fn shown(&self) -> Vec<Shown> {
        let mut shown = Vec::new();
        for draw in &self.draws {
            let range = match draw {
                Draw::Instances(range) => range.clone(),
                Draw::Image {
                    instances: range, ..
                } => range.clone(),
                Draw::Video { video, rect, space } => {
                    let space = &self.spaces[*space as usize];
                    let [x, y] = [0, 1].map(|a| space.offset[a] + rect[a] * space.scale);
                    let [w, h] = [rect[2] * space.scale, rect[3] * space.scale];
                    let [left, top, right, bottom] = space.clip;
                    let is_empty = left >= right || top >= bottom;
                    if !is_empty && x < right && y < bottom && x + w > left && y + h > top {
                        shown.push(Shown {
                            kind: VIDEO + video.0,
                            rect: [x, y, w, h].map(|v| (v * 64.).round() / 64.),
                            glyph: '▷',
                            color: Color::NONE,
                            opacity: space.opacity,
                        });
                    }
                    continue;
                }
            };
            for i in &self.buffer[range.start as usize..range.end as usize] {
                let kind = i.space_kind >> 24;
                let space = &self.spaces[(i.space_kind & 0xff_ffff) as usize];
                let [x, y] = [0, 1].map(|a| space.offset[a] + i.rect[a] * space.scale);
                let [w, h] = [i.rect[2] * space.scale, i.rect[3] * space.scale];
                let [left, top, right, bottom] = space.clip;
                // A clip without room hides everything, also what is at its edge.
                let is_empty = left >= right || top >= bottom;
                let outside =
                    is_empty || x >= right || y >= bottom || x + w <= left || y + h <= top;
                if kind == Shape::Empty as u32 || outside {
                    continue;
                }
                let kind = match draw {
                    Draw::Image { image, .. } => IMAGE + image.id() as u32,
                    _ => kind,
                };
                shown.push(Shown {
                    kind,
                    rect: [x, y, w, h].map(|v| (v * 64.).round() / 64.),
                    glyph: match kind == Shape::Glyph as u32 {
                        true => char::from_u32(i.shape[0] as u32).unwrap(),
                        false => '□',
                    },
                    color: i.color,
                    opacity: space.opacity,
                });
            }
        }
        shown
    }
    /// The visible glyphs in the order of drawing, with a space where a line or gap is.
    pub fn text(&self) -> String {
        let mut text = String::new();
        let mut last: Option<[f32; 4]> = None;
        for s in self
            .shown()
            .iter()
            .filter(|s| s.kind == Shape::Glyph as u32)
        {
            if last.is_some_and(|l| (l[0] + l[2] - s.rect[0]).abs() > 0.1 || l[1] != s.rect[1]) {
                text.push(' ');
            }
            text.push(s.glyph);
            last = Some(s.rect);
        }
        text
    }
}

/// A window with its engine and screen.
pub(crate) struct Test<V> {
    pub view: Entity<V>,
    pub window: Window,
    pub engine: FakeText,
    pub screen: Screen,
    #[cfg(feature = "accessibility")]
    pub reader: Option<access::Reader>,
}
impl<V: View> Test<V> {
    pub fn new(view: V) -> Self {
        Self::of(&Entity::new(view), [400., 300.])
    }
    pub fn of(view: &Entity<V>, size: [f32; 2]) -> Self {
        let mut test = Self {
            view: view.clone(),
            window: Window::new(view, size, 1.),
            engine: FakeText::default(),
            screen: Screen::default(),
            #[cfg(feature = "accessibility")]
            reader: None,
        };
        test.frame();
        test
    }
    pub fn frame(&mut self) -> FrameCounts {
        let counts = self.window.frame(&mut self.engine);
        self.window.tree.check_scene();
        self.screen.draw(&self.window.scene());
        #[cfg(feature = "accessibility")]
        if let Some(reader) = &mut self.reader {
            reader.update(self.window.accessibility_update());
        }
        assert!(
            !self.window.needs_frame() || counts.values > 0,
            "a frame leaves nothing to do"
        );
        counts
    }
    /// What the backend has at a place of its buffer.
    pub fn screen_instance(&self, at: u32) -> Instance {
        self.screen.buffer[at as usize]
    }
    pub fn text(&mut self) -> String {
        self.frame();
        self.screen.text()
    }
    /// All elements but groups, parents before children.
    pub fn elements(&self) -> Vec<u32> {
        fn collect(w: &Window, e: u32, all: &mut Vec<u32>) {
            all.push(e);
            let mut child = w.tree.first_child(e);
            while child != NONE {
                collect(w, child, all);
                child = w.tree.next_child(child, e);
            }
        }
        let mut all = Vec::new();
        collect(&self.window, self.window.tree.root, &mut all);
        collect(&self.window, self.window.tree.layer, &mut all);
        all
    }
    pub fn find(&self, text: &str) -> u32 {
        self.elements()
            .into_iter()
            .find(|e| self.window.tree.texts[*e as usize].as_str() == text)
            .unwrap_or_else(|| panic!("no element shows {text:?}"))
    }
    /// Left, top, width and height in the window, without scrolling.
    pub fn rect(&self, e: u32) -> [f32; 4] {
        let tree = &self.window.tree;
        let size = tree.geometry[e as usize].size;
        let (mut x, mut y, mut at) = (0., 0., e);
        while at != NONE {
            x += tree.geometry[at as usize].place[0];
            y += tree.geometry[at as usize].place[1];
            at = tree.links[at as usize].parent;
        }
        [x, y, size[0], size[1]]
    }
    pub fn kind(&self, kind: Kind) -> u32 {
        let mut all = self.elements().into_iter().skip(1);
        all.find(|e| self.window.tree.heads[*e as usize].kind == kind)
            .expect("there is such an element")
    }
    pub fn click(&mut self, text: &str) {
        let [x, y, w, h] = self.rect(self.find(text));
        self.window.pointer_moved([x + w / 2., y + h / 2.]);
        self.window.pointer_pressed(crate::PointerButton::Primary);
        self.window.pointer_released(crate::PointerButton::Primary);
    }
    /// Compares the screen with a new window of the same view. Its pointer is nowhere, so scroll
    /// bars do not count.
    pub fn compare_with_new(&self, what: &str) {
        let size = self.window.tree.scene.size;
        let new = Self::of(&self.view, size);
        let shown = |screen: &Screen| {
            let mut all = screen.shown();
            all.retain(|s| s.color != crate::theme::SCROLL_BAR);
            all
        };
        assert_eq!(shown(&self.screen), shown(&new.screen), "{what}");
        assert_eq!(self.screen.colors, new.screen.colors, "{what}");
    }
}

thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}
struct Capture;
impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }
    fn log(&self, record: &log::Record<'_>) {
        LOG.with_borrow_mut(|l| l.push(record.args().to_string()));
    }
    fn flush(&self) {}
}
/// Returns and clears what this thread logged. The first call starts it.
pub(crate) fn logged() -> Vec<String> {
    // Another test may have set the same logger already.
    let _ = log::set_logger(&Capture);
    log::set_max_level(log::LevelFilter::Warn);
    LOG.take()
}
