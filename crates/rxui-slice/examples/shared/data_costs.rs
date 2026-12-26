//! What a table, a tree, menus, a toolbar and toasts cost.
use super::{LIVE, median, usage::instructions};
use rxui_slice::{
    Entity, ListValue, Menu, MenuItem, Row, Selection, Ui, Value, View,
    controls::*,
    embed::Window,
    render::{engine::Engine, text::FixedText},
    theme,
};
use std::{fmt::Write, sync::atomic::Ordering::Relaxed};

const SIZE: [f32; 2] = [1000., 520.];
const ROWS: u32 = 10_000;
const COLUMNS: usize = 8;

/// A view that is a function of its data.
struct Page<D: 'static>(D, fn(&D, &mut Ui<'_, Self>));
impl<D> View for Page<D> {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        (self.1)(&self.0, ui);
    }
}
/// One window, measured.
struct Run<D: 'static> {
    window: Window,
    engine: FixedText,
    page: Entity<Page<D>>,
}
impl<D: 'static> Run<D> {
    fn new(name: &str, data: impl Fn() -> D, fill: fn(&D, &mut Ui<'_, Page<D>>)) -> Self {
        let mut engine = FixedText::default();
        let mut make = || {
            let page = Entity::new(Page(data(), fill));
            let (live, before) = (LIVE.load(Relaxed), instructions());
            let mut window = Window::new(&page, SIZE, 1.);
            // Rows and widths that follow the window come with the second one.
            window.frame(&mut engine);
            window.frame(&mut engine);
            let spent = instructions() - before;
            (window, page, spent, LIVE.load(Relaxed) - live)
        };
        let created = (0..5).map(|_| make().2).collect();
        let (window, page, _, bytes) = make();
        let kilobytes = bytes as f64 / 1024.;
        println!(
            "\n{name}: {kilobytes:.1} KB, {:.0} to create",
            median(created)
        );
        Self {
            window,
            engine,
            page,
        }
    }
    /// The median of a frame after `change`, which gets the number of the run.
    fn cost(&mut self, name: &str, mut change: impl FnMut(&D, &mut Window, usize)) {
        let mut spent = Vec::new();
        for i in 0..101 {
            let before = instructions();
            self.page.read(|page| change(&page.0, &mut self.window, i));
            self.window.frame(&mut self.engine);
            spent.push(instructions() - before);
        }
        let average = spent.iter().sum::<u64>() as f64 / spent.len() as f64 / 1e3;
        println!("  {name:<34}{:>8.1}, average {average:.1}", median(spent));
    }
}

struct Record {
    number: u32,
    text: String,
    level: Value<u32>,
}
struct Records {
    rows: ListValue<Record>,
    widths: Vec<Value<f32>>,
    sort: Value<Option<Sort<usize>>>,
    chosen: Selection,
}
fn records() -> Records {
    Records {
        rows: ListValue::from_iter((0..ROWS).map(|i| Record {
            // Not in order, so a sort has work.
            number: i.wrapping_mul(7919) % ROWS,
            text: format!("record {i}"),
            level: Value::new(0),
        })),
        widths: (0..COLUMNS).map(|_| Value::new(100.)).collect(),
        sort: Value::new(None),
        chosen: Selection::new(),
    }
}
fn cell(column: usize, row: &Record, out: &mut rxui_slice::Out) -> std::fmt::Result {
    match column {
        0 => write!(out, "{}", row.number),
        1 => write!(out, "{}", row.level.get()),
        _ => out.write_str(&row.text),
    }
}
fn show_table(d: &Records, ui: &mut Ui<'_, Page<Records>>) {
    let sort = d.sort.clone();
    let rows = d.rows.derive_list(move |rows| {
        if let Some(sort) = sort.get() {
            rows.sort_by_key(|row| row.number);
            if sort.is_descending {
                rows.reverse();
            }
        }
    });
    let mut all = table(&rows, 20.).sort(&d.sort).selection(&d.chosen);
    for (at, width) in d.widths.iter().enumerate() {
        all = all.column(at, "Title", Width::pixels(width), move |_, row, out| {
            cell(at, row, out)
        });
    }
    ui.add(all).fill_width().fill_height();
}
/// The same texts without headers, edges and widths that follow a value.
fn show_list(d: &Records, ui: &mut Ui<'_, Page<Records>>) {
    ui.list(&d.rows, 20., |ui| {
        ui.row().show(|ui| {
            for at in 0..COLUMNS {
                ui.text(move |_, row, out| cell(at, row, out)).width(100.);
            }
        });
    })
    .selection(&d.chosen);
}
fn records_cost(name: &str, fill: fn(&Records, &mut Ui<'_, Page<Records>>)) -> Run<Records> {
    let mut run = Run::new(name, records, fill);
    run.cost("one changed cell", |d, _, i| {
        d.rows.get(3).unwrap().level.set(i as u32 + 1);
    });
    run.cost("another selected row", |d, _, i| {
        d.chosen.select(&d.rows.get(i % 12).unwrap());
    });
    run.window.pointer_moved([50., 200.]);
    run.cost("scroll by 3 pixels", |_, window, _| {
        window.wheel([0., 3.]);
    });
    run.cost("scroll by a page", |_, window, _| {
        window.wheel([0., 480.]);
    });
    run
}

struct Nodes {
    nodes: ListValue<u32>,
    state: TreeState<u32, u32>,
    chosen: Selection,
}
/// 1,000 branches with 10 nodes each, and every other one is open.
fn nodes() -> Nodes {
    let nodes = ListValue::from_iter(0..11_000_u32);
    let state = TreeState::new(&nodes, |n| *n, |n| n.checked_sub(1000).map(|n| n / 10));
    state.replace_open((0..1000).step_by(2));
    Nodes {
        nodes,
        state,
        chosen: Selection::new(),
    }
}

struct Bar {
    on: Value<bool>,
    is_open: Value<bool>,
    width: Value<f32>,
    toasts: ListValue<Toast>,
}
fn bar() -> Bar {
    Bar {
        on: Value::new(false),
        is_open: Value::new(false),
        width: Value::new(900.),
        toasts: ListValue::new(),
    }
}
fn items(on: &Value<bool>) -> impl Iterator<Item = MenuItem> {
    let on = on.clone();
    (0..10).map(move |i| match i {
        3 => MenuItem::new("Grid").checked(&on),
        _ => MenuItem::new("Item"),
    })
}

/// Rows with texts in one style, with the fonts of the system. Styles should cost little more than
/// a plain text.
fn styled_cells() {
    type Fill = fn(&str, &mut rxui_slice::Out) -> std::fmt::Result;
    let kinds: [(&str, Fill); 4] = [
        ("plain", |text, out| out.push(text)),
        ("one color", |text, out| out.color(theme::DANGER).push(text)),
        ("monospace", |text, out| out.monospace().push(text)),
        ("one color for a part", |text, out| {
            out.push(&text[..3])?;
            out.color(theme::DANGER).push(&text[3..])
        }),
    ];
    println!("\nscroll a list with 8 texts by a page, with real fonts");
    for (name, fill) in kinds {
        let page = Entity::new(Page((records(), fill), |(d, fill), ui| {
            let fill = *fill;
            ui.list(&d.rows, 20., move |ui| {
                ui.row().show(|ui| {
                    for _ in 0..COLUMNS {
                        ui.text(move |_, row, out| fill(&row.text, out)).width(100.);
                    }
                });
            });
        }));
        let mut engine = Engine::new();
        engine.load_system_fonts();
        let mut window = Window::new(&page, SIZE, 1.);
        window.frame(&mut engine);
        window.pointer_moved([50., 200.]);
        let spent = (0..101).map(|_| {
            let before = instructions();
            window.wheel([0., 480.]);
            window.frame(&mut engine);
            instructions() - before
        });
        println!("  {name:<34}{:>8.1}", median(spent.collect()));
    }
}

pub fn run() {
    styled_cells();
    println!("\n10,000 rows with 8 columns, and 26 rows in the window");
    records_cost("ui.list with 8 texts", show_list);
    let mut table = records_cost("table", show_table);
    table.cost("a moved edge of a column", |d, _, i| {
        d.widths[2].set(if i % 2 == 0 { 110. } else { 100. });
    });
    table.cost("sort", |d, _, i| {
        d.sort.set(Some(Sort {
            column: 0,
            is_descending: i % 2 == 0,
        }));
    });

    let mut tree = Run::new("tree, 11,000 nodes, 6,000 shown", nodes, |d, ui| {
        ui.add(
            tree(&d.state, |ui| {
                ui.text(|_, n: &Row<u32>, out| write!(out, "node {}", **n));
            })
            .selection(&d.chosen),
        )
        .fill_width()
        .fill_height();
    });
    tree.cost("another selected node", |d, _, i| {
        d.chosen.select(&d.nodes.get(i % 2).unwrap());
    });
    tree.cost("open or close a branch", |d, _, i| {
        d.state.set_open(2, i % 2 == 1);
    });
    tree.window.pointer_moved([50., 200.]);
    tree.cost("scroll by 3 pixels", |_, window, _| {
        window.wheel([0., 3.]);
    });

    let mut toolbar = Run::new("toolbar, 10 buttons", bar, |d, ui| {
        ui.column()
            .bind_width(|p: &Page<Bar>| p.0.width.get())
            .show(|ui| {
                ui.add(toolbar(|bar| items(&d.on).for_each(|item| bar.item(item))));
            });
    });
    toolbar.cost("one check mark", |d, _, _| d.on.update(|on| *on = !*on));
    toolbar.cost("wider or narrower by a button", |d, _, i| {
        d.width.set(if i % 2 == 0 { 300. } else { 350. });
    });

    let mut menu = Run::new("menu, closed, 10 items", bar, |d, ui| {
        let all = items(&d.on).fold(Menu::new("File"), Menu::item);
        ui.add(menu(&d.is_open, &all));
    });
    menu.cost("open or close", |d, _, _| d.is_open.update(|on| *on = !*on));
    menu.page.read(|page| page.0.is_open.set(true));
    menu.window.frame(&mut menu.engine);
    menu.cost("one check mark", |d, _, _| d.on.update(|on| *on = !*on));

    let mut toasts = Run::new("toasts, none", bar, |d, ui| {
        ui.add(toasts(&d.toasts));
    });
    toasts.cost("add a toast", |d, _, _| {
        if d.toasts.len() == 3 {
            d.toasts.clear();
        }
        d.toasts.push(Toast::new("Saved"));
    });

    let mut panels = Run::new("dock, 10 panels in 3 groups", dock_state, |d, ui| {
        ui.add(dock(&d.0));
    });
    panels.cost("another tab", |d, _, i| {
        d.0.open(["0", "1"][i % 2]);
    });
    panels.cost("another title", |d, _, i| d.1.set(format!("{i}")));
    panels.cost("a panel to another group and back", |d, _, i| {
        d.0.move_panel("2", DockTarget::Tab(["9", "0"][i % 2], usize::MAX));
    });
}
fn dock_state() -> (DockState, Value<String>) {
    let title = Value::new(String::from("0"));
    let tabs = |from: u32, to| DockNode::tabs((from..to).map(|n| n.to_string()));
    let half = SplitPosition::Fraction(0.5);
    let right = DockNode::column(half, tabs(4, 7), tabs(7, 10));
    let state = DockState::new(DockNode::row(half, tabs(0, 4), right));
    for n in 0..10 {
        let page = Entity::new(Page((), |(), ui| {
            ui.label("text");
        }));
        let panel = match n {
            0 => DockPanel::new(&title, &page),
            _ => DockPanel::new(n.to_string(), &page),
        };
        state.add(n.to_string(), panel);
    }
    (state, title)
}
