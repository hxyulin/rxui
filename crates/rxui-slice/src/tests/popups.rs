use super::{
    Test,
    keys::{focused, shift},
};
use crate::{
    Align, ElementRef, Key, ListValue, Place, PointerButton, Side, Ui, Value, View, scene::Paint,
    tree::Kind,
};

struct Menu {
    open: Value<bool>,
    more: Value<bool>,
    top: Value<f32>,
    side: Side,
    rows: usize,
    chosen: Value<String>,
}
impl Menu {
    fn new(top: f32, side: Side, rows: usize) -> Self {
        Self {
            open: Value::new(false),
            more: Value::new(false),
            top: Value::new(top),
            side,
            rows,
            chosen: Value::default(),
        }
    }
}
impl View for Menu {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        // The anchor is in an area that cuts its content.
        ui.scroll().height(300.).fill_width().show(|ui| {
            ui.block().height(&self.top);
            ui.button("anchor")
                .width(100.)
                .on_click(|this, _| this.open.update(|o| *o = !*o));
            let place = Place {
                side: self.side,
                gap: 2.,
                match_width: true,
                ..Place::default()
            };
            ui.popup(&self.open, place, |this, ui| {
                ui.scroll().background(Paint::theme(3)).show(|ui| {
                    for i in 0..this.rows {
                        ui.label(format!("row{i}")).on_click(move |this, _| {
                            this.chosen.set(format!("row{i}"));
                            this.open.set(false);
                        });
                    }
                });
                ui.button("more").on_click(|this, _| this.more.set(true));
                ui.popup(
                    &this.more,
                    Place {
                        side: Side::Right,
                        ..Place::default()
                    },
                    |_, ui| {
                        ui.button("inner");
                    },
                );
            });
            ui.label("below the anchor");
            ui.block().height(400.);
        });
    }
}
fn press<V>(t: &mut Test<V>, at: [f32; 2]) {
    t.window.pointer_moved(at);
    t.window.pointer_pressed(PointerButton::Primary);
    t.window.pointer_released(PointerButton::Primary);
}

#[test]
fn a_popup_is_next_to_its_anchor_and_above_everything() {
    let mut t = Test::new(Menu::new(20., Side::Below, 3));
    t.click("anchor");
    t.frame();
    // The anchor ends at 48. The popup has rows of 20 and a button of 28.
    let popup = t.kind(Kind::Popup);
    assert_eq!(t.rect(popup), [4., 50., 100., 88.]);
    let text = t.screen.text();
    assert!(
        text.ends_with("below the anchor row0 row1 row2 more"),
        "{text}"
    );
    // It gets the pointer before what is below it.
    t.click("row1");
    assert_eq!(t.view.peek(|v| v.chosen.get()), "row1");
    t.frame();
    assert_eq!(t.screen.text(), "anchor below the anchor");
    t.compare_with_new("closed");
}
#[test]
fn a_popup_turns_to_the_side_with_more_room() {
    for (top, side, rows, expected) in [
        (200., Side::Below, 3, [4., 110., 100., 88.]),
        (200., Side::Above, 3, [4., 110., 100., 88.]),
        (20., Side::Above, 3, [4., 50., 100., 88.]),
        // Neither side has room for everything, so the rows scroll.
        (100., Side::Below, 30, [4., 130., 100., 166.]),
        (20., Side::Right, 3, [102., 20., 100., 88.]),
        (20., Side::Left, 3, [102., 20., 100., 88.]),
    ] {
        let mut t = Test::new(Menu::new(top, side, rows));
        t.click("anchor");
        t.frame();
        let rect = t.rect(t.kind(Kind::Popup));
        assert_eq!(rect, expected, "{top} {side:?}");
    }
}
#[test]
fn a_popup_follows_its_anchor() {
    let mut t = Test::new(Menu::new(100., Side::Below, 1));
    t.click("anchor");
    t.frame();
    let y = |t: &Test<Menu>| t.rect(t.kind(Kind::Popup))[1];
    assert_eq!(y(&t), 130.);
    t.window.pointer_moved([300., 100.]);
    assert!(t.window.wheel([0., 30.]));
    let frame = t.frame();
    assert_eq!((frame.laid_out, frame.parts, y(&t)), (0, 0, 100.));
    t.view.peek(|v| v.top.set(50.));
    t.frame();
    assert_eq!(y(&t), 50.);
    t.compare_shown_text();
}
impl Test<Menu> {
    /// A new window does not scroll, so only the text can be the same.
    fn compare_shown_text(&self) {
        let new = Test::of(&self.view, [400., 300.]);
        assert_eq!(self.screen.text(), new.screen.text());
    }
}
#[test]
fn a_press_outside_and_escape_close() {
    let mut t = Test::new(Menu::new(0., Side::Below, 1));
    let state = |t: &mut Test<Menu>| {
        t.frame();
        t.view.peek(|v| (v.open.get(), v.more.get()))
    };
    let open = |t: &mut Test<Menu>| {
        t.click("anchor");
        t.frame();
        t.click("more");
        t.frame();
    };
    open(&mut t);
    assert_eq!(state(&mut t), (true, true));
    assert!(t.screen.text().ends_with("inner"));
    // In the inner popup nothing closes, and in the outer one only the inner one does.
    t.click("inner");
    assert_eq!(state(&mut t), (true, true));
    let [x, y, ..] = t.rect(t.find("row0"));
    t.window.pointer_moved([x + 5., y + 5.]);
    t.window.pointer_pressed(PointerButton::Primary);
    assert_eq!(state(&mut t), (true, false));
    t.window.pointer_released(PointerButton::Primary);
    assert_eq!(state(&mut t), (false, false));
    open(&mut t);
    press(&mut t, [350., 250.]);
    assert_eq!(state(&mut t), (false, false));
    open(&mut t);
    assert!(t.window.key_pressed(Key::Escape));
    assert_eq!(state(&mut t), (true, false));
    assert!(t.window.key_pressed(Key::Escape));
    assert_eq!(state(&mut t), (false, false));
    assert!(!t.window.key_pressed(Key::Escape));
    // The anchor closes it by its own click.
    open(&mut t);
    t.click("anchor");
    assert!(!state(&mut t).0);
}
#[test]
fn the_focus_goes_into_a_popup_and_back() {
    struct Dialog(Value<bool>, ElementRef, Value<String>);
    impl View for Dialog {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.button("open").on_click(|this, _| this.0.set(true));
            let place = Place {
                align: Align::End,
                ..Place::default()
            };
            ui.popup(&self.0, place, |this, ui| {
                ui.on_mount(|this, cx| cx.focus(&this.1));
                ui.label("text");
                ui.button("ok");
                ui.text_input(&this.2).reference(&this.1);
            });
            ui.button("other");
        }
    }
    let open = Value::new(false);
    let mut t = Test::new(Dialog(
        open.clone(),
        ElementRef::new(),
        Value::new("in".into()),
    ));
    t.window.key_pressed(Key::Tab);
    t.window.key_pressed(Key::Enter);
    t.frame();
    assert_eq!(focused(&t), Some("in"));
    // Tab stays in the popup.
    let mut order = Vec::new();
    for key in [Key::Tab.into(), Key::Tab.into(), shift(Key::Tab)] {
        t.window.key_pressed(key);
        order.push(focused(&t).unwrap().to_owned());
    }
    assert_eq!(order, ["ok", "in", "ok"]);
    // A press on something that cannot have the focus leaves it.
    t.click("text");
    assert_eq!(focused(&t), Some("ok"));
    t.window.key_pressed(Key::Escape);
    t.frame();
    assert_eq!((open.get(), focused(&t)), (false, Some("open")));
}
#[test]
fn a_popup_goes_with_its_place() {
    struct Outer(Value<bool>, Value<bool>, ListValue<u32>);
    impl View for Outer {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.when(
                |this| this.0.get(),
                |this, ui| {
                    ui.stack()
                        .align_self(Align::Start, Align::Start)
                        .show(|ui| {
                            ui.label("anchor");
                            ui.popup(&this.1, Place::default(), |this, ui| {
                                ui.list(&this.2, 20., |ui| {
                                    ui.text(|_, n, out| out.push(&n.to_string()));
                                })
                                .width(50.);
                            });
                        });
                },
            );
        }
    }
    let (shown, open) = (Value::new(true), Value::new(true));
    let rows = ListValue::new([1, 2]);
    let mut t = Test::new(Outer(shown.clone(), open, rows.clone()));
    assert_eq!(t.screen.text(), "anchor 1 2");
    let styles = t.window.tree.styles.len();
    for _ in 0..20 {
        shown.set(false);
        assert_eq!(t.text(), "");
        assert!(t.window.tree.popups.is_empty());
        shown.set(true);
        assert_eq!(t.text(), "anchor 1 2");
        t.window.rebuild();
        assert_eq!(t.text(), "anchor 1 2");
    }
    assert_eq!(t.window.tree.styles.len(), styles);
    // A list in a popup is as high as its rows, up to the room there is.
    rows.push(3);
    assert_eq!(t.text(), "anchor 1 2 3");
    assert_eq!(t.rect(t.kind(Kind::Popup))[3], 60.);
    for n in 0..1000 {
        rows.push(n);
    }
    t.frame();
    assert_eq!(t.rect(t.kind(Kind::Popup))[3], 276.);
    t.window.resize([400., 200.], 1.);
    t.frame();
    assert_eq!(t.rect(t.kind(Kind::Popup))[3], 176.);
    t.compare_with_new("a small window");
}
#[test]
fn a_popup_is_next_to_the_element_before_it() {
    struct Bar([Value<bool>; 4]);
    impl View for Bar {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let popup = |ui: &mut Ui<'_, Self>, n: usize| {
                ui.popup(&self.0[n], Place::default(), |_, ui| {
                    ui.block().width(10.).height(10.);
                });
            };
            // The row takes the whole width, and its popups are still next to the blocks.
            ui.row().height(20.).show(|ui| {
                popup(ui, 0);
                ui.block().width(50.).height(10.);
                popup(ui, 1);
                popup(ui, 2);
                ui.when(
                    |this| this.0[0].get(),
                    |_, ui| {
                        ui.block().width(40.).height(20.);
                    },
                );
                popup(ui, 3);
            });
        }
    }
    let open: [Value<bool>; 4] = std::array::from_fn(|_| Value::new(false));
    let mut t = Test::new(Bar(open.clone()));
    let mut place = |shown: &[usize]| {
        open.iter().for_each(|open| open.set(false));
        t.frame();
        shown.iter().for_each(|n| open[*n].set(true));
        t.frame();
        let last = t.window.tree.popups.last().unwrap().element;
        let [x, y, ..] = t.rect(last);
        [x, y]
    };
    // The first one has only the row.
    assert_eq!(place(&[0]), [4., 20.]);
    assert_eq!(place(&[1]), [4., 10.]);
    assert_eq!(place(&[2]), [4., 10.]);
    // What a condition hides does not count.
    assert_eq!(place(&[3]), [4., 10.]);
    assert_eq!(place(&[0, 3]), [50., 20.]);
}
