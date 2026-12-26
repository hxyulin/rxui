//! Measures text without a GPU: `cargo run --release -p rxui --example text_cost`.
//!
//! The numbers are thousands of CPU instructions, and bytes that stay allocated. A page has 100
//! paragraphs of about 50 words. Glyph images are drawn before the frames that are measured, except
//! for the first text. `shared/usage.rs` tells which font it uses.
#![allow(unsafe_code, reason = "counts the memory of this program")]
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[path = "shared/usage.rs"]
mod usage;

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn main() {
    measure::main();
}
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn main() {
    println!("this example needs macOS or Linux");
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod measure {
    use super::usage::{self, instructions};
    use rxui::{
        Entity, Ui, Value, View,
        embed::Window,
        render::{
            engine::Engine,
            text::{Fit, FontStyle, TextEngine},
        },
    };
    use std::{
        alloc::{GlobalAlloc, Layout, System},
        sync::atomic::{AtomicIsize, Ordering::Relaxed},
        time::Instant,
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

    const LATIN: &str = "the quick brown fox jumps over a lazy dog while many small birds watch from \
         their old tree, and none of them says a word about it; later they fly to the river, where \
         water is clear. Office waffles cost 12.50 there";
    const MIXED: &str = "быстрая лиса прыгает через ленивую собаку, пока птицы смотрят со старого дерева \
         и молчат; потом они летят к реке, где вода чистая. Γρήγορη αλεπού πηδάει πάνω από τον σκύλο";
    /// A paragraph that starts with its number, and takes the words in an order of its own.
    fn paragraph(n: usize, version: usize, source: &str) -> String {
        let words: Vec<_> = source.split(' ').collect();
        let mut text = format!("{n}.{version}");
        for i in 0..50 {
            text.push(' ');
            text.push_str(words[(i * 7 + n * 3 + i * n) % words.len()]);
        }
        text
    }

    struct Page(Vec<Value<String>>);
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().padding(10.).gap(8.).show(|ui| {
                for text in &self.0 {
                    ui.label(text).wrap();
                }
            });
        }
    }
    fn thousands(work: impl FnOnce()) -> f64 {
        let before = instructions();
        work();
        (instructions() - before) as f64 / 1e3
    }
    fn median(mut all: Vec<f64>) -> f64 {
        all.sort_by(f64::total_cmp);
        all[all.len() / 2]
    }
    fn page(name: &str, source: &str) {
        let mut engine = usage::engine();
        let texts: Vec<_> = (0..100)
            .map(|n| Value::new(paragraph(n, 0, source)))
            .collect();
        let view = Entity::new(Page(texts.clone()));
        let mut window = Window::new(&view, [600., 800.], 2.);
        let mut frame = |window: &mut Window| {
            window.frame(&mut engine);
            engine.take_uploads();
            window.scene();
        };
        println!(
            "{name:8} create         {:10.0}",
            thousands(|| frame(&mut window))
        );
        // Each width is new.
        let mut resize = |scale: f32| {
            let widths = (0..60).map(|n| 400. + scale * n as f32);
            median(
                widths
                    .map(|width| {
                        window.resize([width, 800.], 2.);
                        thousands(|| frame(&mut window))
                    })
                    .collect(),
            )
        };
        resize(6.7);
        println!("{name:8} resize         {:10.0}", resize(6.3));
        let change = (0..60).map(|n| {
            texts[n].set(paragraph(n, 1 + n, source));
            thousands(|| frame(&mut window))
        });
        println!("{name:8} one paragraph  {:10.1}", median(change.collect()));
    }
    /// Bytes for each of many texts that the engine keeps, and the cost of each.
    fn memory(name: &str, make: impl Fn(usize) -> String, fit: Fit) {
        const COUNT: usize = 1000;
        let mut engine = usage::engine();
        let style = FontStyle {
            size: 13.,
            line_height: 18.,
            weight: 400,
            ..FontStyle::default()
        };
        let texts: Vec<_> = (0..COUNT + 100).map(make).collect();
        for text in &texts[COUNT..] {
            engine.measure(text, &style, fit);
        }
        let before = LIVE.load(Relaxed);
        let work = thousands(|| {
            for text in &texts[..COUNT] {
                engine.measure(text, &style, fit);
            }
        });
        let bytes = (LIVE.load(Relaxed) - before) / COUNT as isize;
        let length = texts[..COUNT].iter().map(String::len).sum::<usize>() / COUNT;
        println!(
            "{name:8} {length:4} bytes long {bytes:8} kept {:8.1}",
            work / COUNT as f64
        );
    }

    pub fn main() {
        usage::start();
        let begin = Instant::now();
        let mut engine = Engine::new();
        let first = thousands(|| {
            engine = usage::engine();
            engine.measure("First text, 12.5", &FontStyle::default(), Fit::Line);
        });
        println!(
            "first text {first:19.0}   {:.2} ms",
            begin.elapsed().as_secs_f64() * 1e3
        );
        page("Latin", LATIN);
        page("other", MIXED);
        let short = |n| format!("Label {n} of 12.5");
        memory("short", short, Fit::Line);
        memory("Cyrillic", |n| format!("Надпись {n}"), Fit::Line);
        memory("Latin", |n| paragraph(n, 0, LATIN), Fit::Wrap(300.));
        memory("other", |n| paragraph(n, 0, MIXED), Fit::Wrap(300.));
    }
}
