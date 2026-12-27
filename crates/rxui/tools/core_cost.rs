//! Measures the core without a GPU: `cargo run --release -p rxui --example core_cost`.
//!
//! The numbers are thousands of CPU instructions per frame, the median of all frames. They
//! contain setting the values, bindings, layout and writing the scene, with a stand-in for text
//! that only looks up glyphs of a fixed width. Shaping, the backend and the GPU driver are
//! not included.
#![allow(unsafe_code, reason = "counts instructions and memory of this program")]
use rxui::{
    Entity, ListValue, Ui, Value, View,
    embed::{FrameCounts, Window},
    render::{
        scene::{GlyphUpload, Kind},
        text::{Fit, FontStyle, Glyph, TextEngine},
    },
};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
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

#[cfg(target_os = "macos")]
fn instructions() -> u64 {
    unsafe extern "C" {
        fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut u64) -> i32;
    }
    const RUSAGE_INFO_V4: i32 = 4;
    // The struct has 36 words. The first two are the UUID, and `ri_instructions` follows 29 others.
    let mut words = [0u64; 64];
    // SAFETY: the buffer is larger than `rusage_info_v4`, which has only integers.
    let failed = unsafe {
        proc_pid_rusage(
            std::process::id() as i32,
            RUSAGE_INFO_V4,
            words.as_mut_ptr(),
        )
    };
    assert_eq!(failed, 0, "the system counts instructions");
    words[31]
}
#[cfg(not(target_os = "macos"))]
fn instructions() -> u64 {
    panic!("this example counts instructions only on macOS");
}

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

/// Rows of 20 labels, as in the test of 0.2.
struct Grid {
    cells: Vec<Value<String>>,
    resize: bool,
}
impl View for Grid {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let many = self.cells.len() > 400;
        let height = if many {
            520. / (self.cells.len() as f32 / 20.)
        } else {
            20.
        };
        ui.column()
            .padding(10.)
            .gap(if many { 0.2 } else { 5. })
            .show(|ui| {
                for row in self.cells.chunks(20) {
                    ui.row().gap(2.).show(|ui| {
                        for cell in row {
                            let label = ui.label(cell);
                            if !self.resize {
                                label.width(52.).height(height);
                            }
                        }
                    });
                }
            });
    }
}
fn text(t: usize, i: usize, resize: bool) -> String {
    let n = (t * 401 + i * 7919) % 100_000;
    let more = if resize { (t + t / 400 + i) % 4 } else { 0 };
    format!("{}.{:02}{}", n / 100, n % 100, &"..."[..more])
}
fn median(mut all: Vec<u64>) -> f64 {
    all.sort_unstable();
    all[all.len() / 2] as f64 / 1e3
}
fn grid(count: usize, resize: bool, size: [f32; 2]) {
    let cells: Vec<_> = (0..count).map(|i| Value::new(text(0, i, resize))).collect();
    let view = Entity::new(Grid {
        cells: cells.clone(),
        resize,
    });
    let what = if resize { ", other size" } else { "" };
    let shown = format!("{} high", size[1]);
    if !resize {
        let runs = if count > 400 { 7 } else { 41 };
        let create = (0..runs).map(|_| {
            let before = instructions();
            let mut window = Window::new(&view, size, 1.);
            window.frame(&mut Fixed);
            let spent = instructions() - before;
            black_box(window);
            spent
        });
        println!(
            "{count:>6} {shown:>11}  create {:>30.0}",
            median(create.collect())
        );
    }
    let mut window = Window::new(&view, size, 1.);
    window.frame(&mut Fixed);
    for (name, changed) in [("one", 1), ("all", count)] {
        let frames = if changed > 400 { 41 } else { 401 };
        let mut spent = Vec::new();
        let mut last = FrameCounts::default();
        for t in 1..=frames {
            // The texts are made before the measurement.
            let new: Vec<_> = (0..changed)
                .map(|i| (i + t * changed) % count)
                .map(|i| (i, text(t, i, resize)))
                .collect();
            let before = instructions();
            for (i, text) in new {
                cells[i].set(text);
            }
            last = window.frame(&mut Fixed);
            black_box(window.scene());
            spent.push(instructions() - before);
        }
        println!(
            "{count:>6} {shown:>11}  {:<18}{:>18.1}   {last:?}",
            format!("{name}{what}"),
            median(spent)
        );
    }
}

struct Signal {
    name: String,
    voltage: Value<f64>,
}
struct Panel {
    signals: ListValue<Signal>,
    show: Value<bool>,
}
impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.when(
            |this| this.show.get(),
            |this, ui| {
                ui.scroll().fill().show(|ui| {
                    ui.each(&this.signals, |ui| {
                        ui.row().gap(8.).show(|ui| {
                            ui.text(|_, signal, out| out.push(&signal.name)).width(120.);
                            ui.text(|_, signal, out| {
                                out.number(signal.voltage.get(), 1)?;
                                out.push(" V")
                            })
                            .width(80.);
                            ui.button("Select")
                                .on_click(|this, _, _| this.show.set(false));
                        });
                    });
                });
            },
        );
    }
}
fn rows(count: usize) {
    let signals = ListValue::from_iter((0..count).map(|i| Signal {
        name: format!("signal.{i}.voltage"),
        voltage: Value::new(i as f64 * 0.37),
    }));
    let show = Value::new(false);
    let view = Entity::new(Panel {
        signals: signals.clone(),
        show: show.clone(),
    });
    let mut window = Window::new(&view, [600., 520.], 1.);
    window.frame(&mut Fixed);
    let live = LIVE.load(Relaxed);
    let before = instructions();
    show.set(true);
    window.frame(&mut Fixed);
    let create = (instructions() - before) as f64 / 1e3;
    // Buffers for writes are used again by each frame, so they do not belong to a row.
    let bytes = (LIVE.load(Relaxed) - live) as f64 / count as f64;
    println!("{count:>6} rows  create {create:>28.0}   {bytes:.0} bytes per row");
    let mut spent = Vec::new();
    let mut last = FrameCounts::default();
    for i in 0..401 {
        let row = signals.get_at(i * 7 % 12).expect("there are 12 rows");
        let before = instructions();
        row.voltage.set(i as f64 + 0.5);
        last = window.frame(&mut Fixed);
        spent.push(instructions() - before);
    }
    println!(
        "{count:>6} rows  one value {:>25.1}   {last:?}",
        median(spent)
    );
    let removal = (0..5).map(|_| {
        show.set(true);
        window.frame(&mut Fixed);
        let before = instructions();
        show.set(false);
        window.frame(&mut Fixed);
        instructions() - before
    });
    println!(
        "{count:>6} rows  remove {:>28.0}",
        median(removal.collect())
    );
}

/// The same work while assistive technology is active. Each number has the frame and the update.
#[cfg(feature = "accessibility")]
fn accessibility() {
    println!("\nwith assistive technology");
    let (one, all) = (1, 400);
    let cells: Vec<_> = (0..all).map(|i| Value::new(text(0, i, false))).collect();
    let view = Entity::new(Grid {
        cells: cells.clone(),
        resize: false,
    });
    let create = (0..41).map(|_| {
        let mut window = Window::new(&view, [1100., 520.], 1.);
        window.frame(&mut Fixed);
        let before = instructions();
        black_box(window.start_accessibility("test"));
        instructions() - before
    });
    println!("{all:>6} labels  start {:>29.1}", median(create.collect()));
    let mut window = Window::new(&view, [1100., 520.], 1.);
    window.frame(&mut Fixed);
    window.start_accessibility("test");
    for changed in [one, all] {
        let (mut frame, mut update, mut sent) = (Vec::new(), Vec::new(), 0);
        for t in 1..=401 {
            for i in (0..changed).map(|i| (i + t * changed) % all) {
                cells[i].set(text(t, i, false));
            }
            let before = instructions();
            window.frame(&mut Fixed);
            let between = instructions();
            sent = window.accessibility_update().map_or(0, |u| u.nodes.len());
            update.push(instructions() - between);
            frame.push(between - before);
        }
        println!(
            "{all:>6} labels  {changed:>3} changed {:>20.1}   and update {:.1}, {sent} nodes",
            median(frame),
            median(update)
        );
    }
    let rows = ListValue::from_iter((0..10_000).map(|i| Signal {
        name: format!("signal.{i}.voltage"),
        voltage: Value::new(i as f64),
    }));
    let view = Entity::new(Long(rows));
    for is_on in [false, true] {
        let mut window = Window::new(&view, [600., 520.], 1.);
        window.frame(&mut Fixed);
        if is_on {
            let before = instructions();
            black_box(window.start_accessibility("test"));
            let spent = (instructions() - before) as f64 / 1e3;
            println!("10,000 rows    start {spent:>29.1}");
        }
        window.frame(&mut Fixed);
        window.accessibility_update();
        window.pointer_moved([50., 50.]);
        for (name, by) in [("3 pixels", 3.), ("a page", 520.)] {
            let (mut frame, mut update, mut sent) = (Vec::new(), Vec::new(), Vec::new());
            for _ in 0..301 {
                window.wheel([0., by]);
                let before = instructions();
                window.frame(&mut Fixed);
                let between = instructions();
                let nodes = window.accessibility_update().map_or(0, |u| u.nodes.len());
                sent.push(nodes as u64 * 1000);
                update.push(instructions() - between);
                frame.push(between - before);
            }
            let average = update.iter().sum::<u64>() as f64 / update.len() as f64 / 1e3;
            println!(
                "10,000 rows    {name:<9}{:>25.1}   and update {:.1}, average {average:.1}, {} nodes",
                median(frame),
                median(update),
                median(sent),
            );
        }
    }
}
#[cfg(feature = "accessibility")]
struct Long(ListValue<Signal>);
#[cfg(feature = "accessibility")]
impl View for Long {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.list(&self.0, 20., |ui| {
            ui.row().gap(8.).show(|ui| {
                ui.text(|_, signal, out| out.push(&signal.name)).width(120.);
                ui.text(|_, signal, out| out.number(signal.voltage.get(), 1))
                    .width(80.);
            });
        });
    }
}

fn main() {
    // Compare identical frames with the tools absent, compiled in, installed,
    // and recording (RXUI_DEVTOOLS=1). Each invocation starts a new process.
    if std::env::args().any(|arg| arg == "--grid") {
        #[cfg(feature = "devtools")]
        if std::env::args().any(|arg| arg == "--install") {
            rxui::inspector::install();
        } else if std::env::args().any(|arg| arg == "--on-demand") {
            rxui::inspector::install_on_demand();
        }
        println!("Thousands of instructions, medians");
        grid(400, false, [1100., 520.]);
        return;
    }
    println!("Thousands of instructions, medians\n");
    let mut idle = Vec::new();
    for _ in 0..401 {
        let before = instructions();
        idle.push(instructions() - before);
    }
    println!("the counter itself {:>19.1}", median(idle));
    for resize in [false, true] {
        grid(400, resize, [1100., 520.]);
        grid(25_600, resize, [1100., 520.]);
    }
    // All labels are on the screen, so all of them are written.
    grid(25_600, true, [1100., 30_000.]);
    for count in [100, 6_400, 25_600] {
        rows(count);
    }
    #[cfg(feature = "accessibility")]
    accessibility();
}
