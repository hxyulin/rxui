//! Regression tests for recovery.
use rxui::*;
struct Rows(ListValue<u32>, Value<bool>);
impl View for Rows {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.part(|v, ui| {
            let s = if v.1.get() { "new" } else { "old" };
            ui.each(&v.0, |ui| {
                ui.variant(
                    |x| {
                        assert_ne!(*x, 3);
                        false
                    },
                    |ui| {
                        ui.label("other");
                    },
                );
                ui.label(s).bind_width(|_, _| 80.);
                ui.text(|_, x, o| o.push(&x.to_string()));
            });
        });
    }
}
#[test]
fn rows() {
    let rows = ListValue::from([1]);
    let f = Value::new(false);
    let mut t = TestUi::new(Rows(rows.clone(), f.clone()), [300., 200.]);
    f.set(true);
    t.settle();
    rows.set_at(0, 3);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.settle()));
    assert!(result.is_err());
    rows.set_at(0, 4);
    t.settle();
    assert!(t.texts().iter().any(|s| *s == "4"));
}

fn caught(f: impl FnOnce()) {
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).is_err());
}

#[test]
fn replacement_and_indices_are_atomic() {
    let rows = ListValue::from([1, 2]);
    let old = Row::id(&rows.get_at(0).unwrap());
    caught(|| {
        rows.replace([1, 2, 3], |n| {
            assert_ne!(*n, 3);
            *n
        })
    });
    caught(|| rows.move_row(0, 5));
    caught(|| {
        rows.insert(4, 3);
    });
    assert_eq!(rows.len(), 2);
    assert_eq!(rows.position(old), Some(0));
    rows.move_row(0, 1);
    assert_eq!(rows.position(old), Some(1));
}

#[test]
fn derived_rows_retry_after_a_panic() {
    let input = Value::new(vec![1]);
    let rows = input.derive_list_by(|n| {
        assert_ne!(*n, 3);
        *n
    });
    let filtered = rows.derive_list(|rows| assert_ne!(*rows[0], 5));
    for n in 2..=20 {
        input.set(vec![n]);
        rows.with(|r| assert_eq!(*r[0], if n == 3 { 2 } else { n }));
        filtered.with(|r| assert_eq!(*r[0], if n == 3 || n == 5 { n - 1 } else { n }));
    }
}
#[test]
fn edits_and_remaining_handlers_survive_unwind() {
    let a = Value::new(1);
    let b = a.derive(|x| 2 * x);
    caught(|| {
        a.update(|x| {
            *x = 3;
            panic!()
        })
    });
    assert_eq!(b.get(), 6);
    caught(|| {
        a.update(|x| {
            *x = 4;
            panic!()
        })
    });
    assert_eq!(b.get(), 8);
    struct Page(bool);
    impl View for Page {
        fn build(&self, _: &mut Ui<'_, Self>) {}
    }
    let mut ui = TestUi::new(Page(false), [200., 100.]);
    ui.update(|_, cx| {
        cx.on_change(&a, |_, _, _| panic!("handler"));
        cx.on_change(&a, |v, _, _| v.0 = true)
    });
    a.set(5);
    caught(|| {
        ui.frame();
    });
    ui.frame();
    assert!(ui.read(|v| v.0));
}

#[test]
fn virtual_rows_recover_after_variant_panics() {
    struct Virtual(ListValue<u32>);
    impl View for Virtual {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.list(&self.0, 20., |ui| {
                ui.variant(
                    |n| {
                        assert_ne!(*n, 3);
                        false
                    },
                    |ui| {
                        ui.label("other");
                    },
                );
                ui.text(|_, n, out| out.push(&n.to_string()));
            });
        }
    }
    let rows = ListValue::from([1, 2]);
    let mut ui = TestUi::new(Virtual(rows.clone()), [300., 200.]);
    for n in 4..64 {
        rows.set_at(0, 3);
        caught(|| ui.settle());
        rows.set_at(0, n);
        ui.settle();
        assert!(ui.texts().contains(&n.to_string()));
    }
}

#[test]
fn first_condition_and_part_can_retry() {
    struct Conditional(Value<u32>);
    impl View for Conditional {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.when(
                |v| {
                    assert_ne!(v.0.get(), 0);
                    true
                },
                |v, ui| {
                    assert_ne!(v.0.get(), 1);
                    ui.label("ready");
                },
            );
        }
    }
    let state = Value::new(0);
    let mut ui = TestUi::new(Conditional(state.clone()), [300., 200.]);
    state.set(1);
    ui.settle();
    state.set(2);
    ui.settle();
    assert!(ui.texts().contains(&"ready".to_string()));
}
