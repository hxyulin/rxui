//! Measures `cx.notify()`: `cargo run --release -p rxui-slice --example notify_cost`.
//!
//! The numbers are thousands of CPU instructions for the call and its frame, the median of many. The
//! stand-in for text has a fixed width, and there is no backend.
#[path = "shared/usage.rs"]
mod usage;

use rxui_slice::{Entity, ListValue, Ui, Value, View, embed::Window, render::text::FixedText};
use std::fmt::Write;
use usage::instructions;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Each label is a function of the view.
    Functions,
    /// Each label follows a value of its own.
    Sources,
    /// One list, whose rows have two functions of the view.
    Rows,
}
struct Page {
    kind: Kind,
    cells: Vec<Value<u32>>,
    rows: ListValue<u32>,
    plain: u32,
    /// A small view beside it.
    counter: Entity<Counter>,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.view(&self.counter);
        for (i, cell) in self.cells.iter().enumerate() {
            match self.kind {
                Kind::Functions => {
                    let i = i as u32;
                    // One of them shows the field, and the others only could.
                    let shows = move |this: &Self| if i == 0 { this.plain } else { i };
                    ui.text(move |this, out| write!(out, "{}", shows(this)))
                        .width(60.);
                }
                Kind::Sources => drop(ui.label(cell).width(60.)),
                Kind::Rows => {}
            }
        }
        ui.each(&self.rows, |ui| {
            ui.text(|_, row, out| write!(out, "{}", **row))
                .bind_width(|this, _| 60. + (this.plain % 2) as f32);
        });
    }
}
struct Counter(u32);
impl View for Counter {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.text(|this, out| write!(out, "{}", this.0)).width(60.);
    }
}

fn median(mut all: Vec<u64>) -> f64 {
    all.sort_unstable();
    all[all.len() / 2] as f64 / 1e3
}
fn page(name: &str, kind: Kind, count: usize) {
    let [cells, rows] = match kind {
        Kind::Rows => [0, count],
        _ => [count, 0],
    };
    let counter = Entity::new(Counter(0));
    let page = Entity::new(Page {
        kind,
        cells: (0..cells).map(|i| Value::new(i as u32)).collect(),
        rows: ListValue::from_iter(0..rows as u32),
        plain: 0,
        counter: counter.clone(),
    });
    let engine = &mut FixedText::default();
    let mut window = Window::new(&page, [600., 520.], 1.);
    window.frame(engine);
    #[cfg(debug_assertions)]
    window.set_checks(false);
    let mut run = |change: &dyn Fn(u32)| {
        let mut spent = Vec::new();
        for i in 1..=101 {
            let before = instructions();
            change(i);
            window.frame(engine);
            spent.push(instructions() - before);
        }
        median(spent)
    };
    let of_page = run(&|i| {
        page.update(|this, cx| {
            if kind != Kind::Rows {
                this.plain = i;
            }
            cx.notify();
        });
    });
    let of_counter = run(&|i| {
        counter.update(|this, cx| {
            this.0 = i;
            cx.notify();
        });
    });
    println!("{name:<28}{count:>7}{of_page:>12.1}{of_counter:>14.1}");
}

fn main() {
    println!("Thousands of instructions\n");
    println!("{:<35}{:>12}{:>14}", "elements", "the page", "a small view");
    for count in [400, 10_000] {
        page("functions of the view", Kind::Functions, count);
        page("values", Kind::Sources, count);
        page("rows with two functions", Kind::Rows, count);
    }
}
