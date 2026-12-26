//! Elements that get no input.
use super::{Test, keys::focused};
use crate::{Key, ListValue, Ui, Value, View, theme};

struct Form {
    busy: Value<bool>,
    text: Value<String>,
    clicks: Value<u32>,
    around: Value<u32>,
    rows: ListValue<Value<bool>>,
}
impl View for Form {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .on_click(|this, _| this.around.update(|n| *n += 1))
            .show(|ui| {
                ui.button("send")
                    .disabled(&self.busy)
                    .on_click(|this, _| this.clicks.update(|n| *n += 1));
                ui.column().disabled(&self.busy).show(|ui| {
                    ui.text_input(&self.text);
                });
                ui.button("last");
                ui.each(&self.rows, |ui| {
                    ui.button("row")
                        .bind_disabled(|_, row| row.get())
                        .on_click(|this, _, _| this.clicks.update(|n| *n += 10));
                });
            });
    }
}
fn form() -> Test<Form> {
    Test::new(Form {
        busy: Value::new(false),
        text: Value::default(),
        clicks: Value::new(0),
        around: Value::new(0),
        rows: ListValue::from([Value::new(false)]),
    })
}

#[test]
fn a_disabled_element_gets_no_clicks() {
    let mut t = form();
    let state = |t: &Test<Form>| t.view.peek(|v| (v.clicks.get(), v.around.get()));
    t.click("send");
    assert_eq!((state(&t), focused(&t)), ((1, 0), Some("send")));
    t.view.peek(|v| v.busy.set(true));
    let frame = t.frame();
    assert_eq!((frame.bindings, frame.laid_out), (2, 0));
    // It keeps the focus, but does nothing. The click does not reach what is around it.
    assert_eq!(focused(&t), Some("send"));
    assert!(!t.window.key_pressed(Key::Enter));
    assert_eq!(state(&t), (1, 0));
    // Tab goes on from there, and leaves out the input.
    t.window.key_pressed(Key::Tab);
    assert_eq!(focused(&t), Some("last"));
    t.click("send");
    assert_eq!((state(&t), focused(&t)), ((1, 0), None));
    t.frame();
    t.window.pointer_left();
    t.frame();
    t.compare_with_new("disabled");
    t.view.peek(|v| v.busy.set(false));
    t.frame();
    t.click("send");
    assert_eq!(state(&t), (2, 0));
}
#[test]
fn an_input_in_a_disabled_container_cannot_be_edited() {
    let mut t = form();
    t.window.key_pressed(Key::Tab);
    t.window.key_pressed(Key::Tab);
    assert!(t.window.text_committed("a"));
    t.view.peek(|v| v.busy.set(true));
    t.frame();
    assert!(!t.window.text_committed("b"));
    assert!(!t.window.composition_changed("b", 1));
    assert!(!t.window.key_pressed(Key::Backspace));
    // A request is over, and the user goes on.
    t.view.peek(|v| v.busy.set(false));
    t.frame();
    assert!(t.window.text_committed("b"));
    assert_eq!(t.view.peek(|v| v.text.get()), "ab");
}
#[test]
fn rows_are_disabled_one_by_one() {
    let mut t = form();
    t.click("row");
    t.view.peek(|v| v.rows.get_at(0).unwrap().set(true));
    t.frame();
    t.click("row");
    assert_eq!(t.view.peek(|v| v.clicks.get()), 10);
}
/// A primary button gets other colors while it, or what is around it, is disabled.
#[test]
fn a_disabled_accent_is_painted_again() {
    struct Page([Value<bool>; 2]);
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().disabled(&self.0[0]).show(|ui| {
                ui.button("save").primary().disabled(&self.0[1]);
            });
        }
    }
    let mut t = Test::new(Page([Value::new(false), Value::new(false)]));
    let mut show = |at: usize, is_disabled| {
        t.view.peek(|v| v.0[at].set(is_disabled));
        t.frame();
        t.compare_with_new("a disabled accent");
        let data: Vec<_> = t.screen.shown().iter().map(|s| s.color).collect();
        [theme::ACCENT, theme::DISABLED_ACCENT].map(|c| data.contains(&c))
    };
    for at in [0, 1] {
        assert_eq!(show(at, true), [false, true]);
        assert_eq!(show(at, false), [true, false]);
    }
}
/// Marks of controls are blocks with a bound color, and not texts on an accent.
#[test]
fn marks_on_a_disabled_accent_are_painted_again() {
    struct Page([Value<bool>; 2]);
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.row()
                .disabled(&self.0[1])
                .bind_background(|this| match this.0[0].get() {
                    true => theme::ACCENT,
                    false => theme::SURFACE,
                })
                .show(|ui| {
                    ui.block()
                        .width(8.)
                        .height(8.)
                        .bind_background(|this| match this.0[0].get() {
                            true => theme::ACCENT_TEXT,
                            false => theme::TEXT,
                        });
                });
        }
    }
    let mut t = Test::new(Page([Value::new(true), Value::new(false)]));
    t.frame();
    for is_disabled in [true, false] {
        t.view.peek(|v| v.0[1].set(is_disabled));
        t.frame();
        t.compare_with_new("marks on a disabled accent");
        let data: Vec<_> = t.screen.shown().iter().map(|s| s.color).collect();
        let shown =
            [theme::DISABLED_ACCENT, theme::DISABLED_ACCENT_TEXT].map(|c| data.contains(&c));
        assert_eq!(shown, [is_disabled; 2]);
    }
}
