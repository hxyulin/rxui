//! Regression tests for settlement.
use rxui_slice::*;
use std::{cell::Cell, rc::Rc};
#[test]
fn nested() {
    let a = Value::new(1);
    let b = a.derive(|n| n * 2);
    b.with(|_| {
        a.set(2);
        assert_eq!(b.get(), 2)
    });
    assert_eq!(b.get(), 4);
}
#[test]
fn feedback() {
    let runs = Rc::new(Cell::new(0));
    let input = Value::new(0);
    let d = derive({
        let runs = runs.clone();
        let input = input.clone();
        move || {
            let n = input.get();
            runs.set(runs.get() + 1);
            if n > 0 && n < 10000 {
                input.set(n + 1)
            }
            n
        }
    });
    input.set(1);
    d.get();
    assert!(runs.get() <= 101);
}

#[test]
fn long_chains_are_not_feedback() {
    let input = Value::new(1);
    let mut chain = vec![input.derive(|n| n + 1)];
    for _ in 1..512 {
        chain.push(chain.last().unwrap().derive(|n| n + 1));
    }
    input.set(2);
    assert_eq!(chain.last().unwrap().get(), 514);
    while chain.pop().is_some() {}
}

#[test]
fn nested_list_reads_hold_the_published_rows() {
    let input = ListValue::new([1]);
    let rows = derive_list(&input, |_| {});
    rows.with(|_| {
        input.push(2);
        assert_eq!(rows.with(|r| r.len()), 1);
    });
    assert_eq!(rows.with(|r| r.len()), 2);
}

struct Label(Derived<i32>);
impl View for Label {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label(&self.0);
    }
}

#[test]
fn a_nested_read_wakes_a_sleeping_window() {
    let source = Value::new(1);
    let double = source.derive(|n| n * 2);
    let mut ui = TestUi::new(Label(double.clone()), [100., 30.]);
    assert!(!ui.window().needs_frame());
    double.with(|_| {
        source.set(2);
        assert_eq!(double.get(), 2);
        assert!(ui.window().needs_frame());
    });
    assert!(ui.window().needs_frame());
    ui.frame();
    assert_eq!(ui.texts(), ["4"]);
    assert!(!ui.window().needs_frame());
}

#[test]
fn a_blocked_or_panicking_retry_does_not_spin() {
    let source = Value::new(0);
    let value = source.derive(|n| {
        assert_eq!(*n % 2, 0);
        *n
    });
    let mut ui = TestUi::new(Label(value.clone()), [100., 30.]);
    for n in 1..=32 {
        value.with(|_| {
            source.set(n);
            value.get();
            ui.frame();
            assert!(!ui.window().needs_frame());
        });
        assert!(ui.window().needs_frame());
        ui.frame();
        assert!(!ui.window().needs_frame());
        assert_eq!(ui.texts(), [(n - n % 2).to_string()]);
    }
}
