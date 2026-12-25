//! Measures controls without a GPU: `cargo run --release -p rxui-slice --example control_cost`.
//!
//! The numbers are bytes of the heap and thousands of CPU instructions, without shaping of text, the
//! backend and the GPU driver.
#![allow(unsafe_code, reason = "counts the memory of this program")]
#[path = "shared/forms.rs"]
mod forms;
#[path = "shared/usage.rs"]
mod usage;

use forms::{SplitPosition, checkbox, select, split_row};
use rxui_slice::{
    Align, Color, Entity, ListValue, PointerButton, RowUi, Ui, Value, View, embed::Window,
    render::text::FixedText,
};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    sync::atomic::{AtomicIsize, Ordering::Relaxed},
};
use usage::instructions;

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

const SIZE: [f32; 2] = [600., 520.];
fn median(mut all: Vec<u64>) -> f64 {
    all.sort_unstable();
    all[all.len() / 2] as f64 / 1e3
}

/// Many of the same.
struct Many {
    count: usize,
    fill: fn(&mut Ui<'_, Self>, &Self),
    on: Value<bool>,
    size: Value<u32>,
    at: Value<SplitPosition>,
}
impl View for Many {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            for _ in 0..self.count {
                (self.fill)(ui, self);
            }
        });
    }
}
fn each(name: &str, fill: fn(&mut Ui<'_, Many>, &Many)) {
    let make = |count| {
        let view = Entity::new(Many {
            count,
            fill,
            on: Value::new(false),
            size: Value::new(1),
            at: Value::new(SplitPosition::Pixels(60.)),
        });
        let (live, before) = (LIVE.load(Relaxed), instructions());
        let mut window = Window::new(&view, SIZE, 1.);
        window.frame(&mut FixedText::default());
        let spent = instructions() - before;
        let bytes = LIVE.load(Relaxed) - live;
        black_box(&window);
        (bytes, spent)
    };
    const COUNT: usize = 2000;
    let (empty, _) = make(0);
    let runs: Vec<_> = (0..9).map(|_| make(COUNT)).collect();
    let bytes = (runs[0].0 - empty) as usize / COUNT;
    let create = median(runs.iter().map(|r| r.1).collect()) / COUNT as f64;
    println!("{name:<32}{bytes:>8} bytes{create:>10.1} to create");
}

struct Item {
    name: String,
    on: Value<bool>,
}
type Row<'a, 'b> = &'a mut RowUi<'b, Items, Item>;
struct Items {
    rows: ListValue<Item>,
    /// `ui.list`, which has only the rows near the view.
    is_virtual: bool,
    fill: fn(Row<'_, '_>),
}
impl View for Items {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let fill = self.fill;
        if self.is_virtual {
            ui.list(&self.rows, 20., fill);
        } else {
            ui.each(&self.rows, fill);
        }
    }
}
fn only_text(ui: Row<'_, '_>) {
    ui.row().height(20.).show(|ui| {
        ui.text(|_, item, out| out.push(&item.name));
    });
}
/// The control needs a part, because a template cannot contain it.
fn control(ui: Row<'_, '_>) {
    ui.row().height(20.).show(|ui| {
        ui.part(|_, item, ui| {
            ui.add(checkbox(&item.on, "on"));
        });
        ui.text(|_, item, out| out.push(&item.name));
    });
}
/// The same elements in the template itself.
fn template(ui: Row<'_, '_>) {
    ui.row().height(20.).show(|ui| {
        ui.row()
            .gap(8.)
            .align(Align::Center)
            .pressable()
            .on_click(|_, item, _| item.on.update(|on| *on = !*on))
            .show(|ui| {
                ui.stack()
                    .width(16.)
                    .height(16.)
                    .border(1.)
                    .radius(3.)
                    .bind_background(|_, item| match item.on.get() {
                        true => Color::rgba(70, 120, 220, 255),
                        false => Color::NONE,
                    })
                    .show(|ui| {
                        ui.label("✓")
                            .font_size(11.)
                            .align_self(Align::Center, Align::Center)
                            .bind_color(|_, item| {
                                if item.on.get() {
                                    Color::rgba(230, 232, 238, 255)
                                } else {
                                    Color::NONE
                                }
                            });
                    });
                ui.label("on");
            });
        ui.text(|_, item, out| out.push(&item.name));
    });
}
/// A mark with an opacity, and so with a space of its own.
fn faded(ui: Row<'_, '_>) {
    ui.row().height(20.).show(|ui| {
        ui.label("✓")
            .bind_opacity(|_, item| if item.on.get() { 1. } else { 0. });
        ui.text(|_, item, out| out.push(&item.name));
    });
}
fn rows(name: &str, count: usize, is_virtual: bool, fill: fn(Row<'_, '_>)) {
    let rows = ListValue::from_iter((0..count).map(|i| Item {
        name: format!("row {i}"),
        on: Value::new(false),
    }));
    let view = Entity::new(Items {
        rows: rows.clone(),
        is_virtual,
        fill,
    });
    let engine = &mut FixedText::default();
    let create = |engine: &mut FixedText| {
        let (live, before) = (LIVE.load(Relaxed), instructions());
        let mut window = Window::new(&view, SIZE, 1.);
        window.frame(engine);
        let spent = instructions() - before;
        (window, spent, LIVE.load(Relaxed) - live)
    };
    let created: Vec<_> = (0..5).map(|_| create(engine).1).collect();
    let (mut window, _, bytes) = create(engine);
    let mut toggle = Vec::new();
    for i in 0..201 {
        let row = rows.get(i % 12).expect("there are more rows");
        let before = instructions();
        row.on.update(|on| *on = !*on);
        window.frame(engine);
        toggle.push(instructions() - before);
    }
    println!(
        "{name:<32}{:>8} KB   {:>10.0} to create{:>8.1} to change one",
        bytes / 1024,
        median(created),
        median(toggle)
    );
    if !is_virtual {
        return;
    }
    window.pointer_moved([50., 50.]);
    for (step, by) in [("scroll by 3 pixels", 3.), ("scroll by a page", 520.)] {
        let mut spent = Vec::new();
        for _ in 0..301 {
            window.wheel([0., by]);
            let before = instructions();
            window.frame(engine);
            spent.push(instructions() - before);
        }
        let average = spent.iter().sum::<u64>() as f64 / spent.len() as f64 / 1e3;
        println!("  {step:<30}{:>8.1}, average {average:.1}", median(spent));
    }
    let live = LIVE.load(Relaxed);
    window.pointer_pressed(PointerButton::Primary);
    window.pointer_released(PointerButton::Primary);
    window.frame(engine);
    println!("  a click leaves {} bytes", LIVE.load(Relaxed) - live);
}

fn main() {
    println!("Each of 2,000, in thousands of instructions\n");
    each("label", |ui, _| {
        ui.label("text");
    });
    each("button with a listener", |ui, _| {
        ui.button("text").on_click(|_, _| ());
    });
    each("checkbox", |ui, view| {
        ui.add(checkbox(&view.on, "text"));
    });
    each("select, closed, 3 options", |ui, view| {
        let select = select(&view.size).option(1, "one").option(2, "two");
        ui.add(select.option(3, "three"));
    });
    each("split with two labels", |ui, view| {
        let [first, second] = ["left", "right"].map(|text| {
            ui.content(move |_, ui| {
                ui.label(text);
            })
        });
        ui.add(split_row(&view.at, first, second)).height(20.);
    });
    for (is_virtual, name) in [(true, "ui.list"), (false, "ui.each")] {
        println!("\n10,000 rows in {name}");
        rows("only a text", 10_000, is_virtual, only_text);
        rows("and a checkbox in a part", 10_000, is_virtual, control);
        rows("and its elements in the row", 10_000, is_virtual, template);
        rows("and a mark with an opacity", 10_000, is_virtual, faded);
    }
}
