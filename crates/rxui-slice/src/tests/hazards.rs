//! Findings of two reviews, each with the program that showed it.
use super::{Test, docking::Desk, logged};
use crate::{Entity, ListValue, Movable, TestUi, Ui, Value, View};
use std::fmt::Write;

/// Reads a plain field in each kind of function.
struct Plain {
    n: u32,
    rows: ListValue<u32>,
}
impl View for Plain {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            ui.text(|this, out| write!(out, "text{}", this.n));
            ui.button("")
                .bind_text(|this, out| write!(out, "button{}", this.n));
            ui.block().bind_width(|this| this.n as f32).height(1.);
            ui.when(
                |this| this.n % 2 == 0,
                |this, ui| {
                    ui.label(format!("even{}", this.n));
                },
            );
            ui.part(|_, ui| {
                ui.text(|this, out| write!(out, "inside{}", this.n));
            });
            ui.each(&self.rows, |ui| {
                ui.text(|this, row, out| write!(out, "row{}", this.n + **row));
                ui.when(
                    |this, _| this.n > 5,
                    |_, _, ui| {
                        ui.text(|this, out| write!(out, "large{}", this.n));
                    },
                );
            });
        });
    }
}
fn plain() -> Entity<Plain> {
    let rows = ListValue::new([10, 20]);
    Entity::new(Plain { n: 1, rows })
}
fn set(view: &Entity<Plain>, n: u32) {
    view.update(|this, cx| {
        this.n = n;
        cx.notify();
        cx.notify();
    });
}

#[test]
fn notify_reaches_everything_that_reads_a_plain_field() {
    logged();
    let view = plain();
    let mut t = Test::of(&view, [400., 300.]);
    let before = t.text();
    assert_eq!(before, "text1 button1 inside1 row11 row21");
    for n in [2, 6, 7, 1] {
        set(&view, n);
        t.frame();
        t.compare_with_new("after notify");
    }
    assert_eq!(t.text(), before);
    #[cfg(debug_assertions)]
    t.window.set_checks(false);
    // Several calls count once: seven bindings and the condition.
    set(&view, 3);
    let counts = t.frame();
    assert_eq!((counts.bindings, counts.parts), (7, 3));
    // Without a call, nothing runs, and a value runs only what follows it.
    view.update(|this, _| this.n = 4);
    assert_eq!(t.frame().bindings, 0);
    assert_eq!(logged(), [""; 0]);
}

/// Shows a control whose own fields change.
struct Holder;
struct Clicks(u32);
impl View for Holder {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.control(Clicks(0), |_, ui| {
            ui.button("")
                .bind_text(|this, out| write!(out, "clicks{}", this.0))
                .on_click(|this, cx| {
                    this.0 += 1;
                    cx.notify();
                });
        });
    }
}
#[test]
fn notify_works_in_a_control() {
    let mut t = TestUi::new(Holder, [200., 100.]);
    t.click("clicks0");
    t.click("clicks1");
    assert_eq!(t.texts(), ["clicks2"]);
}

/// Shows a movable while a value is true.
struct Panels(Value<bool>, Movable);
impl View for Panels {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.when(
            |this| this.0.get(),
            |this, ui| {
                ui.movable(&this.1);
            },
        );
    }
}
#[test]
fn notify_waits_for_hidden_panels_and_wakes_only_windows_with_the_view() {
    let view = plain();
    let movable = Movable::new(&view);
    let [here, there] =
        [true, false].map(|on| Entity::new(Panels(Value::new(on), movable.clone())));
    let shown = |view: &Entity<Panels>, on| view.read(|v| v.0.set(on));
    let mut desk = Desk::default();
    let [a, b] = [&here, &there].map(|view| desk.open(view, [400., 300.], 1.));
    let other = desk.open(&Entity::new(Holder), [200., 100.], 1.);
    desk.frames(false);
    set(&view, 2);
    assert!(!desk.on(other).needs_frame());
    desk.frames(false);
    assert!(
        desk.text(a)
            .starts_with("text2 button2 even2 inside2 row12")
    );
    // Nothing runs while it is hidden. In the other window, it has the change.
    shown(&here, false);
    desk.frames(false);
    set(&view, 3);
    set(&view, 8);
    desk.frames(false);
    assert_eq!(desk.text(a), "");
    shown(&there, true);
    desk.frames(false);
    assert!(
        desk.text(b)
            .starts_with("text8 button8 even8 inside8 row18 large8")
    );
    set(&view, 1);
    desk.frames(true);
    assert_eq!(desk.text(b), "text1 button1 inside1 row11 row21");
}

#[cfg(debug_assertions)]
#[test]
fn a_plain_field_that_a_row_captured_is_reported() {
    struct Units(&'static str, ListValue<u32>);
    impl View for Units {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let unit = self.0;
            ui.each(&self.1, move |ui| {
                ui.text(move |_, row, out| write!(out, "{}{unit}", **row));
                ui.part(move |_, _, ui| {
                    ui.label(unit);
                });
                ui.text(|this, _, out| out.push(this.0));
            });
        }
    }
    logged();
    let mut t = TestUi::new(Units("V", ListValue::new([1, 2])), [300., 200.]);
    t.update(|this, _| this.1.push(3));
    assert_eq!(t.warnings(), []);
    t.update(|this, cx| {
        this.0 = "A";
        cx.notify();
    });
    let warnings = t.warnings();
    assert_eq!(warnings.len(), 2, "{warnings:#?}");
    assert!(warnings.iter().all(|w| w.message.contains("captured")));
}
#[cfg(debug_assertions)]
#[test]
fn an_update_without_notify_is_reported_also_outside_of_listeners() {
    let mut t = TestUi::of(&plain(), [400., 300.]);
    t.update(|this, _| this.n = 2);
    let warnings = t.warnings();
    assert!(!warnings.is_empty());
    assert!(
        warnings
            .iter()
            .all(|w| w.message.contains("Call `cx.notify()`"))
    );
}
