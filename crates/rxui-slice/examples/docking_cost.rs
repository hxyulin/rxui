//! Measures a dock without a GPU: `cargo run --release -p rxui-slice --example docking_cost`.
//!
//! The numbers are thousands of CPU instructions, the median of many steps. As in `core_cost`,
//! a stand-in for text looks up glyphs of a fixed width, so shaping, the backend and the GPU
//! driver are not included.
#![allow(unsafe_code, reason = "counts the memory of this program")]
#[path = "shared/usage.rs"]
mod usage;

use rxui_slice::{
    Entity, Key, PointerButton, TestUi, Ui, Value, View,
    controls::*,
    embed::FrameCounts,
    render::{
        scene::{GlyphUpload, Kind},
        text::{Fit, FontStyle, Glyph, TextEngine},
    },
};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicIsize, Ordering::Relaxed},
};

struct Counting;
static LIVE: AtomicIsize = AtomicIsize::new(0);
// SAFETY: every call goes to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size() as isize, Relaxed);
        // SAFETY: the caller upholds the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size() as isize, Relaxed);
        // SAFETY: `at` comes from `alloc` above with the same layout.
        unsafe { System.dealloc(at, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Glyphs of a fixed width without a font.
struct Fixed;
impl TextEngine for Fixed {
    fn measure(&mut self, text: &str, style: &FontStyle, _: Fit) -> [f32; 2] {
        [text.len() as f32 * style.size * 0.5, style.line_height]
    }
    fn glyphs(
        &mut self,
        text: &str,
        style: &FontStyle,
        _: Fit,
        _: f32,
        out: &mut Vec<Glyph>,
    ) -> [f32; 2] {
        let width = style.size * 0.5;
        out.extend(text.bytes().enumerate().map(|(i, c)| Glyph {
            rect: [i as f32 * width, 0., width, style.size],
            texels: [f32::from(c) * 16., 0., 8., 14.],
            kind: Kind::Glyph,
        }));
        [text.len() as f32 * width, style.line_height]
    }
    fn texture_size(&self) -> u32 {
        1024
    }
    fn take_uploads(&mut self) -> Vec<GlyphUpload> {
        Vec::new()
    }
    fn upload_again(&mut self) {}
    fn generation(&self) -> u32 {
        0
    }
}

/// Rows of labels.
struct Labels {
    cells: Vec<Value<String>>,
    in_row: usize,
}
impl View for Labels {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().gap(5.).show(|ui| {
            for row in self.cells.chunks(self.in_row) {
                ui.row().gap(2.).show(|ui| {
                    for cell in row {
                        ui.label(cell).width(52.).height(20.);
                    }
                });
            }
        });
    }
}
const SIZE: [f32; 2] = [1100., 700.];
fn text(n: usize) -> String {
    format!("{}.{:02}", n * 7919 % 1000, n % 100)
}

struct Shell(DockState);
impl View for Shell {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.add(dock(&self.0));
    }
}
struct Desk {
    windows: TestUi<Shell, Fixed>,
    dock: DockState,
    cells: Vec<Vec<Value<String>>>,
}
impl Desk {
    /// Panels `p0`, `p1` and so on.
    fn new(panels: usize, labels: usize, in_row: usize, layout: DockLayout) -> Self {
        let dock = DockState::new(layout);
        let cells: Vec<Vec<_>> = (0..panels)
            .map(|p| (0..labels).map(|i| Value::new(text(p + i))).collect())
            .collect();
        for (p, cells) in cells.iter().enumerate() {
            let cells = cells.clone();
            let view = Entity::new(Labels { cells, in_row });
            dock.add(format!("p{p}"), DockPanel::new(format!("P{p}"), &view));
        }
        let shell = Entity::new(Shell(dock.clone()));
        let mut desk = Self {
            windows: TestUi::with_engine(&shell, SIZE, Fixed),
            dock,
            cells,
        };
        desk.frames();
        desk
    }
    /// Draws all windows that need it. Returns what the frames did, in the order of the windows.
    fn frames(&mut self) -> Vec<FrameCounts> {
        let mut all = Vec::new();
        let ids = self.windows.windows();
        for _ in 0..3 {
            for &id in &ids {
                self.windows.switch_to(id);
                if self.windows.window().needs_frame() {
                    all.push(self.windows.frame());
                }
            }
        }
        all
    }
    /// Prints the median of a step.
    fn measure(&mut self, name: &str, steps: usize, mut step: impl FnMut(&mut Self, usize)) {
        let mut spent = Vec::new();
        let mut last = Vec::new();
        for i in 0..steps + 4 {
            let before = usage::instructions();
            step(self, i);
            let counts = self.frames();
            // The first steps build and reserve.
            if i >= 4 {
                spent.push(usage::instructions() - before);
                last = counts;
            }
        }
        spent.sort_unstable();
        println!("{name:<48}{:>9.1}", spent[steps / 2] as f64 / 1e3);
        for counts in last {
            println!("    {counts:?}");
        }
    }
}

/// `count` panels beside each other, from number `first` on.
fn beside(first: usize, count: usize) -> DockNode {
    let one = DockNode::tabs([format!("p{first}")]);
    match count {
        1 => one,
        _ => DockNode::row(
            SplitPosition::Fraction(1. / count as f32),
            one,
            beside(first + 1, count - 1),
        ),
    }
}
/// The main area, and a window as large as it.
fn with_window(main: DockNode, other: DockNode) -> DockLayout {
    let window = DockWindow {
        node: other,
        size: SIZE,
        position: None,
    };
    DockLayout {
        main,
        windows: vec![window],
        closed: Vec::new(),
    }
}

fn main() {
    println!("Thousands of instructions, medians\n");
    let both = || DockLayout::from(DockNode::tabs(["p0", "p1"]));
    for labels in [40, 400] {
        let mut desk = Desk::new(2, labels, 20, both());
        desk.measure(
            &format!("switch between tabs of {labels} labels"),
            201,
            |d, i| {
                d.dock.open(["p0", "p1"][i % 2]);
            },
        );
    }
    // The bare change, then the same with followers in a hidden tab. A label of the window
    // around it changes too, so that there is a frame.
    let mut desk = Desk::new(2, 400, 20, both());
    desk.measure("change one label that is visible", 401, |d, i| {
        d.cells[0][i % 400].set(text(i + 5));
    });
    desk.dock.open("p1");
    desk.frames();
    desk.measure("change one label in a hidden tab", 401, |d, i| {
        d.cells[0][i % 400].set(text(i + 5));
    });
    let alone: Vec<_> = (0..400).map(|i| Value::new(text(i))).collect();
    desk.measure("change one value without followers", 401, |_, i| {
        alone[i % 400].set(text(i + 5));
    });
    desk.measure("change one label, with a hidden change", 401, |d, i| {
        d.cells[0][i % 400].set(text(i + 5));
        d.cells[1][i % 400].set(text(i + 6));
    });
    desk.measure("change all labels in a hidden tab", 41, |d, i| {
        for cell in &d.cells[0] {
            cell.set(text(i + 5));
        }
    });

    for labels in [40, 400] {
        let split = DockNode::row(
            SplitPosition::Fraction(0.5),
            DockNode::tabs(["p0", "p1"]),
            DockNode::tabs(["p2"]),
        );
        let layout = with_window(split, DockNode::tabs(["p3"]));
        let mut desk = Desk::new(4, labels, 10, layout);
        let name = format!("move {labels} labels to other tabs");
        desk.measure(&name, 201, |d, i| {
            d.dock
                .move_panel("p0", DockTarget::Tab(["p2", "p1"][i % 2], 0));
        });
        let name = format!("move {labels} labels to another window");
        desk.measure(&name, 201, |d, i| {
            d.dock
                .move_panel("p0", DockTarget::Tab(["p3", "p1"][i % 2], 0));
        });
        let name = format!("build and end a window with {labels} labels");
        desk.measure(&name, 41, |d, i| {
            let cells = d.cells[0].clone();
            let view = Entity::new(Labels { cells, in_row: 10 });
            let id = d.windows.open(&view, SIZE);
            d.windows.close(id);
            let _ = i;
        });
    }

    let mut desk = Desk::new(10, 40, 4, beside(0, 10).into());
    // The first bar, at a tenth of the width. All panels right of it get another place and size.
    let window = desk.windows.window();
    window.pointer_moved([110., 300.]);
    window.pointer_pressed(PointerButton::Primary);
    desk.measure("splitter step, ten panels of 40 labels", 201, |d, i| {
        let window = d.windows.window();
        window.pointer_moved([110. + (i % 40) as f32, 300.]);
    });
    let window = desk.windows.window();
    window.pointer_released(PointerButton::Primary);
    window.key_pressed(Key::Escape);

    memory();
}

/// The memory of hidden panels, and what is left after many moves.
fn memory() {
    println!();
    let labels = 400;
    let mut desk = Desk::new(2, labels, 20, DockNode::tabs(["p0", "p1"]).into());
    let one = LIVE.load(Relaxed);
    desk.dock.open("p1");
    desk.frames();
    let two = LIVE.load(Relaxed);
    println!(
        "bytes of a hidden panel, per label {:>22}",
        (two - one) / labels as isize
    );

    let mut desk = Desk::new(
        4,
        labels,
        20,
        with_window(DockNode::tabs(["p0", "p1"]), DockNode::tabs(["p2", "p3"])),
    );
    let mut live = Vec::new();
    for round in 0..=2000 {
        for (panel, home) in [("p0", "p1"), ("p2", "p3")] {
            desk.dock.move_panel(
                panel,
                DockTarget::Tab(["p3", "p1"][usize::from(home == "p3")], 0),
            );
            desk.frames();
            desk.dock.move_panel(panel, DockTarget::Tab(home, 0));
            desk.frames();
        }
        for name in ["p1", "p0", "p3", "p2"] {
            desk.dock.open(name);
            desk.frames();
        }
        // The windows that those want in front.
        desk.windows.settle();
        if [0, 1, 10, 100, 1000, 2000].contains(&round) {
            live.push(format!("{round}: {}", LIVE.load(Relaxed) / 1024));
        }
    }
    println!("KiB in use after rounds of moves   {}", live.join(", "));
}
