use super::{Test, layout::Random};
use crate::{ListValue, RowUi, Selection, Ui, Value, View, scene::Color};

enum Item {
    Group(String),
    Param { name: String, value: Value<i32> },
    Hidden,
}
fn group(name: &str) -> Item {
    Item::Group(name.into())
}
fn param(name: &str, value: i32) -> Item {
    Item::Param {
        name: name.into(),
        value: Value::new(value),
    }
}
struct Panel {
    items: ListValue<Item>,
    selection: Selection,
    is_list: bool,
    prefix: String,
    clicked: Value<String>,
}
impl Panel {
    fn rows(&self, ui: &mut RowUi<'_, Self, Item>) {
        ui.variant(
            |item| matches!(item, Item::Group(_)),
            |ui| {
                ui.text(|_, item, out| match &**item {
                    Item::Group(name) => out.push(name),
                    _ => unreachable!("another variant"),
                })
                .on_click(|this, _, _| this.clicked.set("group".into()));
            },
        );
        let prefix = self.prefix.clone();
        ui.variant(
            |item| matches!(item, Item::Param { .. }),
            |ui| {
                ui.row()
                    .bind_background(|this, item| match this.selection.is_selected(item) {
                        true => Color::theme(1),
                        false => Color::NONE,
                    })
                    .show(|ui| {
                        ui.label(prefix);
                        ui.text(|_, item, out| match &**item {
                            Item::Param { name, .. } => out.push(name),
                            _ => unreachable!("another variant"),
                        });
                        ui.text(|_, item, out| match &**item {
                            Item::Param { value, .. } => out.number(value.get().into(), 0),
                            _ => unreachable!("another variant"),
                        });
                        ui.button("+").on_click(|this, item, _| {
                            this.selection.select(item);
                        });
                    });
            },
        );
        if self.is_list {
            ui.label("hidden");
        }
    }
}
impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        if self.is_list {
            ui.list(&self.items, 20., |ui| self.rows(ui)).height(200.);
        } else {
            ui.each(&self.items, |ui| self.rows(ui));
        }
    }
}
fn panel(items: impl IntoIterator<Item = Item>, is_list: bool) -> (Test<Panel>, ListValue<Item>) {
    let items = ListValue::from_iter(items);
    let t = Test::new(Panel {
        items: items.clone(),
        selection: Selection::new(),
        is_list,
        prefix: "-".into(),
        clicked: Value::default(),
    });
    (t, items)
}

#[test]
fn each_kind_of_row_has_its_template() {
    let (mut t, items) = panel(
        [group("G"), param("a", 1), Item::Hidden, param("b", 2)],
        false,
    );
    assert_eq!(t.screen.text(), "G -a1 + -b2 +");
    let value = items.with(|rows| match &*rows[3] {
        Item::Param { value, .. } => value.clone(),
        _ => unreachable!("it is a param"),
    });
    value.set(5);
    assert_eq!(t.frame().bindings, 1);
    assert_eq!(t.screen.text(), "G -a1 + -b5 +");
    // The same row becomes another kind, and back.
    items.set_at(1, group("H"));
    items.set_at(2, param("c", 3));
    assert_eq!(t.text(), "G H -c3 + -b5 +");
    t.compare_with_new("other kinds");
    items.set_at(3, Item::Hidden);
    items.move_row(2, 0);
    assert_eq!(t.text(), "-c3 + G H");
    t.compare_with_new("a row without elements");
    t.click("H");
    assert_eq!(t.view.read(|v| v.clicked.get()), "group");
    // Only the row that gets the selection reads it.
    t.click("+");
    assert_eq!(t.frame().bindings, 1);
}
#[test]
fn another_template_of_one_kind_keeps_the_rows() {
    for is_list in [false, true] {
        let (mut t, _) = panel([group("G"), param("a", 1), param("b", 2)], is_list);
        let e = t.find("a");
        t.view.update(|v, _| v.prefix = "*".into());
        t.window.rebuild();
        assert_eq!(t.text(), "G *a1 + *b2 +");
        assert_eq!(t.find("a"), e);
        t.compare_with_new("another prefix");
    }
}
#[test]
fn kinds_stay_right_after_many_changes() {
    for is_list in [false, true] {
        let mut random = Random(7);
        let (mut t, items) = panel((0..30).map(|i| param(&format!("p{i}"), i)), is_list);
        for step in 0..300 {
            let len = items.len();
            let at = random.below(len.max(1) as u32) as usize;
            let new = match random.below(3) {
                0 => group(&format!("g{step}")),
                1 => param(&format!("n{step}"), step),
                _ => Item::Hidden,
            };
            match random.below(5) {
                0 => {
                    items.insert(at.min(len), new);
                }
                1 if len > 0 => {
                    items.remove_at(at);
                }
                2 | 3 if len > 0 => items.set_at(at, new),
                4 if len > 0 => items.move_row(at, random.below(len as u32) as usize),
                _ => {
                    items.push(new);
                }
            }
            if random.below(3) == 0 {
                t.frame();
                t.compare_with_new(&format!("step {step}"));
            }
        }
    }
}
