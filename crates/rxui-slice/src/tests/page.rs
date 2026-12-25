//! What a window in a web page needs: Tab that leaves it, and a pointer that is taken away.
use super::{Test, keys::focused};
use crate::{Key, KeyEvent, Modifiers, Place, PointerButton, Ui, Value, View};

struct Form {
    open: Value<bool>,
    clicks: Value<u32>,
}
impl View for Form {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            ui.button("first")
                .on_click(|this, _| this.clicks.update(|n| *n += 1));
            ui.button("last");
            ui.popup(&self.open, Place::default(), |_, ui| {
                ui.button("in popup");
            });
        });
    }
}
fn form() -> Test<Form> {
    let mut t = Test::new(Form {
        open: Value::new(false),
        clicks: Value::new(0),
    });
    t.window.set_tab_leaves(true);
    t
}
const BACK: KeyEvent = KeyEvent {
    key: Key::Tab,
    modifiers: Modifiers {
        shift: true,
        control: false,
        alt: false,
        meta: false,
    },
    repeat: false,
};

#[test]
fn tab_leaves_at_both_ends() {
    let mut t = form();
    assert!(t.window.focus_from_outside(false));
    assert_eq!(focused(&t), Some("first"));
    assert!(t.window.key_pressed(Key::Tab));
    assert_eq!(focused(&t), Some("last"));
    assert!(!t.window.key_pressed(Key::Tab));
    assert_eq!(focused(&t), None);
    assert!(t.window.focus_from_outside(true));
    assert_eq!(focused(&t), Some("last"));
    assert!(t.window.key_pressed(BACK));
    assert!(!t.window.key_pressed(BACK));
    assert_eq!(focused(&t), None);
}
#[test]
fn tab_stays_in_a_popup() {
    let mut t = form();
    t.view.peek(|v| v.open.set(true));
    t.frame();
    t.click("in popup");
    assert_eq!(focused(&t), Some("in popup"));
    t.window.key_pressed(Key::Tab);
    assert_eq!(focused(&t), Some("in popup"));
}
#[test]
fn a_cancelled_pointer_does_not_click() {
    let mut t = form();
    t.window.pointer_moved([5., 5.]);
    t.window.pointer_pressed(PointerButton::Primary);
    t.window.pointer_cancelled(PointerButton::Primary);
    t.window.pointer_released(PointerButton::Primary);
    assert_eq!(t.view.peek(|v| v.clicks.get()), 0);
    t.click("first");
    assert_eq!(t.view.peek(|v| v.clicks.get()), 1);
}
