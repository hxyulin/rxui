//! A table with pointer and keys, and what a change costs.
use crate::controls::{RowSelection, Sort, Width, table};
use crate::{
    Align, Binding, Find, Key, LazyList, ListValue, MultiSelection, Role, Row, RowSource,
    Selection, TestUi, Ui, Value, View,
};
use std::{cell::RefCell, rc::Rc, time::Duration};

#[derive(Clone, Debug, PartialEq)]
struct File {
    name: String,
    size: u32,
}
type Order = Option<Sort<&'static str>>;
struct Page {
    files: ListValue<File>,
    sort: Value<Order>,
    widths: [Value<f32>; 2],
    chosen: RowSelection,
    log: Rc<RefCell<Vec<String>>>,
    refuses: bool,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let sort = self.sort.clone();
        let files = self.files.derive_list(move |rows| {
            let Some(sort) = sort.get() else {
                return;
            };
            match sort.column {
                "name" => rows.sort_by(|a, b| a.name.cmp(&b.name)),
                _ => rows.sort_by_key(|file| file.size),
            }
            if sort.is_descending {
                rows.reverse();
            }
        });
        let [name, date] = &self.widths;
        let mut files = table(&files, 20.)
            .column("name", "Name", Width::pixels(name), |_, file, out| {
                out.push(&file.name)
            })
            .column("size", "Size", Width::fill(100.), |_, file, out| {
                write!(out, "{}", file.size)
            })
            .align(Align::End)
            .column_with("delete", "Delete", Width::pixels(date), |ui| {
                ui.button("Delete").on_click(|this: &mut Self, file, _| {
                    this.log.borrow_mut().push(format!("delete {}", file.name));
                });
            })
            .unsorted()
            .sort(&self.sort)
            .selection(self.chosen.clone())
            .search_by(|file| file.name.clone())
            .on_commit(ui, |this, (key, width), _| {
                this.log.borrow_mut().push(format!("{key} {width}"));
            })
            .on_open(ui, |this, row, _| {
                let file = this.files.get(row).expect("it is there");
                this.log.borrow_mut().push(format!("open {}", file.name));
            });
        if self.refuses {
            files = files.on_propose(ui, |this, sort, _| {
                let column = sort.map(|sort| sort.column);
                this.log.borrow_mut().push(format!("sort {column:?}"));
            });
        }
        ui.add(files).accessibility_label("Files");
    }
}
fn page(chosen: RowSelection, refuses: bool) -> TestUi<Page> {
    let names = ["beta", "alpha", "gamma", "albatross"].into_iter();
    let names = names
        .map(String::from)
        .chain((4..1000).map(|i| format!("file {i}")));
    let files = names.zip([30, 10, 20].into_iter().chain(100..));
    let page = Page {
        files: files.map(|(name, size)| File { name, size }).collect(),
        sort: Value::new(None),
        widths: [Value::new(120.), Value::new(80.)],
        chosen,
        log: Rc::default(),
        refuses,
    };
    TestUi::new(page, [400., 300.])
}
fn one() -> (Selection, TestUi<Page>) {
    let chosen = Selection::new();
    let page = page((&chosen).into(), false);
    (chosen, page)
}
fn log(t: &TestUi<Page>) -> String {
    t.read(|p| p.log.take()).join(", ")
}
/// The first names on the screen.
fn names(t: &TestUi<Page>, count: usize) -> String {
    let cells = t.find_all(Role::TableCell).into_iter();
    let mut cells: Vec<_> = cells.filter(|c| c.rect[0] == 0.).collect();
    cells.sort_by(|a, b| a.rect[1].total_cmp(&b.rect[1]));
    let names = cells.into_iter().take(count).map(|c| c.text);
    names.collect::<Vec<_>>().join(" ")
}
fn head(name: &str) -> Find {
    Find::from((Role::ColumnHeader, name))
}

#[test]
fn a_header_sorts_in_three_steps() {
    let (_, mut t) = one();
    assert_eq!(names(&t, 3), "beta alpha gamma");
    t.click(head("Name"));
    assert_eq!(names(&t, 3), "albatross alpha beta");
    assert_eq!(t.find(head("Name")).value, "ascending");
    t.click(head("Name"));
    assert_eq!(
        (names(&t, 1), t.find(head("Name")).value.as_str()),
        ("gamma".into(), "descending")
    );
    t.click(head("Name"));
    assert_eq!(
        (names(&t, 1), t.find(head("Name")).value.as_str()),
        ("beta".into(), "")
    );
    t.click(head("Delete"));
    assert!(t.read(|p| p.sort.get()).is_none());
    // The application can refuse.
    let mut t = page((&Selection::new()).into(), true);
    t.click(head("Size"));
    assert_eq!(
        (names(&t, 1), log(&t)),
        ("beta".into(), "sort Some(\"size\")".into())
    );
}
#[test]
fn cells_stand_below_their_headers() {
    let (_, t) = one();
    let cells = t.find_all(Role::TableCell);
    for (at, name) in ["Name", "Size", "Delete"].into_iter().enumerate() {
        let head = t.find(head(name)).rect;
        assert_eq!(
            [head[0], head[2]],
            [cells[at].rect[0], cells[at].rect[2]],
            "{name}"
        );
    }
    assert_eq!(t.find(head("Size")).rect, [120., 0., 200., 28.]);
    assert_eq!(t.find(Role::Table).name, "Files");
    // A line of 18 in the middle of a row of 20.
    assert_eq!(cells[0].rect[1], 28. + 1.);
}
#[test]
fn an_edge_moves_with_the_pointer_and_with_keys() {
    let (_, mut t) = one();
    let edge = |name: &str| Find::from((Role::Splitter, name));
    t.drag(edge("Name"), [30., 0.]);
    assert_eq!(
        (t.find(head("Name")).rect[2], log(&t)),
        (150., "name 150".into())
    );
    // The last column is at the right, so its left edge moves.
    t.drag(edge("Delete"), [-20., 0.]);
    assert_eq!(
        (t.find(head("Delete")).rect[2], log(&t)),
        (100., "delete 100".into())
    );
    // It gets no smaller than this, and nothing was sorted.
    t.drag(edge("Name"), [-300., 0.]);
    assert_eq!(
        (t.find(head("Name")).rect[2], log(&t)),
        (40., "name 40".into())
    );
    assert!(t.read(|p| p.sort.get()).is_none());
    // Escape brings the old width back.
    let at = t.find(edge("Name")).center();
    t.window().pointer_moved(at);
    t.window().pointer_pressed(crate::PointerButton::Primary);
    t.window().pointer_moved([at[0] + 50., at[1]]);
    t.settle();
    assert_eq!(t.find(head("Name")).rect[2], 90.);
    t.key(Key::Escape);
    t.window().pointer_released(crate::PointerButton::Primary);
    t.settle();
    assert_eq!(
        (t.find(head("Name")).rect[2], log(&t)),
        (40., String::new())
    );
    t.key(Key::Right.with_shift());
    assert_eq!(
        (t.find(head("Name")).rect[2], log(&t)),
        (48., "name 48".into())
    );
}
#[test]
fn cancelling_a_column_resize_restores_the_width_without_committing() {
    let (_, mut t) = one();
    let [x, y] = t.find((Role::Splitter, "Name")).center();
    t.window().pointer_moved([x, y]);
    t.window().pointer_pressed(crate::PointerButton::Primary);
    t.window().pointer_moved([x + 50., y]);
    t.settle();
    assert_eq!(t.find(head("Name")).rect[2], 170.);
    t.window().pointer_cancelled(crate::PointerButton::Primary);
    t.settle();
    assert_eq!(t.find(head("Name")).rect[2], 120.);
    assert_eq!(log(&t), "");
}

#[test]
fn the_headers_are_one_stop_and_the_rows_another() {
    let (chosen, mut t) = one();
    let focused = |t: &TestUi<Page>| t.focused().map(|e| e.name);
    t.key(Key::Tab);
    assert_eq!(focused(&t).as_deref(), Some("Name"));
    t.key(Key::Right);
    t.key(Key::Right);
    assert_eq!(focused(&t).as_deref(), Some("Delete"));
    t.key(Key::Home);
    t.key(Key::Enter);
    assert_eq!(names(&t, 1), "albatross");
    t.key(Key::Tab);
    assert_eq!(focused(&t).as_deref(), Some("Files"));
    t.key(Key::Down);
    t.key(Key::Down);
    t.key(Key::Enter);
    assert_eq!(log(&t), "open alpha");
    assert!(chosen.get().is_some());
    t.key(Key::Tab.with_shift());
    assert_eq!(focused(&t).as_deref(), Some("Delete"));
    t.key(Key::Tab.with_shift());
    assert_ne!(focused(&t).as_deref(), Some("Name"));
}
#[test]
fn typing_finds_a_row() {
    let (chosen, mut t) = one();
    t.click("gamma");
    let name = |t: &TestUi<Page>| {
        let row = chosen.get().expect("a row is chosen");
        t.read(|p| p.files.get(row).expect("it is there").name.clone())
    };
    t.key(Key::Char('a'));
    assert_eq!(name(&t), "albatross");
    t.key(Key::Char('a'));
    assert_eq!(name(&t), "alpha");
    t.advance(Duration::from_secs(2));
    for letter in "file 9".chars() {
        t.key(Key::Char(letter));
    }
    assert_eq!(name(&t), "file 9");
    t.key(Key::Char('9'));
    assert_eq!(name(&t), "file 99");
    assert!(t.has("file 99"), "it scrolls there");
}
#[test]
fn several_rows_can_be_chosen_and_a_button_chooses_none() {
    let many = MultiSelection::new();
    let mut t = page((&many).into(), false);
    t.click("beta");
    t.key(Key::Down.with_shift());
    assert_eq!(many.len(), 2);
    t.click(Find::from((Role::Button, "Delete")).nth(2));
    assert_eq!((many.len(), log(&t)), (2, "delete gamma".into()));
    t.window().set_modifiers(Default::default());
    t.double_click("gamma");
    assert_eq!((many.len(), log(&t)), (1, "open gamma".into()));
    t.key(Key::Char('b'));
    let active = many.active().and_then(|row| t.read(|p| p.files.get(row)));
    assert_eq!(
        active.map(|file| file.name.clone()).as_deref(),
        Some("beta")
    );
}
#[test]
fn a_narrow_window_scrolls_headers_and_rows_together() {
    let (_, mut t) = one();
    t.resize([200., 300.]);
    assert_eq!(t.find(head("Size")).rect[2], 100.);
    t.scroll("beta", [50., 0.]);
    assert_eq!(
        [t.find(head("Name")).rect[0], t.find("beta").rect[0]],
        [-50., -50.]
    );
    t.scroll("beta", [0., 40.]);
    assert_eq!(
        [t.find(head("Name")).rect[1], t.find("gamma").rect[1]],
        [0., 28. + 1.]
    );
}
#[test]
fn a_change_runs_only_its_bindings() {
    let (_, mut t) = one();
    #[cfg(debug_assertions)]
    t.window().set_checks(false);
    t.frame();
    let id = t.read(|p| Row::id(&p.files.get_at(0).expect("it is there")));
    t.read(|p| p.files.update(id, |file| file.size = 31));
    let one = t.frame();
    assert_eq!(
        (one.parts, one.bindings, one.laid_out),
        (1, 4, 0),
        "{one:?}"
    );
    t.read(|p| p.widths[0].set(130.));
    let moved = t.frame();
    // One for each row that exists, one for the header and two for the width of all columns.
    let rows = moved.bindings - 3;
    assert!(moved.parts == 0 && (15..=22).contains(&rows), "{moved:?}");
}

struct Numbers;
impl RowSource for Numbers {
    type Item = u64;
    fn len(&self) -> usize {
        1_000_000
    }
    fn key(&self, at: usize) -> u64 {
        at as u64
    }
    fn row(&self, at: usize) -> u64 {
        at as u64
    }
}
struct Lazy(LazyList<Numbers>, Value<f32>, Selection, Value<Option<()>>);
impl View for Lazy {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let width = Binding::from(&self.1).on_propose(ui, |_, _, _| {});
        ui.dialog(&self.3, |this, (), ui| {
            ui.add(table(&this.0, 20.).column(
                (),
                "In a dialog",
                Width::fixed(200.),
                |_, n, out| write!(out, "d{}", **n),
            ))
            .height(100.);
        });
        ui.add(
            table(&self.0, 20.)
                .column(0, "Number", Width::pixels(width), |_, n, out| {
                    write!(out, "{}", **n)
                })
                .selection(&self.2),
        );
    }
}
#[test]
fn rows_can_be_made_when_they_show_and_a_width_can_be_refused() {
    let rows = LazyList::new(Numbers);
    let (width, dialog) = (Value::new(100.), Value::new(Some(())));
    let mut t = TestUi::new(Lazy(rows, width, Selection::new(), dialog), [300., 300.]);
    assert!(t.has("0") && t.has("d3") && !t.has("d30"));
    t.key(Key::Escape);
    t.drag((Role::Splitter, "Number"), [30., 0.]);
    assert_eq!(t.find(head("Number")).rect[2], 100.);
}

#[test]
fn moving_headers_moves_the_cells_by_key() {
    struct Files {
        rows: ListValue<File>,
        keys: Value<Vec<u8>>,
    }
    impl View for Files {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.part(|this, ui| {
                ui.add(
                    table(&this.rows, 24.)
                        .column(1, "Name", Width::fixed(100.), |_, r, out| out.push(&r.name))
                        .column(2, "Size", Width::fixed(100.), |_, r, out| {
                            write!(out, "{}", r.size)
                        })
                        .column_order(&this.keys.get())
                        .on_reorder(ui, |this, keys, _| this.keys.set(keys)),
                );
            });
        }
    }
    let files = Files {
        rows: [File {
            name: "demo".into(),
            size: 7,
        }]
        .into_iter()
        .collect(),
        keys: Value::default(),
    };
    let mut t = TestUi::new(files, [300., 200.]);
    t.key(Key::Tab);
    assert!(t.key(Key::Right.with_alt()));
    assert_eq!(t.read(|f| f.keys.get()), [2, 1]);
    assert!(t.find("7").rect[0] < t.find("demo").rect[0]);
    assert!(t.drag_onto((Role::ColumnHeader, "Size"), (Role::ColumnHeader, "Name")));
    assert_eq!(t.read(|f| f.keys.get()), [1, 2]);
    assert!(t.find("demo").rect[0] < t.find("7").rect[0]);
}

#[test]
fn the_header_background_is_local_to_one_table() {
    let rows: ListValue<String> = ["item".to_owned()].into_iter().collect();
    let mut t = super::testing::page(move |ui| {
        for title in ["Custom", "Default"] {
            let grid =
                table(&rows, 24.).column(0, title, Width::fill(100.), |_, row, out| out.push(row));
            let grid = if title == "Custom" {
                grid.header_background(crate::Color::rgb(255, 0, 255))
            } else {
                grid
            };
            ui.add(grid).height(100.).fill_width();
        }
    });
    let picture = t.picture(1.);
    let magenta = [255, 0, 255, 255];
    assert_eq!(picture.pixel([200, 8]), magenta);
    assert_ne!(picture.pixel([200, 48]), magenta);
    assert_ne!(picture.pixel([200, 108]), magenta);
}
