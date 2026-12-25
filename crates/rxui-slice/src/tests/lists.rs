use super::{Test, logged};
use crate::{
    Find, Key, ListValue, Place, PointerButton, Role, Row, Selection, TestUi, Ui, Value, View,
    derive_list, scene::Paint, tree::Kind,
};
use std::fmt::Write;

pub(super) struct Signal {
    pub name: String,
    pub voltage: Value<f64>,
}
pub(super) fn signal(name: &str, voltage: f64) -> Signal {
    Signal {
        name: name.to_owned(),
        voltage: Value::new(voltage),
    }
}
struct Panel {
    signals: ListValue<Signal>,
    selection: Selection,
    filter: Value<String>,
    clicked: Value<String>,
}
impl Panel {
    fn new(names: &[&str]) -> Self {
        Self {
            signals: ListValue::new(names.iter().map(|n| signal(n, 1.))),
            selection: Selection::new(),
            filter: Value::default(),
            clicked: Value::default(),
        }
    }
}
impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.each(&self.signals, |ui| {
            ui.row()
                .gap(8.)
                .bind_background(|this, signal| match this.selection.is_selected(signal) {
                    true => Paint::theme(1),
                    false => Paint::NONE,
                })
                .show(|ui| {
                    ui.text(|_, signal, out| out.push(&signal.name)).width(80.);
                    ui.text(|_, signal, out| {
                        out.number(signal.voltage.get(), 1)?;
                        out.push("V")
                    })
                    .width(80.);
                    ui.button("+").on_click(|this, signal, _| {
                        this.clicked.set(signal.name.clone());
                        this.selection.select(Some(Row::id(signal)));
                    });
                });
        });
        ui.label(&self.clicked);
    }
}
fn panel(names: &[&str]) -> (Test<Panel>, ListValue<Signal>) {
    let t = Test::new(Panel::new(names));
    let list = t.view.peek(|v| v.signals.clone());
    (t, list)
}

#[test]
fn rows_follow_the_list() {
    let (mut t, list) = panel(&["a", "b", "c"]);
    assert_eq!(t.screen.text(), "a 1.0V + b 1.0V + c 1.0V +");
    list.insert(1, signal("x", 2.));
    let frame = t.frame();
    // Three bindings for the new row, and none for the others.
    assert_eq!((frame.bindings, frame.parts), (3, 1));
    t.compare_with_new("insert");
    list.remove(0);
    list.push(signal("y", 3.));
    list.move_row(0, 2);
    assert_eq!(t.frame().bindings, 3);
    assert_eq!(t.screen.text(), "b 1.0V + c 1.0V + x 2.0V + y 3.0V +");
    t.compare_with_new("remove, push and move");
    list.set(1, signal("new", 4.));
    assert_eq!(t.frame().bindings, 3);
    assert_eq!(t.screen.text(), "b 1.0V + new 4.0V + x 2.0V + y 3.0V +");
    t.compare_with_new("set");
}
#[test]
fn one_value_of_a_row_runs_one_binding() {
    let (mut t, list) = panel(&["a", "b", "c"]);
    list.get(1).unwrap().voltage.set(9.);
    let frame = t.frame();
    assert_eq!((frame.bindings, frame.laid_out, frame.texts), (1, 0, 1));
    assert_eq!(t.screen.text(), "a 1.0V + b 9.0V + c 1.0V +");
}
#[test]
fn a_row_can_go_while_its_value_changes() {
    let (mut t, list) = panel(&["a", "b", "c"]);
    let row = list.get(1).unwrap();
    row.voltage.set(5.);
    list.remove(1);
    row.voltage.set(6.);
    assert_eq!(t.frame().bindings, 0);
    assert_eq!(t.screen.text(), "a 1.0V + c 1.0V +");
    row.voltage.set(7.);
    assert_eq!(t.frame().bindings, 0);
    // A row that comes and goes in one frame never shows.
    list.push(signal("d", 1.));
    list.remove(2);
    assert_eq!(t.text(), "a 1.0V + c 1.0V +");
    t.compare_with_new("after removal");
}
#[test]
fn a_reused_slot_starts_new() {
    let (mut t, list) = panel(&["a", "b", "c"]);
    let old = list.get(1).unwrap();
    let selection = t.view.peek(|v| v.selection.clone());
    t.click("b");
    selection.select(Some(Row::id(&old)));
    t.frame();
    let place = t.find("b");
    assert!(t.window.tree.has(place, crate::tree::flag::HOVER));
    list.remove(1);
    list.insert(1, signal("new", 2.));
    // The pointer is not over the new row while it has no size yet, so look before the frame
    // finds it again.
    t.window.pointer_left();
    t.frame();
    assert_eq!(t.find("new"), place, "the elements are used again");
    assert!(!t.window.tree.has(place, crate::tree::flag::HOVER));
    // The new row is not selected, although it uses the slot of the old one.
    assert_eq!(
        selection.get().and_then(|id| list.find(id)).map(|_| ()),
        None
    );
    assert!(t.screen.shown().iter().all(|s| s.color != Paint::theme(1)));
    old.voltage.set(8.);
    let frame = t.frame();
    assert_eq!((frame.bindings, frame.instances), (0, 0));
    list.get(1).unwrap().voltage.set(3.);
    assert_eq!(t.frame().bindings, 1);
    assert_eq!(t.screen.text(), "a 1.0V + new 3.0V + c 1.0V +");
}
#[test]
fn a_selection_updates_two_rows() {
    let names: Vec<_> = (0..12).map(|i| format!("r{i}")).collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let (mut t, list) = panel(&names);
    let selection = t.view.peek(|v| v.selection.clone());
    selection.select(Some(Row::id(&list.get(2).unwrap())));
    assert_eq!(t.frame().bindings, 1);
    selection.select(Some(Row::id(&list.get(7).unwrap())));
    let frame = t.frame();
    assert_eq!((frame.bindings, frame.laid_out), (2, 0));
    t.compare_with_new("selection");
    // Its background is drawn before its text, and before the row after it.
    let shown = t.screen.shown();
    let boxed = shown.iter().position(|s| s.color == Paint::theme(1));
    assert_eq!(shown[boxed.unwrap() + 1].glyph, 'r');
    assert_eq!(shown[boxed.unwrap() + 2].glyph, '7');
}
#[test]
fn two_views_of_one_list_have_two_selections() {
    struct Half(ListValue<u32>, Selection, Selection, Value<f32>);
    impl View for Half {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.part(|this, ui| {
                let gap = this.3.get();
                ui.each(&this.0, |ui| {
                    ui.row()
                        .gap(gap)
                        .bind_background(|this, row| {
                            match (this.1.is_selected(row), this.2.is_selected(row)) {
                                (true, _) => Paint::theme(1),
                                (_, true) => Paint::theme(2),
                                _ => Paint::NONE,
                            }
                        })
                        .show(|ui| {
                            ui.text(|_, n, out| write!(out, "{}", **n));
                        });
                });
            });
        }
    }
    let list = ListValue::new(0..50);
    let half = || {
        Half(
            list.clone(),
            Selection::new(),
            Selection::new(),
            Value::new(1.),
        )
    };
    let (mut a, mut b) = (Test::new(half()), Test::new(half()));
    let id = |at: usize| Some(Row::id(&list.get(at).unwrap()));
    let colored = |t: &Test<Half>, n: u32| {
        let shown = t.screen.shown();
        shown.iter().filter(|s| s.color == Paint::theme(n)).count()
    };
    let (first, second, gap) = a.view.peek(|v| (v.1.clone(), v.2.clone(), v.3.clone()));
    first.select(id(3));
    assert_eq!((a.frame().bindings, b.frame().bindings), (1, 0));
    // Both selections of one list work, and a hidden or missing row costs nothing.
    second.select(id(5));
    first.select(id(4));
    assert_eq!(a.frame().bindings, 3);
    assert_eq!((colored(&a, 1), colored(&a, 2), colored(&b, 1)), (1, 1, 0));
    // The list keeps its selections when its template is replaced or its rows change.
    for i in 0..30 {
        gap.set(i as f32);
        list.move_row(i % 7, i % 11);
        a.frame();
        first.select(id(i % 5));
        assert!(a.frame().bindings <= 2);
        a.compare_with_new("two selections");
    }
    assert!(first.followers() < 10);
    list.remove(29 % 5);
    a.frame();
    assert_eq!(colored(&a, 1), 0);
    first.select(None);
    assert_eq!(a.frame().bindings, 0);
}
#[test]
fn listeners_of_rows_see_the_current_row() {
    let (mut t, list) = panel(&["a", "b"]);
    list.set(0, signal("changed", 1.));
    t.frame();
    t.click("+");
    assert!(t.text().ends_with("changed"));
    list.remove(0);
    t.frame();
    t.click("+");
    assert!(t.text().ends_with("+ b"));
}

#[test]
fn a_filtered_list_keeps_rows() {
    struct Filtered(Panel);
    impl View for Filtered {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let filter = self.0.filter.clone();
            let found = derive_list(&self.0.signals, move |rows| {
                filter.with(|f| rows.retain(|r| r.name.contains(f.as_str())));
                rows.sort_by(|a, b| a.name.cmp(&b.name));
            });
            ui.each(&found, |ui| {
                ui.text(|_, s, out| write!(out, "{}={}", s.name, s.voltage.get()));
            });
        }
    }
    let mut t = Test::new(Filtered(Panel::new(&["pear", "apple", "peach", "plum"])));
    let (list, filter) = t.view.peek(|v| (v.0.signals.clone(), v.0.filter.clone()));
    assert_eq!(t.screen.text(), "apple=1 peach=1 pear=1 plum=1");
    let pear = t.find("pear=1");
    filter.set("pea".to_owned());
    let frame = t.frame();
    assert_eq!((frame.bindings, t.find("pear=1")), (0, pear));
    assert_eq!(t.screen.text(), "peach=1 pear=1");
    t.compare_with_new("filtered");
    // A value of a hidden row, and one of a shown row.
    list.get(1).unwrap().voltage.set(5.);
    assert_eq!(t.frame().bindings, 0);
    list.get(0).unwrap().voltage.set(5.);
    assert_eq!(t.text(), "peach=1 pear=5");
    list.push(signal("peanut", 2.));
    assert_eq!(t.text(), "peach=1 peanut=2 pear=5");
    filter.set(String::new());
    assert_eq!(t.text(), "apple=5 peach=1 peanut=2 pear=5 plum=1");
    t.compare_with_new("all again");
}
#[test]
fn replacing_all_rows_keeps_those_with_the_same_key() {
    struct Names(ListValue<(u32, &'static str)>);
    impl View for Names {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.each(&self.0, |ui| {
                ui.text(|_, row, out| out.push(row.1));
            });
        }
    }
    let list = ListValue::new([(1, "one"), (2, "two"), (3, "three")]);
    let mut t = Test::new(Names(list.clone()));
    let three = t.find("three");
    list.replace([(3, "three"), (4, "four"), (1, "uno")], |r| r.0);
    assert_eq!(t.frame().bindings, 2);
    assert_eq!(t.screen.text(), "three four uno");
    assert_eq!(t.find("three"), three);
    t.compare_with_new("replaced");
}
#[test]
fn parts_and_conditions_work_in_rows() {
    struct Mixed(ListValue<Signal>);
    impl View for Mixed {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.each(&self.0, |ui| {
                ui.row().show(|ui| {
                    ui.text(|_, s, out| out.push(&s.name));
                    ui.when(
                        |_, s| s.voltage.get() > 5.,
                        |_, s, ui| {
                            ui.label(" high ");
                            ui.label(&s.voltage).on_click({
                                let voltage = s.voltage.clone();
                                move |_, _| voltage.set(0.)
                            });
                        },
                    );
                    ui.part(|_, s, ui| {
                        for _ in 0..s.voltage.get() as usize % 4 {
                            ui.label("|");
                        }
                    });
                });
            });
        }
    }
    let list = ListValue::new([signal("a", 1.), signal("b", 6.)]);
    let mut t = Test::new(Mixed(list.clone()));
    assert_eq!(t.screen.text().replace(' ', ""), "a|bhigh6||");
    list.get(0).unwrap().voltage.set(7.);
    assert_eq!(t.text().replace(' ', ""), "ahigh7|||bhigh6||");
    t.compare_with_new("condition");
    t.click("7");
    list.remove(1);
    assert_eq!(t.text(), "a");
    list.set(0, signal("c", 2.));
    assert_eq!(t.text(), "c||");
    t.compare_with_new("set");
}
#[test]
fn functions_of_rows_capture_and_hear_all_events() {
    struct Palette(ListValue<u32>, Value<bool>, Value<String>);
    impl View for Palette {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.part(|this, ui| {
                let lit = if this.1.get() { 2 } else { 1 };
                let (color, unit) = (Paint::theme(lit), format!("u{lit}"));
                ui.each(&this.0, |ui| {
                    ui.row()
                        .bind_background(move |_, n| if **n == 1 { color } else { Paint::NONE })
                        .bind_width(move |_, _| 50. * lit as f32)
                        .on_hover(move |this, n, inside, _| {
                            this.2.update(|s| write!(s, "h{}{inside}", **n)).unwrap();
                        })
                        .on_pointer_down_capture(|this, n, e, cx| {
                            this.2
                                .update(|s| write!(s, "d{}@{}", **n, e.position[1]))
                                .unwrap();
                            cx.stop_propagation();
                        })
                        .on_wheel(|this, _, e, _| {
                            this.2.update(|s| write!(s, "w{}", e.delta[1])).unwrap();
                        })
                        .show(|ui| {
                            ui.text(move |_, n, out| write!(out, "{}{unit}", **n))
                                .on_pointer_down(|this, _, _, _| this.2.set("never".into()));
                        });
                });
            });
        }
    }
    let (second, log) = (Value::new(false), Value::<String>::default());
    let list = ListValue::new([0, 1]);
    let mut t = Test::new(Palette(list.clone(), second.clone(), log.clone()));
    let row = t.find("1u1");
    second.set(true);
    assert_eq!(t.text(), "0u2 1u2");
    assert_eq!(t.find("1u2"), row, "the rows stay");
    assert_eq!(t.screen.shown()[3].color, Paint::theme(2));
    t.window.pointer_moved([90., 25.]);
    t.window.pointer_moved([5., 25.]);
    t.window.pointer_pressed(crate::PointerButton::Primary);
    t.window.wheel([0., 3.]);
    list.set(1, 7);
    t.frame();
    t.window.wheel([0., 4.]);
    t.window.pointer_left();
    assert_eq!(log.get(), "h1trued1@25w3w4h7false");
}
#[test]
fn a_new_template_keeps_rows_of_the_same_structure() {
    struct Changing(ListValue<Signal>, Value<i32>);
    impl View for Changing {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.part(|this, ui| {
                let version = this.1.get();
                ui.each(&this.0, |ui| {
                    ui.row().gap(version as f32).show(|ui| {
                        ui.text(|_, s, out| write!(out, "{}", s.voltage.get()));
                        ui.label(format!("v{version}"));
                        if version == 3 {
                            ui.label("extra");
                        }
                    });
                });
            });
        }
    }
    let list = ListValue::new([signal("a", 1.), signal("b", 2.)]);
    let version = Value::new(1);
    let mut t = Test::new(Changing(list.clone(), version.clone()));
    let second = t.find("2");
    version.set(2);
    assert_eq!(t.text(), "1 v2 2 v2");
    assert_eq!(t.find("2"), second);
    t.compare_with_new("same structure");
    list.get(1).unwrap().voltage.set(5.);
    assert_eq!(t.frame().bindings, 1);
    list.push(signal("c", 7.));
    assert_eq!(t.text(), "1 v2 5 v2 7 v2");
    version.set(3);
    assert_eq!(t.text(), "1 v3 extra 5 v3 extra 7 v3 extra");
    t.compare_with_new("other structure");
}

struct Long(ListValue<u32>);
impl View for Long {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.list(&self.0, 20., |ui| {
            ui.row().fill_width().show(|ui| {
                ui.text(|_, n, out| write!(out, "{}", **n));
                ui.spacer();
                ui.label("end");
            });
        })
        .height(100.);
    }
}
#[test]
fn a_virtual_list_creates_only_rows_near_the_view() {
    let list = ListValue::new(0..100_000);
    let mut t = Test::new(Long(list.clone()));
    t.window.set_checks(false);
    let count = t.elements().len();
    assert!(count < 60, "{count} elements");
    assert!(t.screen.text().starts_with("0 end 1 end 2 end 3 end 4 end"));
    t.window.pointer_moved([5., 5.]);
    // Within the created rows, scrolling writes one entry and the two scroll bars.
    t.window.wheel([0., 20.]);
    let frame = t.frame();
    assert_eq!((frame.bindings, frame.instances), (0, 2));
    assert!(t.screen.text().starts_with("1 end 2 end"));
    t.window.wheel([0., 50_000. * 20.]);
    let frame = t.frame();
    assert!(frame.bindings < 20, "{frame:?}");
    let text = t.screen.text();
    assert!(text.starts_with("50001 end 50002 end"), "{text}");
    t.window.wheel([0., 1e9]);
    assert!(t.text().ends_with("99999 end"));
    list.push(100_000);
    list.remove(0);
    // The visible rows keep their place.
    assert!(t.text().ends_with("98 end 99999 end"));
    t.window.wheel([0., 1e9]);
    assert!(t.text().ends_with("99999 end 100000 end"));
    list.replace([7], |n| *n);
    assert_eq!(t.text(), "7 end");
    assert!(t.elements().len() < 60);
}
#[test]
fn scrolling_writes_rows_that_come_near() {
    struct Rows(ListValue<u32>);
    impl View for Rows {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.scroll().height(100.).fill_width().show(|ui| {
                ui.each(&self.0, |ui| {
                    ui.text(|_, n, out| write!(out, "{}", **n));
                });
            });
            ui.label("after");
        }
    }
    let mut t = Test::new(Rows(ListValue::new(0..1000)));
    t.window.pointer_moved([5., 5.]);
    let first = t.window.scene().instances;
    assert!(
        first < 100,
        "rows out of view are not in the scene: {first}"
    );
    assert_eq!(t.screen.text(), "0 1 2 3 4 after");
    t.window.wheel([0., 60.]);
    assert_eq!(t.frame().instances, 2);
    assert_eq!(t.screen.text(), "3 4 5 6 7 after");
    let mut most = 0;
    for step in 0..60 {
        let by = if step < 40 { 70. } else { -130. };
        t.window.wheel([0., by]);
        let frame = t.frame();
        most = most.max(frame.draws);
        let at = t.window.tree.offset(t.kind(Kind::Scroll))[1];
        let rows = (at / 20.) as u32..((at + 100.) / 20.).ceil() as u32;
        let rows: String = rows.map(|n| format!("{n} ")).collect();
        assert_eq!(t.screen.text(), format!("{rows}after"), "step {step}");
    }
    assert!(most <= 24);
}
#[test]
fn a_list_with_a_row_twice_is_an_error() {
    logged();
    let list = ListValue::new([1, 2]);
    let twice = derive_list(&list, |rows| rows.push(rows[0].clone()));
    struct Twice(crate::DerivedList<i32>);
    impl View for Twice {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.each(&self.0, |ui| {
                ui.label("x");
            });
        }
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        Test::new(Twice(twice));
    }));
    assert!(result.is_err());
}

struct Notice(ListValue<u32>, Value<bool>);
impl View for Notice {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.when(
            |this| this.1.get(),
            |_, ui| {
                ui.label("notice");
            },
        );
        ui.column().show(|ui| {
            ui.label("rows");
            ui.list(&self.0, 20., |ui| {
                ui.text(|_, n, out| out.push(&n.to_string()));
            });
        });
    }
}
#[test]
fn a_list_keeps_its_offset_when_something_appears_beside_it() {
    let mut t = Test::new(Notice(ListValue::new(0..60), Value::new(false)));
    let list = t.kind(Kind::List);
    t.window.tree.scroll_by(list, [0., 264.]);
    t.frame();
    for shows in [true, false] {
        t.view.peek(|v| v.1.set(shows));
        t.frame();
        let scroll = t.window.tree.extra(list).unwrap().scroll;
        assert_eq!(scroll, [0., 264.], "{shows}");
    }
    // Fewer rows still move it back.
    t.view.peek(|v| {
        while v.0.len() > 15 {
            v.0.remove(0);
        }
    });
    t.frame();
    let size = t.window.tree.geometry[list as usize].size[1];
    let scroll = t.window.tree.extra(list).unwrap().scroll;
    assert_eq!(scroll, [0., 15. * 20. - size]);
}

/// Rows with a button that opens a popup with an input, and an area to drag.
struct Editors {
    rows: ListValue<u32>,
    text: Value<String>,
    open: Value<Option<u32>>,
    dragged: Value<f32>,
}
impl View for Editors {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.list(&self.rows, 20., |ui| {
            ui.part(|_, row, ui| {
                let id = **row;
                let open = ui.keep("open", || Value::new(false));
                ui.row().show(|ui| {
                    let opens = open.clone();
                    ui.button(format!("edit{id}"))
                        .on_click(move |_, _| opens.set(true));
                    ui.label(format!("drag{id}"))
                        .on_pointer_down(|_, _, cx| cx.capture_pointer())
                        .on_pointer_move(|this, e, _| {
                            if let Some(by) = e.drag {
                                this.dragged.set(by[1]);
                            }
                        });
                    ui.popup(&open, Place::default(), |this, ui| {
                        ui.text_input(&this.text).key("editor").width(80.);
                    });
                });
            });
        })
        .height(100.);
        ui.dialog(&self.open, |_, _, ui| {
            ui.label("dialog");
        });
    }
}
fn editors() -> (TestUi<Editors>, ListValue<u32>) {
    let rows = ListValue::new(0..1000);
    let view = Editors {
        rows: rows.clone(),
        text: Value::default(),
        open: Value::new(None),
        dragged: Value::new(0.),
    };
    (TestUi::new(view, [400., 300.]), rows)
}
/// Whether there is an element with a text, also if it is not visible.
fn exists(t: &mut TestUi<Editors>, text: &str) -> bool {
    t.window().tree.texts.iter().any(|t| t.as_str() == text)
}
#[test]
fn a_popup_of_a_row_stays_when_the_row_leaves() {
    let (mut t, rows) = editors();
    t.click("edit3");
    t.click(Find::key("editor"));
    t.write("abc");
    for n in 5000..5060 {
        rows.insert(0, n);
    }
    t.write("def");
    assert_eq!(t.read(|v| v.text.get()), "abcdef");
    // Without the focus, it is open too.
    t.window().set_focus(None, false);
    t.scroll(Role::List, [0., 9000.]);
    t.scroll(Role::List, [0., 5000.]);
    assert_eq!(t.window().tree.popups.len(), 1);
    assert!(exists(&mut t, "edit3"));
    t.key(Key::Escape);
    t.scroll(Role::List, [0., 500.]);
    // Its row is not needed any more.
    assert_eq!(t.window().tree.popups.len(), 0);
    assert!(!exists(&mut t, "edit3"));
}
#[test]
fn a_drag_in_a_row_goes_on_when_the_row_leaves() {
    let (mut t, rows) = editors();
    let at = t.find("drag2").center();
    t.window().pointer_moved(at);
    t.window().pointer_pressed(PointerButton::Primary);
    for n in 5000..5060 {
        rows.insert(0, n);
    }
    t.frame();
    assert!(exists(&mut t, "drag2"));
    t.window().pointer_moved([at[0], at[1] + 30.]);
    assert_eq!(t.read(|v| v.dragged.get()), 30.);
    t.window().pointer_released(PointerButton::Primary);
    t.scroll(Role::List, [0., 500.]);
    assert!(!exists(&mut t, "drag2"));
}
