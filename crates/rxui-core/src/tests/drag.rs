//! Dragging something with data.
use super::*;
use crate::{
    Cursor, DragEvent, Entity, Files, Key, ListValue, Modifiers, Movable, PointerButton, TestUi,
    Ui, Value,
};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
struct Item(u32);

#[derive(Default)]
struct Page {
    items: ListValue<u32>,
    log: Value<Vec<String>>,
    has_source: Value<bool>,
    is_off: Value<bool>,
    over: Value<bool>,
    dialog: Value<Option<u32>>,
}
impl Page {
    fn note(&self, what: impl Into<String>) {
        self.log.update(|log| log.push(what.into()));
    }
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().selectable().show(|ui| {
            ui.when(
                |this| this.has_source.get(),
                |_, ui| {
                    ui.row()
                        .on_drag_end(|this, was_dropped, _| {
                            this.note(format!("end {was_dropped}"));
                        })
                        .on_drop_outside(|this, e: &DragEvent<Item>, _| {
                            this.note(format!("outside {:?} {:?}", e.payload, e.position));
                        })
                        .show(|ui| {
                            ui.button("source")
                                .width(80.)
                                .height(20.)
                                .on_click(|this, _| this.note("click"))
                                .on_drag_start(|this, e, cx| {
                                    this.note(format!("start {:?}", e.local));
                                    cx.start_drag(Item(7), |this, ui| {
                                        ui.label("preview");
                                        ui.part(|this, ui| {
                                            if this.over.get() {
                                                ui.label("fits");
                                            }
                                        });
                                        let _ = this;
                                    });
                                });
                            ui.button("nothing")
                                .width(80.)
                                .height(20.)
                                .on_drag_start(|this, _, _| this.note("asked"));
                        });
                },
            );
            ui.column()
                .width(300.)
                .height(40.)
                .on_drop(|this, e: &DragEvent<Item>, _| this.note(format!("outer {:?}", e.payload)))
                .show(|ui| {
                    ui.row().bind_disabled(|this| this.is_off.get()).show(|ui| {
                        ui.block()
                            .key("inner")
                            .width(100.)
                            .height(20.)
                            .on_drag_over(|this, e: &DragEvent<Item>, cx| {
                                this.over.set(true);
                                if e.modifiers.shift {
                                    cx.prevent_default();
                                }
                            })
                            .on_drag_leave(|this, _| {
                                this.over.set(false);
                                this.note("leave");
                            })
                            .on_drop(|this, e: &DragEvent<Item>, _| {
                                this.note(format!(
                                    "inner {:?} alt {}",
                                    e.payload.0, e.modifiers.alt
                                ));
                            });
                        ui.block().key("words").width(100.).height(20.).on_drop(
                            |this, e: &DragEvent<String>, _| {
                                this.note(e.payload.to_string());
                            },
                        );
                    });
                });
            ui.block().key("files").width(100.).height(20.).on_drop(
                |this, e: &DragEvent<Files>, _| {
                    this.note(format!("files {:?}", e.payload.paths));
                },
            );
            ui.scroll().key("area").width(200.).height(80.).show(|ui| {
                ui.each(&self.items, |ui| {
                    ui.row()
                        .width(180.)
                        .height(20.)
                        .on_drag_start(|_, row, _, cx| {
                            let n = **row;
                            cx.start_drag(Item(n), move |_, ui| {
                                ui.label(format!("item {n}"));
                            });
                        })
                        .on_drop(|this, row, e: &DragEvent<Item>, _| {
                            this.note(format!("{} on {}", e.payload.0, **row));
                        })
                        .show(|ui| {
                            ui.text(|_, row, out| write!(out, "row {}", **row));
                        });
                });
            });
            ui.dialog(&self.dialog, |_, _, ui| {
                ui.column().width(200.).height(60.).show(|ui| {
                    ui.button("grip")
                        .on_drag_start(|_, _, cx| cx.start_drag(Item(9), |_, _| ()));
                    ui.block().key("in dialog").width(50.).height(20.).on_drop(
                        |this, e: &DragEvent<Item>, _| {
                            this.note(format!("dialog {}", e.payload.0));
                        },
                    );
                });
            });
        });
    }
}
fn page() -> TestUi<Page> {
    let page = Page {
        items: ListValue::from_iter(0..30),
        has_source: Value::new(true),
        ..Page::default()
    };
    TestUi::new(page, [400., 300.])
}
fn log(t: &TestUi<Page>) -> String {
    t.read(|p| p.log.update(std::mem::take)).join(", ")
}
fn key(name: &'static str) -> crate::Find {
    crate::Find::key(name)
}

#[test]
fn the_innermost_element_for_the_type_takes_it() {
    let mut t = page();
    t.grab("source");
    assert_eq!(log(&t), "start [40.0, 10.0]");
    assert!(t.has("preview"));
    assert_eq!(t.window().cursor(), Cursor::Grabbing);
    t.drag_over(key("inner"));
    assert!(t.has("fits"), "the preview follows the target");
    assert!(t.release());
    // Leaving comes first, and no click follows.
    assert_eq!(log(&t), "leave, inner 7 alt false, end true");
    assert!(!t.has("preview"));
    assert!(!t.window().needs_frame());
    // Something for another type is no target, but what is around it can be one.
    assert!(t.drag_onto("source", key("words")));
    assert_eq!(log(&t), "start [40.0, 10.0], outer Item(7), end true");
    assert!(!t.drag_onto("source", key("files")));
    assert_eq!(log(&t), "start [40.0, 10.0], end false");
}

#[test]
fn a_short_way_is_a_click_and_a_start_without_a_payload_is_no_drag() {
    let mut t = page();
    let [x, y] = t.find("source").center();
    t.window().pointer_moved([x, y]);
    t.window().pointer_pressed(PointerButton::Primary);
    t.window().pointer_moved([x + 4., y + 4.]);
    t.window().pointer_released(PointerButton::Primary);
    t.settle();
    assert_eq!(log(&t), "click");
    let [x, y] = t.find("nothing").center();
    t.window().pointer_moved([x, y]);
    t.window().pointer_pressed(PointerButton::Primary);
    for step in 1..20 {
        t.window().pointer_moved([x + step as f32 * 2., y]);
    }
    assert!(!t.window().is_drag_source());
    t.window().pointer_released(PointerButton::Primary);
    t.settle();
    assert_eq!(log(&t), "asked", "each press asks once");
}

#[test]
fn a_target_that_refuses_hides_the_elements_around_it() {
    let mut t = page();
    t.grab("source");
    t.drag_over(key("inner"));
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    t.window().set_modifiers(shift);
    assert_eq!(t.window().cursor(), Cursor::Forbidden);
    assert!(!t.release());
    assert_eq!(log(&t), "start [40.0, 10.0], leave, end false");
    // The key counts where the pointer is, without a movement.
    t.window().set_modifiers(Modifiers::default());
    t.grab("source");
    t.drag_over(key("inner"));
    t.window().set_modifiers(Modifiers {
        alt: true,
        ..Modifiers::default()
    });
    assert!(t.release());
    assert_eq!(
        log(&t),
        "start [40.0, 10.0], leave, inner 7 alt true, end true"
    );
}

#[test]
fn escape_and_the_system_end_a_drag() {
    let mut t = page();
    t.grab("source");
    t.drag_over(key("inner"));
    assert!(t.key(Key::Escape));
    assert_eq!(log(&t), "start [40.0, 10.0], leave, end false");
    t.window().pointer_released(PointerButton::Primary);
    t.settle();
    assert_eq!(log(&t), "", "the release after it does nothing");
    t.grab("source");
    t.window().pointer_cancelled(PointerButton::Primary);
    t.settle();
    assert_eq!(log(&t), "start [40.0, 10.0], end false");
    assert!(!t.has("preview") && !t.window().needs_frame());
}

#[test]
fn a_release_outside_of_all_windows_is_told() {
    let mut t = page();
    t.grab("source");
    t.window().pointer_moved([-30., 500.]);
    t.window().pointer_released(PointerButton::Primary);
    t.settle();
    let text = "start [40.0, 10.0], outside Item(7) [-30.0, 500.0], end false";
    assert_eq!(log(&t), text);
    // As a host with several windows does it.
    t.grab("source");
    t.window().pointer_moved([-30., 500.]);
    t.drag_outside();
    assert!(!t.release());
    assert_eq!(log(&t), text);
    // Escape out there only ends the drag.
    t.grab("source");
    t.drag_outside();
    t.key(Key::Escape);
    assert_eq!(log(&t), "start [40.0, 10.0], end false");
}

#[test]
fn the_end_comes_also_if_the_source_is_gone() {
    let mut t = page();
    t.grab("source");
    t.update(|p, _| p.has_source.set(false));
    assert!(!t.has("source"));
    let target = t.find(key("inner")).center();
    t.window().pointer_moved(target);
    t.window().pointer_released(PointerButton::Primary);
    t.settle();
    assert_eq!(
        log(&t),
        "start [40.0, 10.0], leave, inner 7 alt false, end true"
    );
}

#[test]
fn rows_are_dragged_onto_rows() {
    let mut t = page();
    assert!(t.drag_onto("row 0", "row 2"));
    assert_eq!(log(&t), "0 on 2");
    // A press on a row does not select its text.
    assert_eq!(t.window().selected_text(), None);
}

#[test]
fn an_area_scrolls_while_the_pointer_holds_something_at_its_edge() {
    let mut t = page();
    t.grab("row 0");
    let area = t.find(key("area")).rect;
    t.window()
        .pointer_moved([area[0] + 20., area[1] + area[3] - 2.]);
    t.settle();
    for _ in 0..40 {
        t.advance(Duration::from_millis(16));
    }
    // The target follows without a movement of the pointer.
    t.window().pointer_released(PointerButton::Primary);
    t.settle();
    let text = log(&t);
    let row: u32 = text.strip_prefix("0 on ").unwrap().parse().unwrap();
    assert!((10..29).contains(&row), "{text}");
    assert_eq!(t.window().wakes_at(), None);
}

#[test]
fn an_area_at_its_end_asks_for_no_frames() {
    let mut t = page();
    t.grab("row 0");
    let area = t.find(key("area")).rect;
    t.window()
        .pointer_moved([area[0] + 20., area[1] + area[3] - 2.]);
    for _ in 0..200 {
        t.advance(Duration::from_millis(16));
    }
    assert!(!t.window().needs_frame());
    assert_eq!(t.window().wakes_at(), None);
    t.key(Key::Escape);
}

#[test]
fn a_selection_scrolls_its_area() {
    struct Text;
    impl View for Text {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.scroll().key("area").width(200.).height(60.).show(|ui| {
                ui.column().selectable().show(|ui| {
                    for n in 0..30 {
                        ui.label(format!("line {n}"));
                    }
                });
            });
        }
    }
    let mut t = TestUi::new(Text, [300., 300.]);
    let from = t.find("line 0").rect;
    t.window().pointer_moved([from[0] + 0.1, from[1] + 2.]);
    t.window().pointer_pressed(PointerButton::Primary);
    t.window().pointer_moved([from[0] + 60., 90.]);
    t.settle();
    let before = t.window().selected_text().unwrap().lines().count();
    for _ in 0..300 {
        t.advance(Duration::from_millis(16));
    }
    let after = t.window().selected_text().unwrap();
    assert!(after.lines().count() > before + 10, "{after}");
    assert!(after.starts_with("line 0\n"));
    assert_eq!(t.window().wakes_at(), None, "it is at the end");
    t.window().pointer_released(PointerButton::Primary);
    t.settle();
    assert!(!t.window().needs_frame());
}

#[test]
fn disabled_elements_are_no_source_and_no_target() {
    let mut t = page();
    t.update(|p, _| p.is_off.set(true));
    assert!(t.drag_onto("source", key("inner")));
    assert_eq!(log(&t), "start [40.0, 10.0], outer Item(7), end true");
}

#[test]
fn a_dialog_covers_the_targets_behind_it() {
    let mut t = page();
    t.update(|p, _| p.dialog.set(Some(1)));
    assert!(t.drag_onto("grip", key("in dialog")));
    assert_eq!(log(&t), "dialog 9");
    t.grab("grip");
    let behind = t.find(key("files")).rect;
    t.window().pointer_moved([behind[0] + 1., behind[1] + 1.]);
    t.window().pointer_released(PointerButton::Primary);
    t.settle();
    assert_eq!(log(&t), "");
}

#[test]
fn file_drops_require_an_eligible_target_at_release() {
    #[derive(Default)]
    struct Form {
        disabled: Value<bool>,
        dialog: Value<Option<()>>,
        moved: Value<bool>,
        drops: Value<usize>,
    }
    impl View for Form {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().show(|ui| {
                ui.when(
                    |this| this.moved.get(),
                    |_, ui| {
                        ui.block().height(50.);
                    },
                );
                ui.block()
                    .key("target")
                    .width(100.)
                    .height(20.)
                    .bind_disabled(|this| this.disabled.get())
                    .on_drop(|this, _: &DragEvent<Files>, _| this.drops.update(|n| *n += 1));
                ui.dialog(&self.dialog, |_, _, ui| {
                    ui.label("Modal");
                });
            });
        }
    }
    let mut t = TestUi::new(Form::default(), [300.; 2]);
    let at = t.find(key("target")).center();
    let offer = |t: &mut TestUi<Form>| {
        t.window().files_over(vec!["/file".into()], Some(at));
        assert!(t.window().drop_target().is_some());
    };
    offer(&mut t);
    t.update(|p, _| p.disabled.set(true));
    assert!(!t.window().drop_drag());
    t.update(|p, _| p.disabled.set(false));
    offer(&mut t);
    t.update(|p, _| p.moved.set(true));
    assert!(!t.window().drop_drag());
    t.update(|p, _| p.moved.set(false));
    offer(&mut t);
    t.update(|p, _| p.dialog.set(Some(())));
    assert!(!t.window().drop_drag());
    t.window().files_over(vec!["/file".into()], None);
    assert!(!t.window().drop_drag());
    assert_eq!(t.read(|p| p.drops.get()), 0);
}

#[test]
fn an_old_offer_does_not_finish_a_newer_one_in_another_window() {
    let mut windows = crate::Windows::new();
    let page = Entity::new(Page::default());
    let first = windows.open(&page, [400., 300.], 1.);
    let second = windows.open(&page, [400., 300.], 1.);
    for late in [false, true] {
        windows
            .get(first)
            .unwrap()
            .files_over(vec!["/first".into()], None);
        windows
            .get(second)
            .unwrap()
            .files_over(vec!["/second".into()], None);
        if late {
            assert!(!windows.get(first).unwrap().drop_drag());
            assert!(!windows.get(first).unwrap().cancel_drag());
        }
        assert!(windows.drop_drag());
        assert_eq!(
            page.read(|p| p.log.update(std::mem::take)),
            [r#"files ["/second"]"#]
        );
    }
}

#[test]
fn an_external_offer_belongs_to_its_window_even_without_a_hit() {
    let mut first = page();
    let mut second = page();
    let at = first.find(key("files")).center();
    first.window().files_over(vec!["/first".into()], Some(at));
    second.window().files_over(vec!["/second".into()], None);
    first.window().drag_to(Some(at));
    assert!(!first.window().drop_drag());
    assert!(second.window().drop_drag());
    assert_eq!(log(&first), "");
    assert_eq!(log(&second), "files [\"/second\"]");
    second.window().files_over(vec!["/third".into()], Some(at));
    second.window().drag_to(None);
    assert!(second.window().cancel_drag());
    assert!(!crate::drag::is_active());
}

#[test]
fn closing_the_file_target_releases_only_its_own_offer() {
    let mut first = page();
    let mut second = page();
    first.window().files_over(vec!["/first".into()], None);
    second.window().files_over(vec!["/second".into()], None);
    drop(first);
    assert!(crate::drag::is_active());
    drop(second);
    assert!(!crate::drag::is_active());
}

#[test]
fn files_go_to_the_last_place_or_to_the_outermost_target() {
    let mut t = page();
    assert!(t.drop_files(&["/a", "/b"], key("files")));
    assert_eq!(log(&t), "files [\"/a\", \"/b\"]");
    assert!(!t.drop_files(&["/a"], "source"));
    // The system tells no place.
    t.window().pointer_moved([1., 1.]);
    t.window().files_over(vec!["/c".into()], None);
    assert!(t.window().drop_drag());
    assert_eq!(log(&t), "files [\"/c\"]");
    t.window().files_over(vec!["/c".into()], None);
    assert!(t.window().cancel_drag());
    assert_eq!(log(&t), "");
}

struct Holder(Movable, Value<bool>);
impl View for Holder {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            ui.when(
                |this| this.1.get(),
                |this, ui| {
                    ui.movable(&this.0);
                },
            );
            ui.label("rest");
        });
    }
}

#[test]
fn a_drag_goes_to_another_window_and_its_source_can_move_there() {
    let page = Entity::new(Page {
        has_source: Value::new(true),
        ..Page::default()
    });
    let content = Movable::new(&page);
    let [first, second] =
        [true, false].map(|on| Entity::new(Holder(content.clone(), Value::new(on))));
    let target = Entity::new(Page::default());
    let mut t = TestUi::of(&first, [400., 300.]);
    let source = t.current();
    let other = t.open(&target, [400., 300.]);
    let third = t.open(&second, [400., 300.]);
    let notes = |of: &Entity<Page>| of.read(|p| p.log.update(std::mem::take)).join(", ");

    t.switch_to(source);
    t.grab("source");
    t.switch_to(other);
    t.drag_over(key("inner"));
    assert!(t.has("preview"));
    // The movable with the source goes to another window during the drag.
    first.update(|h, _| h.1.set(false));
    second.update(|h, _| h.1.set(true));
    t.settle();
    t.switch_to(source);
    assert!(!t.has("preview") && !t.has("source"));
    assert!(t.release());
    assert_eq!(notes(&target), "leave, inner 7 alt false");
    assert_eq!(notes(&page), "start [40.0, 10.0], end true");

    // It works there too, and outside of all windows nothing takes it.
    t.switch_to(third);
    t.grab("source");
    t.switch_to(other);
    t.drag_over(key("inner"));
    t.drag_outside();
    assert!(!t.has("preview"));
    assert!(!t.release());
    assert_eq!(notes(&target), "leave");
    // The window with the button closes.
    t.switch_to(third);
    t.grab("source");
    t.switch_to(other);
    t.drag_over(key("inner"));
    t.close(third);
    t.settle();
    assert!(!t.has("preview") && !t.window().needs_frame());
}
