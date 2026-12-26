//! A program that opens and closes the same things for days needs no more memory for it.
#![allow(unsafe_code, reason = "counts the memory of this program")]
use rxui_slice::{ListValue, Menu, MenuItem, TestUi, Ui, Value, View, WindowId, controls::*};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct Counting;
thread_local! {
    /// The bytes that this thread uses. Each test has a thread of its own.
    static LIVE: Cell<isize> = const { Cell::new(0) };
}
fn add(bytes: isize) {
    // Nothing is counted while the thread ends.
    let _ = LIVE.try_with(|live| live.set(live.get() + bytes));
}
// SAFETY: every call goes to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        add(layout.size() as isize);
        // SAFETY: the caller upholds the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        add(-(layout.size() as isize));
        // SAFETY: `at` comes from `alloc` above with the same layout.
        unsafe { System.dealloc(at, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// What the application keeps for all windows and dialogs.
#[derive(Clone)]
struct Shared {
    on: Value<bool>,
    unit: Value<u32>,
    size: Value<f32>,
    text: Value<String>,
    names: ListValue<String>,
    nodes: TreeState<u32, u32>,
    menu: Value<bool>,
}
impl Shared {
    fn new() -> Self {
        Self {
            on: Value::new(true),
            menu: Value::new(false),
            unit: Value::new(1),
            size: Value::new(0.5),
            text: Value::new("text".to_owned()),
            names: ListValue::from(["Ada", "Grace", "Mary"].map(str::to_owned)),
            nodes: TreeState::new(
                &ListValue::from([0, 1, 2, 3]),
                |n| *n,
                |n| (n % 2 == 1).then(|| n - 1),
            ),
        }
    }
    fn show<V: 'static>(&self, ui: &mut Ui<'_, V>) {
        ui.column().width(300.).show(|ui| {
            ui.add(checkbox(&self.on, "Wrap lines"));
            ui.add(switch(&self.on, "Dark"));
            ui.add(radio(&self.unit).option(1, "one").option(2, "two"));
            ui.add(tabs(&self.unit).tab(1, "first").tab(2, "last"));
            ui.add(select(&self.unit).option(1, "small").option(2, "large"));
            ui.add(combobox(&self.names, String::clone));
            ui.add(slider(&self.size));
            ui.add(number_field(&self.unit));
            ui.add(progress(&self.size));
            field("Name").show(ui, |ui| {
                ui.text_input(&self.text);
            });
            ui.list(&self.names, 20., |ui| {
                ui.text(|_, name, out| out.push(name));
            })
            .height(60.);
            let names = table(&self.names, 20.);
            ui.add(names.column(1, "Name", Width::fill(100.), |_, name, out| out.push(name)))
                .height(60.);
            let nodes = tree(&self.nodes, |ui| {
                ui.text(|_, n, out| write!(out, "node {}", **n));
            });
            ui.add(nodes).height(60.);
            ui.add(toolbar(|bar| bar.item(MenuItem::new("Copy"))));
            let edit = Menu::new("Edit").item(MenuItem::new("Paste"));
            ui.add(menu(&self.menu, &edit));
            ui.button("Save").tooltip("Save the file");
        });
    }
}
struct Page {
    shared: Shared,
    dialog: Value<Option<()>>,
    popup: Value<bool>,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.button("open");
        ui.popup(&self.popup, |this, ui| this.shared.show(ui));
        ui.dialog(&self.dialog, |this, (), ui| this.shared.show(ui));
    }
}
struct Second(Shared);
impl View for Second {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        self.0.show(ui);
    }
}

const ROUNDS: usize = 1000;
/// Bytes that more rounds may add. A list or a table that grew once stays as large.
const SLACK: isize = 2048;
/// Runs all rounds. After a tenth of them, everything has the size that it needs.
#[track_caller]
fn stays_flat(mut round: impl FnMut(usize)) {
    let live = || LIVE.with(Cell::get);
    let mut start = 0;
    for i in 0..ROUNDS {
        if i == ROUNDS / 10 {
            start = live();
        }
        round(i);
    }
    let more = live() - start;
    assert!(more <= SLACK, "{more} bytes more after {ROUNDS} rounds");
}
fn page() -> (TestUi<Page>, Shared) {
    let shared = Shared::new();
    let page = Page {
        shared: shared.clone(),
        dialog: Value::new(None),
        popup: Value::new(false),
    };
    (TestUi::new(page, [400., 600.]), shared)
}
/// Uses what is open, and changes what it follows.
fn use_controls(t: &mut TestUi<Page>, shared: &Shared, i: usize) {
    t.click("Wrap lines");
    t.click("two");
    t.click("one");
    shared.size.set((i % 10) as f32 / 10.);
    shared.text.set(format!("text {}", i % 10));
    shared.menu.set(true);
    t.settle();
    t.click("Paste");
}

#[test]
fn windows() {
    let (mut t, shared) = page();
    let first = t.current();
    stays_flat(|i| {
        let view = rxui_slice::Entity::new(Second(shared.clone()));
        let id: WindowId = t.open(&view, [400., 600.]);
        t.switch_to(id);
        use_controls(&mut t, &shared, i);
        t.close(id);
        t.switch_to(first);
    });
}
#[test]
fn dialogs() {
    let (mut t, shared) = page();
    let open = t.read(|page| page.dialog.clone());
    stays_flat(|i| {
        open.set(Some(()));
        t.settle();
        use_controls(&mut t, &shared, i);
        open.set(None);
        t.settle();
    });
}
#[test]
fn popups() {
    let (mut t, shared) = page();
    let open = t.read(|page| page.popup.clone());
    stays_flat(|i| {
        open.set(true);
        t.settle();
        use_controls(&mut t, &shared, i);
        open.set(false);
        t.settle();
    });
}
