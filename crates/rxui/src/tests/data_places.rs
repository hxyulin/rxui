//! The controls for data in the rows of a list and in a dialog, disabled, and with a key.
use super::testing::{Log, page};
use crate::controls::{Toast, TreeState, Width, menu, table, toasts, toolbar, tree};
use crate::{
    Align, Entity, Find, Key, ListValue, Menu, MenuItem, Role, Selection, TestUi, Ui, Value, View,
};

struct Channel {
    name: String,
    is_open: Value<bool>,
}
struct Channels(ListValue<Channel>, Log);
impl View for Channels {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.list(&self.0, 32., |ui| {
            ui.row().show(|ui| {
                ui.text(|_, c, out| out.push(&c.name));
                ui.part(|_, c, ui| {
                    let log = |what: &str| {
                        let what = format!("{what} {}", c.name);
                        ui.listener(move |this: &mut Self, (), _| this.1.add(&what))
                    };
                    let more =
                        Menu::new("More").item(MenuItem::new("Remove").on_click(log("remove")));
                    ui.add(toolbar(|bar| {
                        bar.item(MenuItem::new("Mute").on_click(log("mute")));
                        bar.item(MenuItem::new("Solo").on_click(log("solo")));
                    }))
                    .width(160.);
                    let open = c.is_open.clone();
                    ui.button("Open").on_click(move |_, _| open.set(true));
                    ui.add(menu(&c.is_open, &more));
                });
            });
        });
    }
}
#[test]
fn each_row_has_its_own_menu_and_toolbar() {
    let channels = ListValue::from_iter((0..100).map(|i| Channel {
        name: format!("c{i}"),
        is_open: Value::new(false),
    }));
    let log = Log::default();
    let mut t = TestUi::new(Channels(channels, log.clone()), [400., 320.]);
    t.click(Find::from("Solo").nth(1));
    assert_eq!(log.take(), "solo c1");
    t.click(Find::from("Open").nth(2));
    assert_eq!(t.find_all(Role::Menu).len(), 1);
    t.click("Remove");
    assert_eq!(log.take(), "remove c2");
    assert!(!t.has(Role::Menu));
    assert_eq!(t.warnings(), []);
}

struct Form {
    open: Value<Option<()>>,
    menu: Value<bool>,
    files: ListValue<u32>,
    state: TreeState<u32, u32>,
    chosen: Selection,
    log: Log,
}
impl View for Form {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.dialog(&self.open, |this, (), ui| {
            let log =
                |what: &'static str| ui.listener(move |this: &mut Self, (), _| this.log.add(what));
            let file = Menu::new("File")
                .item(MenuItem::new("Save").on_click(log("save")))
                .submenu(Menu::new("Recent").item(MenuItem::new("Beta")));
            let copy = MenuItem::new("Copy").on_click(log("copy"));
            ui.column().width(300.).show(|ui| {
                ui.add(toolbar(|bar| {
                    bar.item(copy);
                }));
                ui.button("File").on_click(|this, _| this.menu.set(true));
                ui.add(menu(&this.menu, &file));
                ui.add(
                    tree(&this.state, |ui| {
                        ui.text(|_: &Self, n: &crate::Row<u32>, out| write!(out, "n{}", **n));
                    })
                    .selection(&this.chosen),
                )
                .height(80.);
                ui.button("Done")
                    .default_button()
                    .on_click(|this, _| this.log.add("done"));
            });
        });
    }
}
#[test]
fn escape_and_enter_reach_the_dialog_after_the_control() {
    let files = ListValue::from([0, 1, 10]);
    let state = TreeState::new(&files, |n| *n, |n| (*n >= 10).then_some(*n / 10));
    let (open, log) = (Value::new(Some(())), Log::default());
    let form = Form {
        open: open.clone(),
        menu: Value::new(false),
        files,
        state,
        chosen: Selection::new(),
        log: log.clone(),
    };
    let mut t = TestUi::new(form, [500., 400.]);
    t.click("File");
    t.key(Key::Down);
    t.key(Key::Enter);
    assert_eq!(log.take(), "save");
    t.click("File");
    t.key(Key::Char('r'));
    t.key(Key::Right);
    assert_eq!(t.find_all(Role::Menu).len(), 2);
    // Each Escape closes one thing.
    t.key(Key::Escape);
    assert_eq!(t.find_all(Role::Menu).len(), 1);
    t.key(Key::Escape);
    assert!(!t.has(Role::Menu) && open.get().is_some());
    // Enter opens a branch of a tree, and at a leaf it goes to the dialog.
    t.click("Copy");
    assert_eq!(log.take(), "copy");
    t.click("n1");
    t.key(Key::Right);
    assert!(t.has("n10"));
    t.click("n10");
    t.key(Key::Enter);
    assert_eq!(log.take(), "done");
    t.key(Key::Escape);
    assert!(open.get().is_none());
    assert_eq!(t.read(|form| form.files.len()), 3);
    assert_eq!(t.warnings(), []);
}

#[test]
fn what_is_disabled_does_nothing_and_tab_leaves_it_out() {
    let numbers = ListValue::from([0, 1, 10]);
    let state = TreeState::new(&numbers, |n| *n, |n| (*n >= 10).then_some(*n / 10));
    let (chosen, sort) = (Selection::new(), Value::new(None));
    let (log, locked) = (Log::default(), Value::new(true));
    let messages = ListValue::from([Toast::new("Saved")]);
    let mut t = {
        let (state, chosen, sort) = (state.clone(), chosen.clone(), sort.clone());
        let (numbers, log, locked) = (numbers.clone(), log.clone(), locked.clone());
        let messages = messages.clone();
        page(move |ui| {
            let copy = {
                let log = log.clone();
                ui.listener(move |_, (), _| log.add("copy"))
            };
            ui.add(toolbar(|bar| {
                bar.item(MenuItem::new("Copy").on_click(copy.clone()));
            }))
            .disabled(&locked);
            ui.add(
                table(&numbers, 20.)
                    .column(1, "Number", Width::fixed(100.), |_, n, out| {
                        write!(out, "t{}", **n)
                    })
                    .sort(&sort)
                    .selection(&chosen),
            )
            .height(100.)
            .disabled(&locked);
            ui.add(tree(&state, |ui| {
                ui.text(|_, n, out| write!(out, "n{}", **n));
            }))
            .height(100.)
            .disabled(&locked);
            ui.add(toasts(&messages)).disabled(&locked);
        })
    };
    let all = |t: &mut TestUi<_>| {
        t.click("Copy");
        t.click("t1");
        t.click("Number");
        t.click(Find::from("n1").inside(Role::Tree));
        t.key(Key::Right);
        t.click((Role::Button, "Dismiss"));
    };
    all(&mut t);
    t.key(Key::Tab);
    assert!(t.focused().is_none(), "{:?}", t.focused());
    assert_eq!(log.take(), "");
    assert!(chosen.get().is_none() && sort.get().is_none());
    assert!(!state.is_open(&1) && messages.len() == 1);
    locked.set(false);
    t.settle();
    all(&mut t);
    assert_eq!(log.take(), "copy");
    assert!(chosen.get().is_some() && sort.get().is_some());
    assert!(messages.is_empty());
}

#[test]
fn the_button_that_tab_reaches_follows_the_key() {
    let order = Value::new(vec!["a", "b"]);
    let mut t = {
        let order = order.clone();
        page(move |ui| {
            let order = order.clone();
            ui.part(move |_, ui| {
                for id in order.get() {
                    let none = ui.listener(|_, (), _| {});
                    let item = |n| MenuItem::new(format!("{id}{n}")).on_click(none.clone());
                    ui.add_keyed(
                        id,
                        toolbar(|bar| {
                            bar.item(item(1));
                            bar.item(item(2));
                            bar.item(item(3));
                        }),
                    );
                }
            });
            ui.button("last").on_click(|_, _| ());
        })
    };
    t.key(Key::Tab);
    t.key(Key::Right);
    assert_eq!(t.focused().unwrap().name, "a2");
    order.set(vec!["b", "a"]);
    t.settle();
    // Without what it kept, the first button from this side is `a3`.
    t.click("last");
    t.key(Key::Tab.with_shift());
    t.window().set_modifiers(Default::default());
    assert_eq!(t.focused().unwrap().name, "a2");
}

#[test]
fn a_menu_taller_than_the_window_scrolls() {
    let (is_open, log) = (Value::new(false), Log::default());
    let mut t = {
        let (is_open, log) = (is_open.clone(), log.clone());
        page(move |ui| {
            let mut all = Menu::new("All");
            for i in 0..60 {
                let log = log.clone();
                let choose = ui.listener(move |_, (), _| log.add(i));
                all = all.item(MenuItem::new(format!("item {i}")).on_click(choose));
            }
            let open = is_open.clone();
            ui.button("All")
                .align_self(Align::Start, Align::Start)
                .on_click(move |_, _| open.set(true));
            ui.add(menu(&is_open, &all));
        })
    };
    t.click("All");
    let [_, y, _, height] = t.find(Role::Menu).rect;
    assert!(y >= 0. && y + height <= 400., "{y} {height}");
    t.key(Key::End);
    let [_, y, _, height] = t.find((Role::MenuItem, "item 59")).rect;
    assert!(y >= 0. && y + height <= 400., "{y} {height}");
    t.click((Role::MenuItem, "item 59"));
    assert_eq!(log.take(), "59");
}
#[test]
fn a_check_mark_runs_no_part_again() {
    let is_on = Value::new(false);
    let mut t = {
        let is_on = is_on.clone();
        page(move |ui| {
            let grid = MenuItem::new("Grid").checked(&is_on);
            ui.add(toolbar(|bar| bar.item(grid.clone())));
            ui.add(menu(&Value::new(true), &Menu::new("View").item(grid)));
        })
    };
    is_on.set(true);
    let counts = t.frame();
    assert!(counts.bindings > 0 && counts.parts == 0, "{counts:?}");
    assert_eq!(
        t.find((Role::MenuItem, "Grid")).checked,
        Some(crate::Checked::Yes)
    );
}

struct Dialog {
    rows: ListValue<u32>,
    is_open: Value<Option<()>>,
}
impl View for Dialog {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.dialog(&self.is_open, |this, (), ui| {
            ui.column().width(500.).show(|ui| {
                ui.add(
                    table(&this.rows, 20.).column("a", "A", Width::fill(80.), |_, row, out| {
                        write!(out, "{}", **row)
                    }),
                )
                .height(100.);
            });
        });
    }
}
#[test]
fn a_table_has_its_width_in_the_first_frame() {
    let view = Entity::new(Dialog {
        rows: (0..5).collect(),
        is_open: Value::default(),
    });
    let mut t = TestUi::of(&view, [800., 600.]);
    view.read(|v| v.is_open.set(Some(())));
    t.frame();
    assert_eq!(t.find(Role::Table).rect[2], 500.);
    assert_eq!(t.warnings(), []);
}
