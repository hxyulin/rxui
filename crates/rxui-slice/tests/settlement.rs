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
