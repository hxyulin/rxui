//! Tooltips, hover cards, and content that takes no input.
use crate::{
    Entity, Key, ListValue, Movable, PointerButton, Role, Side, TestUi, Ui, Value, View,
    WindowEvent,
};
use std::time::Duration;

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}
struct Bar {
    path: Value<String>,
    is_locked: Value<bool>,
    is_away: Value<bool>,
    clicks: Value<u32>,
}
impl Bar {
    fn new() -> Self {
        Self {
            path: Value::new("/tmp/a".into()),
            is_locked: Value::new(false),
            is_away: Value::new(false),
            clicks: Value::new(0),
        }
    }
}
impl View for Bar {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.row().bind_inert(|this| this.is_away.get()).show(|ui| {
            ui.button("Save")
                .tooltip("Save the file")
                .on_click(|this, _| this.clicks.update(|n| *n += 1));
            ui.button("Open")
                .bind_tooltip(|this, out| out.push(&this.path.get()))
                .disabled(&self.is_locked);
            ui.button("Plain");
        });
        ui.block().height(200.);
    }
}
fn bar() -> TestUi<Bar> {
    TestUi::new(Bar::new(), [400., 300.])
}

#[test]
fn a_tooltip_opens_after_a_time_and_takes_nothing() {
    let mut t = bar();
    t.hover("Save");
    assert!(!t.has("Save the file"));
    t.advance(ms(599));
    assert!(!t.has("Save the file"));
    t.advance(ms(1));
    let tip = t.find("Save the file");
    let button = t.find("Save");
    assert_eq!(button.description, "Save the file");
    assert_eq!(tip.rect[1], button.rect[1] + button.rect[3] + 6.);
    // It is inside of the window, although the button is at its edge.
    assert!(tip.rect[0] >= 0.);
    // The window rests while it is open.
    assert!(!t.window().needs_frame());
    // The pointer goes through it.
    t.window().pointer_moved(tip.center());
    t.settle();
    assert!(!t.has("Save the file"));
}
#[test]
fn the_next_tooltip_opens_at_once() {
    let mut t = bar();
    t.hover("Save");
    t.advance(ms(600));
    t.hover("Open");
    assert!(t.has("/tmp/a") && !t.has("Save the file"));
    t.hover("Plain");
    assert!(!t.has("/tmp/a"));
    t.advance(ms(300));
    t.hover("Open");
    assert!(!t.has("/tmp/a"));
    t.advance(ms(600));
    assert!(t.has("/tmp/a"));
}
#[test]
fn an_open_tooltip_follows_its_text() {
    let mut t = bar();
    t.hover("Open");
    t.advance(ms(600));
    t.update(|this, _| this.path.set("/tmp/b".into()));
    assert!(t.has("/tmp/b") && !t.has("/tmp/a"));
    // A disabled button still says what it is.
    t.update(|this, _| this.is_locked.set(true));
    assert!(t.has("/tmp/b"));
    t.update(|this, _| this.path.set(String::new()));
    assert!(!t.has("/tmp/b"));
}
#[test]
fn a_press_a_key_and_the_wheel_close_it() {
    let mut t = bar();
    for act in [
        |t: &mut TestUi<Bar>| t.click("Save"),
        |t: &mut TestUi<Bar>| {
            t.key(Key::Escape);
        },
        |t: &mut TestUi<Bar>| {
            t.key(Key::Char('x'));
        },
        |t: &mut TestUi<Bar>| {
            t.scroll("Save", [0., 10.]);
        },
        |t: &mut TestUi<Bar>| t.window_event(WindowEvent::Focus(false)),
    ] {
        t.hover("Plain");
        t.advance(ms(400));
        t.hover("Save");
        t.advance(ms(600));
        assert!(t.has("Save the file"));
        act(&mut t);
        assert!(!t.has("Save the file"));
        // It does not come back while the pointer stays.
        t.advance(ms(2000));
        assert!(!t.has("Save the file"));
        t.window_event(WindowEvent::Focus(true));
    }
}
#[test]
fn the_focus_opens_it_only_by_key() {
    let mut t = bar();
    t.key(Key::Tab);
    assert_eq!(t.focused().unwrap().text, "Save");
    t.advance(ms(600));
    assert!(t.has("Save the file"));
    t.key(Key::Tab);
    assert!(!t.has("Save the file"));
    t.click("Save");
    t.hover("Plain");
    t.advance(ms(1000));
    assert!(!t.has("Save the file"));
}
#[test]
fn inert_content_takes_no_input_and_looks_the_same() {
    let mut t = bar();
    t.hover("Save");
    t.advance(ms(600));
    t.update(|this, _| this.is_away.set(true));
    assert!(!t.has("Save the file"));
    let save = t.find("Save");
    assert!(!save.is_disabled && save.opacity == 1.);
    // `click` of the test finds that nothing takes it, so the pointer goes directly.
    t.window().pointer_moved(save.center());
    t.window().pointer_pressed(PointerButton::Primary);
    t.window().pointer_released(PointerButton::Primary);
    t.settle();
    t.advance(ms(1000));
    t.key(Key::Tab);
    assert!(t.focused().is_none() && !t.has("Save the file"));
    assert_eq!(t.read(|this| this.clicks.get()), 0);
    t.update(|this, _| this.is_away.set(false));
    t.click("Save");
    assert_eq!(t.read(|this| this.clicks.get()), 1);
}

struct Rows(ListValue<u32>, Value<Option<u32>>);
impl View for Rows {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.each(&self.0, |ui| {
            ui.text(|_, n, out| out.push(&format!("row {}", **n)))
                .bind_tooltip(|_, n, out| out.push(&format!("about {}", **n)));
        });
        ui.dialog(&self.1, |_, _, ui| {
            ui.button("inside").tooltip("in the dialog");
        });
    }
}
#[test]
fn rows_and_dialogs_have_tooltips() {
    let rows = ListValue::from([1, 2, 3]);
    let mut t = TestUi::new(Rows(rows, Value::new(None)), [400., 300.]);
    t.hover("row 2");
    t.advance(ms(600));
    assert!(t.has("about 2"));
    // The row goes, and the tooltip goes with it.
    t.update(|this, _| drop(this.0.remove_at(1)));
    assert!(!t.has("about 2"));
    t.update(|this, _| this.1.set(Some(1)));
    t.hover("inside");
    t.advance(ms(600));
    assert!(t.has("in the dialog"));
    t.update(|this, _| this.1.set(None));
    assert!(!t.has("in the dialog") && !t.window().needs_frame());
}

struct Place(Movable, Value<bool>);
impl View for Place {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.block().height(100.);
        ui.when(
            |this| this.1.get(),
            |this, ui| {
                ui.movable(&this.0);
            },
        );
    }
}
#[test]
fn a_tooltip_works_in_content_that_moves() {
    let bar = Entity::new(Bar::new());
    let content = Movable::new(&bar);
    let first = Value::new(true);
    let mut t = TestUi::new(Place(content.clone(), first.clone()), [400., 300.]);
    let second = Value::new(false);
    let other = t.open(&Entity::new(Place(content, second.clone())), [400., 300.]);
    t.hover("Open");
    t.advance(ms(600));
    assert!(t.has("/tmp/a"));
    first.set(false);
    second.set(true);
    t.settle();
    assert!(!t.has("/tmp/a"));
    t.switch_to(other);
    assert!(!t.has("/tmp/a"));
    t.hover("Open");
    t.advance(ms(600));
    bar.update(|this, _| this.path.set("/tmp/moved".into()));
    t.settle();
    assert!(t.has("/tmp/moved"));
}

struct Cards {
    wide: Value<bool>,
    pressed: Value<u32>,
}
impl View for Cards {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.block().height(20.);
        ui.part(|this, ui| {
            for name in ["ann", "bob"] {
                ui.label(name)
                    .width(if this.wide.get() { 80. } else { 40. });
                ui.hover_card(move |_, ui| {
                    ui.label(format!("card of {name}"));
                    ui.button(format!("call {name}"))
                        .on_click(|this, _| this.pressed.update(|n| *n += 1));
                })
                .side(Side::Right)
                .distance(9.);
            }
        });
        ui.label("far").translate([200., 100.]);
    }
}
#[test]
fn a_hover_card_stays_while_the_pointer_is_in_it() {
    let view = Cards {
        wide: Value::new(false),
        pressed: Value::new(0),
    };
    let mut t = TestUi::new(view, [400., 300.]);
    t.hover("ann");
    t.advance(ms(599));
    assert!(!t.has("card of ann"));
    t.advance(ms(1));
    assert!(t.has("card of ann") && !t.has("card of bob"));
    assert_eq!(t.find("card of ann").rect[0], 40. + 9.);
    // Across the gap and into the card.
    t.hover("far");
    t.advance(ms(200));
    t.hover("call ann");
    t.advance(ms(1000));
    t.click("call ann");
    assert_eq!(t.read(|this| this.pressed.get()), 1);
    // The part around it runs again, and the card stays open.
    t.update(|this, _| this.wide.set(true));
    assert!(t.has("card of ann"));
    t.hover("far");
    t.advance(ms(299));
    assert!(t.has("card of ann"));
    t.advance(ms(1));
    assert!(!t.has("card of ann") && !t.window().needs_frame());
    t.hover("bob");
    t.advance(ms(600));
    assert!(t.has("card of bob"));
    t.key(Key::Escape);
    assert!(!t.has("card of bob"));
    assert!(t.find_all(Role::Button).is_empty());
}
