//! Measures lists with 100,000 rows: `cargo run --release -p rxui-slice --example scroll_cost`.
//!
//! The numbers are thousands of CPU instructions, the median of all frames. They contain the
//! event or the change and the whole frame of the core, with a stand-in for text. The bytes are
//! those that the window needs for each row, without the data of the application.
#![allow(unsafe_code, reason = "counts instructions and memory of this program")]
use rxui_slice::{
    Entity, LazyList, ListValue, RowHeight, RowSource, RowUi, Ui, View,
    embed::Window,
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

/// Glyphs of a fixed width without a font. Lines break between any two characters.
struct Fixed;
impl TextEngine for Fixed {
    fn measure(&mut self, text: &str, style: &FontStyle, fit: Fit) -> [f32; 2] {
        let width = text.len() as f32 * style.size * 0.5;
        match fit {
            Fit::Wrap(room) if width > room && room > 0. => {
                [room, style.line_height * (width / room).ceil()]
            }
            _ => [width, style.line_height],
        }
    }
    fn glyphs(
        &mut self,
        text: &str,
        style: &FontStyle,
        fit: Fit,
        _: f32,
        out: &mut Vec<Glyph>,
    ) -> [f32; 2] {
        let width = style.size * 0.5;
        out.extend(text.bytes().enumerate().map(|(i, c)| Glyph {
            rect: [i as f32 * width, 0., width, style.size],
            texels: [f32::from(c) * 16., 0., 8., 14.],
            kind: Kind::Glyph,
        }));
        self.measure(text, style, fit)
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

const COUNT: usize = 100_000;
const SIZE: [f32; 2] = [600., 520.];

#[derive(PartialEq)]
struct Line(String);
fn line(i: usize) -> Line {
    Line(format!("{i} {}", &"some words for this row "[..i * 7 % 24]))
}
#[derive(Clone, Copy, Debug)]
enum Heights {
    One,
    By,
    Measured,
    /// Not in memory, with one height.
    Source,
    SourceMeasured,
}
/// Numbers of lines, which are made when a list shows them.
struct File(Vec<u64>);
impl RowSource for File {
    type Item = Line;
    fn len(&self) -> usize {
        self.0.len()
    }
    fn key(&self, at: usize) -> u64 {
        self.0[at]
    }
    fn row(&self, at: usize) -> Line {
        line(self.0[at] as usize)
    }
}
struct Page {
    lines: ListValue<Line>,
    file: LazyList<File>,
    heights: Heights,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let height = match self.heights {
            Heights::One | Heights::Source => 20.0.into(),
            Heights::By => RowHeight::by(|line: &Line| 20. + (line.0.len() % 3) as f32 * 10.),
            Heights::Measured | Heights::SourceMeasured => RowHeight::measured(20.),
        };
        let is_measured = matches!(self.heights, Heights::Measured | Heights::SourceMeasured);
        let row = |ui: &mut RowUi<'_, Self, Line>| {
            let text = ui.text(|_, line, out| out.push(&line.0));
            if is_measured {
                text.wrap();
            }
        };
        match self.heights {
            Heights::Source | Heights::SourceMeasured => ui.list(&self.file, height, row),
            _ => ui.list(&self.lines, height, row),
        };
    }
}

fn median(mut all: Vec<u64>) -> f64 {
    all.sort_unstable();
    all[all.len() / 2] as f64 / 1e3
}
fn measure(window: &mut Window, frames: usize, mut change: impl FnMut(&mut Window, usize)) -> f64 {
    let spent = (0..frames).map(|i| {
        let before = instructions();
        change(window, i);
        window.frame(&mut Fixed);
        black_box(window.scene());
        instructions() - before
    });
    median(spent.collect())
}
fn list(heights: Heights) {
    let is_source = matches!(heights, Heights::Source | Heights::SourceMeasured);
    let lines = ListValue::from_iter((0..if is_source { 0 } else { COUNT }).map(line));
    let file = LazyList::new(File((0..COUNT as u64).collect()));
    let insert = |at: Option<usize>, i: usize| match is_source {
        true => file.update(|file| {
            let at = at.unwrap_or(file.0.len());
            file.0.insert(at, (COUNT * 2 + file.0.len()) as u64);
        }),
        false => {
            lines.insert(at.unwrap_or(lines.len()), line(i));
        }
    };
    let view = Entity::new(Page {
        lines: lines.clone(),
        file: file.clone(),
        heights,
    });
    let live = LIVE.load(Relaxed);
    let before = instructions();
    let mut window = Window::new(&view, SIZE, 1.);
    window.frame(&mut Fixed);
    let create = (instructions() - before) as f64 / 1e3;
    let bytes = (LIVE.load(Relaxed) - live) as f64 / COUNT as f64;
    window.pointer_moved([50., 50.]);
    let w = &mut window;
    let show = |name: &str, spent: f64| println!("{heights:?}: {name:<22} {spent:>10.1}");
    println!("{heights:?}: {bytes:.2} bytes per row");
    show("create", create);
    show(
        "a step of 3 pixels",
        measure(w, 301, |w, _| {
            w.wheel([0., 3.]);
        }),
    );
    show(
        "a page",
        measure(w, 301, |w, _| {
            w.wheel([0., SIZE[1]]);
        }),
    );
    show(
        "to the end and back",
        measure(w, 41, |w, i| {
            w.wheel([0., if i % 2 == 0 { 1e9 } else { -1e9 }]);
        }),
    );
    w.wheel([0., 1e6]);
    w.frame(&mut Fixed);
    show(
        "insert at the start",
        measure(w, 41, |_, i| insert(Some(0), i)),
    );
    show("insert at the end", measure(w, 41, |_, i| insert(None, i)));
    show(
        "another width",
        measure(w, 41, |w, i| {
            w.resize([SIZE[0] - (i % 2) as f32 * 300., SIZE[1]], 1.);
        }),
    );
}

fn main() {
    println!("Thousands of instructions, medians\n");
    list(Heights::One);
    list(Heights::By);
    list(Heights::Measured);
    list(Heights::Source);
    list(Heights::SourceMeasured);
}
