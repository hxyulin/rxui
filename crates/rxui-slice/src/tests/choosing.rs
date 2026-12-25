//! Lists in which the user chooses rows, and the keys of scroll areas.
use super::{
    forms::{checkbox, select},
    layout::Random,
};
use crate::{
    DerivedList, Find, Key, KeyEvent, ListValue, Modifiers, MultiSelection, Role, Row, RowHeight,
    RowId, RowSelection, RowUi, ScrollHandle, Selection, TestUi, Ui, Value, View, derive_list,
    focus::has_mac_keys, scene::Paint,
};

const SHIFT: Modifiers = Modifiers {
    shift: true,
    control: false,
    alt: false,
    meta: false,
};
fn command() -> Modifiers {
    Modifiers {
        meta: has_mac_keys(),
        control: !has_mac_keys(),
        ..Modifiers::default()
    }
}
struct Files<S> {
    all: ListValue<u32>,
    /// The rows from this number on.
    shown: DerivedList<u32>,
    least: Value<u32>,
    selection: S,
    scroll: ScrollHandle,
    is_measured: bool,
    /// It shows the list itself, which knows its changes one by one.
    is_direct: bool,
}
impl<S> Files<S> {
    fn new(count: u32, selection: S) -> Self {
        let (all, least) = (ListValue::new(0..count), Value::new(0));
        let shown = {
            let least = least.clone();
            derive_list(&all, move |rows| rows.retain(|n| **n >= least.get()))
        };
        Self {
            all,
            shown,
            least,
            selection,
            scroll: ScrollHandle::new(),
            is_measured: false,
            is_direct: false,
        }
    }
    fn id(&self, at: usize) -> RowId {
        Row::id(&self.all.get(at).unwrap())
    }
}
impl<S: RowSelection + 'static> View for Files<S> {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.button("before").on_click(|_, _| {});
        let height = match self.is_measured {
            true => RowHeight::measured(15.),
            false => 20.0.into(),
        };
        let rows = |ui: &mut RowUi<'_, Self, u32>| {
            ui.row()
                .height(20.)
                .hover_background(Paint::rgba(255, 255, 255, 255))
                .show(|ui| {
                    ui.text(|_, n, out| out.push(&format!("file{}", **n)))
                        .width(100.);
                    ui.button("open").on_click(|_, _, _| {});
                    ui.text(|_, _, out| out.push("menu"))
                        .on_click(|_, _, cx| cx.prevent_default());
                });
        };
        let list = match self.is_direct {
            true => ui.list(&self.all, height, rows),
            false => ui.list(&self.shown, height, rows),
        };
        list.selection(&self.selection)
            .scroll_handle(&self.scroll)
            .height(100.);
        ui.button("after").on_click(|_, _| {});
    }
}
type Files1 = Files<Selection>;
fn one(count: u32) -> TestUi<Files1> {
    TestUi::new(Files::new(count, Selection::new()), [400., 300.])
}
fn many(count: u32) -> TestUi<Files<MultiSelection>> {
    TestUi::new(Files::new(count, MultiSelection::new()), [400., 300.])
}
/// The numbers of the rows that look chosen. They have to say it as well.
fn chosen<S: RowSelection + 'static>(t: &TestUi<Files<S>>) -> Vec<u32> {
    let mut all = Vec::new();
    for option in t.find_all(Role::Option) {
        let is_chosen = option.selected == Some(true);
        assert!(option.selected.is_some());
        assert_eq!(is_chosen, option.background != Paint::NONE, "{option:?}");
        if is_chosen {
            all.push(option.name.split(' ').next().unwrap()[4..].parse().unwrap());
        }
    }
    all
}
fn is_visible<S: RowSelection + 'static>(t: &TestUi<Files<S>>, n: u32) -> bool {
    let found = t.find_all(&format!("file{n}"));
    found.first().is_some_and(|e| e.visible[3] == e.rect[3])
}
fn with(key: Key, modifiers: Modifiers) -> KeyEvent {
    KeyEvent {
        modifiers,
        ..key.into()
    }
}
fn click_with<S: RowSelection + 'static>(t: &mut TestUi<Files<S>>, n: u32, held: Modifiers) {
    t.window().set_modifiers(held);
    t.click(&format!("file{n}"));
    t.window().set_modifiers(Modifiers::default());
}

#[test]
fn a_click_and_the_keys_choose_a_row() {
    let mut t = one(100);
    assert_eq!(chosen(&t), []);
    t.click("file2");
    assert_eq!(chosen(&t), [2]);
    assert!(t.find(Role::ListBox).has_focus);
    for (key, to) in [
        (Key::Down, 3),
        (Key::Up, 2),
        (Key::Up, 1),
        (Key::Up, 0),
        (Key::Up, 0),
        (Key::PageDown, 5),
        (Key::PageDown, 10),
        (Key::PageUp, 5),
        (Key::End, 99),
        (Key::Down, 99),
        (Key::PageDown, 99),
        (Key::PageUp, 94),
        (Key::Home, 0),
        (Key::PageUp, 0),
    ] {
        assert!(t.key(key));
        assert_eq!(chosen(&t), [to], "{key:?}");
        assert!(is_visible(&t, to), "{key:?}");
        assert_eq!(
            t.read(|v| v.selection.get()),
            Some(t.read(|v| v.id(to as usize)))
        );
    }
    // Other keys and shortcuts go on.
    assert!(!t.key(Key::Char('x')));
    assert!(!t.key(with(Key::Down, SHIFT)));
    assert_eq!(chosen(&t), [0]);
}
#[test]
fn the_list_is_one_stop_of_tab() {
    let mut t = one(3);
    t.click("before");
    t.key(Key::Tab);
    assert!(t.find(Role::ListBox).has_focus);
    // Without a chosen row, the keys start at an end.
    t.key(Key::Up);
    assert_eq!(chosen(&t), [2]);
    t.update(|v, _| v.selection.clear());
    assert_eq!(chosen(&t), []);
    t.key(Key::Down);
    assert_eq!(chosen(&t), [0]);
}
#[test]
fn a_control_in_a_row_uses_its_click() {
    let mut t = one(3);
    t.click("file1");
    let first = |t: &TestUi<Files1>, text: &str| t.find_all(text)[0].center();
    let at = first(&t, "open");
    t.click_at(at);
    assert_eq!(chosen(&t), [1]);
    let at = first(&t, "menu");
    t.click_at(at);
    assert_eq!(chosen(&t), [1]);
}
#[test]
fn the_row_after_a_removed_one_is_chosen() {
    let mut t = one(10);
    t.click("file3");
    t.update(|v, _| drop(v.all.remove(3)));
    assert_eq!(chosen(&t), [4]);
    // Two at once, and others before them.
    t.update(|v, _| {
        v.all.insert(0, 50);
        drop(v.all.remove(4));
        drop(v.all.remove(4));
        drop(v.all.remove(1));
    });
    assert_eq!(chosen(&t), [6]);
    t.key(Key::End);
    assert_eq!(chosen(&t), [9]);
    t.update(|v, _| drop(v.all.remove(v.all.len() - 1)));
    assert_eq!(chosen(&t), [8]);
    // A filter hides it.
    t.update(|v, _| v.least.set(9));
    assert_eq!(chosen(&t), [50]);
    t.update(|v, _| v.least.set(0));
    assert_eq!(chosen(&t), [50]);
    t.update(|v, _| v.all.replace([], |n| *n));
    assert_eq!(t.read(|v| v.selection.get()), None);
    t.update(|v, _| _ = v.all.push(1));
    assert_eq!(chosen(&t), []);
}
#[test]
fn the_application_can_choose() {
    let mut t = one(100);
    t.update(|v, _| {
        // In the same step as the change of the rows.
        v.all.insert(1, 200);
        v.selection.set(Some(v.id(1)));
    });
    assert_eq!(chosen(&t), [200]);
    t.key(Key::Tab);
    t.key(Key::Tab);
    t.key(Key::Down);
    assert_eq!(chosen(&t), [1]);
    t.update(|v, _| v.selection.select(&v.all.get(80).unwrap()));
    assert_eq!(chosen(&t), []);
    t.key(Key::Down);
    assert_eq!(chosen(&t), [80]);
    assert!(is_visible(&t, 80));
}
#[test]
fn it_stays_after_a_rebuild() {
    let mut t = one(10);
    t.click("file2");
    t.window().rebuild();
    t.settle();
    assert_eq!(chosen(&t), [2]);
    t.key(Key::Down);
    assert_eq!(chosen(&t), [3]);
}
#[test]
fn shift_and_command_choose_several_rows() {
    let mut t = many(100);
    t.click("file1");
    click_with(&mut t, 3, SHIFT);
    assert_eq!(chosen(&t), [1, 2, 3]);
    // The start of the range stays.
    click_with(&mut t, 0, SHIFT);
    assert_eq!(chosen(&t), [0, 1]);
    click_with(&mut t, 4, command());
    assert_eq!(chosen(&t), [0, 1, 4]);
    let both = Modifiers {
        shift: true,
        ..command()
    };
    click_with(&mut t, 3, both);
    assert_eq!(chosen(&t), [0, 1, 3, 4]);
    click_with(&mut t, 1, command());
    assert_eq!(chosen(&t), [0, 3, 4]);
    t.click("file2");
    assert_eq!(chosen(&t), [2]);

    t.key(with(Key::Down, SHIFT));
    t.key(with(Key::Down, SHIFT));
    assert_eq!(chosen(&t), [2, 3, 4]);
    t.key(with(Key::Up, SHIFT));
    assert_eq!(chosen(&t), [2, 3]);
    // Only the place of the keys moves, and shows.
    t.key(with(Key::Down, command()));
    assert_eq!(chosen(&t), [2, 3]);
    let active = |t: &TestUi<Files<MultiSelection>>| {
        let all = t.find_all(Role::Option);
        let active: Vec<_> = all.iter().filter(|o| o.is_active).collect();
        assert_eq!(active.len(), 1);
        active[0].name.clone()
    };
    assert!(active(&t).starts_with("file4"));
    t.key(with(Key::Char(' '), command()));
    assert_eq!(chosen(&t), [2, 3, 4]);
    t.key(with(Key::Char(' '), command()));
    assert_eq!(chosen(&t), [2, 3]);
    t.key(Key::Char(' '));
    assert_eq!(chosen(&t), [4]);

    assert!(t.key(with(Key::Char('a'), command())));
    assert_eq!(t.read(|v| v.selection.len()), 100);
    assert!(active(&t).starts_with("file4"));
    t.key(with(Key::End, SHIFT));
    assert_eq!(t.read(|v| v.selection.len()), 96);
    assert!(is_visible(&t, 99));
    t.key(Key::Home);
    assert_eq!(chosen(&t), [0]);
    assert_eq!(t.read(|v| v.selection.get().len()), 1);
}
#[test]
fn removed_rows_leave_a_selection_of_many() {
    let mut t = many(20);
    t.click("file1");
    click_with(&mut t, 3, SHIFT);
    t.update(|v, _| drop(v.all.remove(2)));
    assert_eq!(chosen(&t), [1, 3]);
    // The active one goes, and another is still chosen.
    t.update(|v, _| drop(v.all.remove(2)));
    assert_eq!(chosen(&t), [1]);
    t.update(|v, _| drop(v.all.remove(1)));
    assert_eq!(chosen(&t), [4]);
    t.update(|v, _| {
        v.selection
            .set((0..5).map(|at| v.id(at)).collect::<Vec<_>>())
    });
    assert_eq!(chosen(&t), [0, 4, 5, 6, 7]);
    t.update(|v, _| v.least.set(6));
    assert_eq!(chosen(&t), [6, 7]);
    assert_eq!(t.read(|v| v.selection.len()), 2);
}
/// A model that is a vector: the rows with whether they are chosen, the active one and the start.
#[test]
fn random_steps_are_like_a_vector() {
    for seed in 0..40 {
        let r = &mut Random(seed);
        let is_measured = seed % 2 == 1;
        let files = Files {
            is_measured,
            is_direct: seed % 4 > 1,
            ..Files::new(40, MultiSelection::new())
        };
        let mut t = TestUi::new(files, [400., 300.]);
        t.click("file0");
        let mut rows: Vec<(u32, bool)> = (0..40).map(|n| (n, n == 0)).collect();
        let (mut active, mut anchor, mut next) = (Some(0u32), Some(0u32), 100);
        for step in 0..60 {
            let place =
                |rows: &[(u32, bool)], n: Option<u32>| rows.iter().position(|row| Some(row.0) == n);
            let kind = r.below(6);
            if kind < 4 && !rows.is_empty() {
                let last = rows.len() - 1;
                let now = place(&rows, active);
                let (key, to) = match r.below(4) {
                    0 => (Key::Down, now.map_or(0, |at| (at + 1).min(last))),
                    1 => (Key::Up, now.map_or(last, |at| at.saturating_sub(1))),
                    2 => (Key::Home, 0),
                    _ => (Key::End, last),
                };
                let modifiers = [Modifiers::default(), SHIFT, command()][r.below(3) as usize];
                assert!(t.key(with(key, modifiers)));
                if modifiers == SHIFT {
                    let start = place(&rows, anchor).or(now).unwrap_or(to);
                    anchor = anchor.or(active);
                    for (at, row) in rows.iter_mut().enumerate() {
                        row.1 = (start.min(to)..=start.max(to)).contains(&at);
                    }
                } else if modifiers == Modifiers::default() {
                    rows.iter_mut()
                        .enumerate()
                        .for_each(|(at, row)| row.1 = at == to);
                    anchor = Some(rows[to].0);
                }
                active = Some(rows[to].0);
                let visible = is_visible(&t, rows[to].0);
                assert!(visible, "seed {seed} step {step}");
            } else if r.below(2) == 0 {
                let at = r.below(rows.len() as u32 + 1) as usize;
                t.update(|v, _| _ = v.all.insert(at, next));
                rows.insert(at, (next, false));
                next += 1;
            } else if !rows.is_empty() {
                let at = r.below(rows.len() as u32) as usize;
                let at = if r.below(2) == 0 {
                    place(&rows, active).unwrap_or(at)
                } else {
                    at
                };
                t.update(|v, _| drop(v.all.remove(at)));
                let gone = rows.remove(at);
                anchor = anchor.filter(|n| *n != gone.0);
                if active == Some(gone.0) {
                    let next = at.min(rows.len().saturating_sub(1));
                    active = rows.get(next).map(|row| row.0);
                }
                if gone.1
                    && !rows.iter().any(|row| row.1)
                    && let Some(at) = place(&rows, active)
                {
                    rows[at].1 = true;
                    anchor = active;
                }
            }
            let mut wanted: Vec<_> = rows.iter().filter(|row| row.1).map(|row| row.0).collect();
            let shown = chosen(&t);
            let what = format!("seed {seed} step {step}");
            let find = |n: &u32| t.read(|v| v.id(place(&rows, Some(*n)).unwrap()));
            assert_eq!(
                t.read(|v| v.selection.active()),
                active.map(|n| find(&n)),
                "{what}"
            );
            assert_eq!(t.read(|v| v.selection.len()), wanted.len(), "{what}");
            wanted.retain(|n| t.has(&format!("file{n}")));
            assert_eq!(shown, wanted, "{what}");
        }
    }
}

struct Page {
    scroll: ScrollHandle,
    wide: ScrollHandle,
    text: Value<String>,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.scroll()
            .height(100.)
            .scroll_handle(&self.scroll)
            .show(|ui| {
                ui.button("top").on_click(|_, _| {});
                ui.scroll()
                    .axes(crate::ScrollAxes::Horizontal)
                    .scroll_handle(&self.wide)
                    .show(|ui| {
                        ui.row().width(2000.).show(|ui| {
                            ui.button("wide").on_click(|_, _| {});
                        });
                    });
                ui.text_input(&self.text);
                ui.column().height(1000.).show(|_| {});
            });
    }
}
#[test]
fn keys_scroll_the_area_around_the_focus() {
    let page = Page {
        scroll: ScrollHandle::new(),
        wide: ScrollHandle::new(),
        text: Value::new(String::new()),
    };
    let mut t = TestUi::new(page, [400., 300.]);
    let y = |t: &TestUi<Page>| t.read(|v| v.scroll.offset()[1]);
    // Nothing has the focus.
    assert!(!t.key(Key::PageDown));
    t.click("top");
    assert!(t.key(Key::PageDown));
    assert_eq!(y(&t), 100.);
    assert!(t.key(Key::Down));
    assert_eq!(y(&t), 140.);
    assert!(t.key(Key::Up));
    assert!(t.key(Key::PageUp));
    assert_eq!(y(&t), 0.);
    assert!(!t.key(Key::Up));
    assert!(!t.key(Key::Right));
    assert!(t.key(Key::End));
    assert!(t.read(|v| v.scroll.is_at_end()));
    assert!(t.key(Key::Home));
    assert_eq!(y(&t), 0.);
    // The inner area only takes the keys of its axis.
    t.click("wide");
    assert!(t.key(Key::Right));
    assert_eq!(t.read(|v| v.wide.offset()), [40., 0.]);
    assert!(t.key(Key::Down));
    assert_eq!(y(&t), 40.);
}

struct Task {
    name: &'static str,
    is_done: Value<bool>,
    size: Value<u32>,
}
struct Tasks {
    rows: ListValue<Task>,
    selection: Selection,
}
impl View for Tasks {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.list(&self.rows, 24., |ui| {
            ui.row().gap(8.).show(|ui| {
                ui.add(|_, task| checkbox(&task.is_done, task.name));
                ui.add(|_, task| select(&task.size).option(1, "Small").option(2, "Large"));
                ui.text(|_, task, out| out.push(&format!("about {}", task.name)));
            });
        })
        .selection(&self.selection)
        .height(200.);
    }
}
#[test]
fn a_row_can_have_controls() {
    let task = |name| Task {
        name,
        is_done: Value::new(false),
        size: Value::new(1),
    };
    let rows = ListValue::new(["a", "b", "c"].map(task));
    let selection = Selection::new();
    let mut t = TestUi::new(
        Tasks {
            rows: rows.clone(),
            selection: selection.clone(),
        },
        [400., 300.],
    );
    let done = || rows.with(|r| r.iter().map(|t| t.is_done.get()).collect::<Vec<_>>());
    t.click((Role::CheckBox, "b"));
    assert_eq!(done(), [false, true, false]);
    // The control used the click.
    assert_eq!(selection.get(), None);
    t.click("about c");
    assert_eq!(selection.get(), Some(Row::id(&rows.get(2).unwrap())));

    // Each row has a select with a state of its own, which moves with the row.
    t.click(Find::text("Small").nth(1));
    assert!(t.has("Large"));
    rows.move_row(1, 0);
    t.settle();
    t.click("Large");
    let sizes = rows.with(|r| r.iter().map(|t| t.size.get()).collect::<Vec<_>>());
    assert_eq!(sizes, [2, 1, 1]);
    assert_eq!(
        t.find_all(Role::ComboBox).len() + t.find_all(Role::Button).len(),
        3
    );
}
