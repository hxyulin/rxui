//! What stays when all views are built with other code. Functions that change places stand for the
//! code before and after an edit.
use super::reuse::sizes;
use crate::{
    Control, Derived, ElementRef, Entity, Find, ListValue, Movable, RowHeight, TestUi, Ui, Value,
    View, derive, tree::Kind,
};
use std::cell::Cell;

type Code<V> = fn(&V, &mut Ui<'_, V>);

/// Shows a number that no other one has, and keeps it.
struct Own(&'static str);
thread_local! {
    static NEXT: Cell<u32> = const { Cell::new(0) };
    static VERSION: Cell<u32> = const { Cell::new(1) };
}
impl<V: 'static> Control<V> for Own {
    fn show(self, ui: &mut Ui<'_, V>) {
        let number = ui.keep("number", || {
            NEXT.set(NEXT.get() + 1);
            Value::new(NEXT.get())
        });
        let name = self.0;
        ui.control(number, move |number, ui| {
            // An inner control has this place around it.
            let inner = ui.keep("inner", || number.get() * 10);
            ui.label(format!("{name} {} {inner}", number.get()));
        });
    }
}

struct Page {
    code: Cell<Code<Self>>,
    count: Value<u32>,
    text: Value<String>,
    open: Value<bool>,
    rows: ListValue<u32>,
    movable: Value<Option<Movable>>,
    twice: Derived<u32>,
    field: ElementRef,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        self.code.get()(self, ui);
    }
}
fn page(code: Code<Page>) -> TestUi<Page> {
    let count = Value::new(3);
    TestUi::new(
        Page {
            code: Cell::new(code),
            twice: count.derive(|count| count * VERSION.get()),
            count,
            text: Value::default(),
            open: Value::new(true),
            rows: ListValue::from_iter(0..40),
            movable: Value::new(None),
            field: ElementRef::new(),
        },
        [400., 300.],
    )
}
/// Goes on with other code.
fn edit(t: &mut TestUi<Page>, code: Code<Page>) {
    t.view().peek(|page| page.code.set(code));
    assert_eq!(t.reload(), 0);
    t.frame();
}

#[test]
fn a_control_whose_line_moved_keeps_its_state() {
    fn before(this: &Page, ui: &mut Ui<'_, Page>) {
        ui.add(Own("first"));
        ui.part(|this: &Page, ui| {
            this.count.get();
            ui.add(Own("inside"));
        });
        for _ in 0..2 {
            ui.add(Own("again"));
        }
        ui.add_keyed("key", Own("keyed"));
        let _ = this;
    }
    fn after(this: &Page, ui: &mut Ui<'_, Page>) {
        ui.label("a new line");

        ui.add(Own("first"));
        ui.part(|this: &Page, ui| {
            this.count.get();

            ui.add(Own("inside"));
        });
        ui.add_keyed("key", Own("keyed"));
        for _ in 0..2 {
            ui.add(Own("again"));
        }
        ui.add(Own("last"));
        let _ = this;
    }
    NEXT.set(0);
    let mut t = page(before);
    let old = [
        "first 1 10",
        "again 2 20",
        "again 3 30",
        "keyed 4 40",
        "inside 5 50",
    ];
    let has = |t: &TestUi<Page>, all: &[&str]| {
        let texts = t.texts();
        for text in all {
            assert!(
                texts.iter().any(|t| t == text),
                "{text} is not in {texts:?}"
            );
        }
    };
    has(&t, &old);
    for _ in 0..3 {
        edit(&mut t, after);
        has(&t, &old);
        has(&t, &["last 6 60"]);
        // The part runs again with the same code.
        t.update(|this, _| this.count.update(|count| *count += 1));
        t.frame();
        has(&t, &old);
        edit(&mut t, before);
        has(&t, &old);
        assert!(!t.has(Find::containing("last")));
        NEXT.set(5);
    }
}

fn rows(this: &Page, ui: &mut Ui<'_, Page>) {
    ui.list(&this.rows, RowHeight::measured(20.), |ui| {
        ui.row().show(|ui| {
            ui.text(|_, row, out| write!(out, "row {}", **row));
            ui.part(|this, row, ui| {
                ui.add(Own("own"));
                if **row == 12 {
                    ui.text_input(&this.text).reference(&this.field);
                }
            });
        });
    })
    .height(100.);
}
fn other_rows(this: &Page, ui: &mut Ui<'_, Page>) {
    ui.list(&this.rows, RowHeight::measured(20.), |ui| {
        ui.column().show(|ui| {
            ui.label("above");
            ui.row().show(|ui| {
                ui.text(|_, row, out| write!(out, "new row {}", **row));
                ui.button("choose");
                ui.part(|this, row, ui| {
                    ui.add(Own("own"));
                    if **row == 12 {
                        ui.text_input(&this.text).reference(&this.field);
                    }
                });
            });
        });
    })
    .height(100.);
}
#[test]
fn rows_with_other_elements_keep_their_content() {
    let mut t = page(rows);
    let list = |t: &mut TestUi<Page>| {
        let tree = &t.window().tree;
        let all = 0..tree.heads.len() as u32;
        let mut lists = all.filter(|e| tree.heads[*e as usize].kind == Kind::List);
        lists.next().unwrap()
    };
    let e = list(&mut t);
    t.scroll(Find::text("row 1"), [0., 205.]);
    t.frame();
    let field = t.read(|this| this.field.clone());
    t.click(&field);
    t.write("some");
    let owned = |t: &TestUi<Page>| -> Vec<String> {
        let texts = t.texts().into_iter();
        texts.filter(|text| text.starts_with("own")).collect()
    };
    // The first row in sight stays there, although all rows get another height.
    let first = |t: &TestUi<Page>| {
        let rows = t.find_all(Find::containing("row ")).into_iter();
        let seen = rows.filter(|row| row.visible[3] > 0.);
        let numbers = seen.map(|row| row.text.rsplit(' ').next()?.parse::<u32>().ok());
        numbers.min().flatten()
    };
    let (before, top) = (owned(&t), first(&t));
    assert!(top > Some(5) && before.len() > 3, "{top:?} {before:?}");
    for code in [other_rows as Code<Page>, rows, other_rows] {
        edit(&mut t, code);
        assert_eq!(list(&mut t), e);
        assert_eq!(first(&t), top);
        let after = owned(&t);
        assert!(before.iter().any(|own| after.contains(own)), "{after:?}");
        // It has the focus, and goes on after what it has.
        t.write("+");
    }
    assert_eq!(t.read(|this| this.text.get()), "some+++");
    assert!(t.has("new row 11") && !t.has("row 11"));

    // A button of the template.
    t.click(Find::text("choose").nth(1));
    let focused = t.focused().expect("the button has the focus");
    edit(&mut t, |this, ui| {
        ui.list(&this.rows, RowHeight::measured(20.), |ui| {
            ui.row().show(|ui| {
                ui.button("choose");
                ui.text(|_, row, out| write!(out, "row {}", **row));
            });
        })
        .height(100.);
    });
    assert!(t.warnings().is_empty(), "{:?}", t.warnings());
    let again = t.focused().expect("the button still has it");
    assert_eq!(again.text, focused.text);
    assert!(!t.has(Find::containing("own")));
}

#[test]
fn popups_and_movables_stay_also_out_of_sight() {
    struct Panel;
    impl View for Panel {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let start = ui.keep("start", || VERSION.get());
            ui.label(format!("panel {} since {start}", VERSION.get()));
        }
    }
    fn code(this: &Page, ui: &mut Ui<'_, Page>) {
        ui.button("under");
        ui.popup(&this.open, |this, ui| {
            let start = ui.keep("start", || VERSION.get());
            ui.label(format!("popup {} since {start}", VERSION.get()));
            ui.text_input(&this.text).reference(&this.field);
        });
        ui.part(|this, ui| {
            if let Some(movable) = this.movable.get() {
                ui.movable(&movable);
            }
        });
    }
    VERSION.set(1);
    let mut t = page(code);
    let movable = Movable::new(&Entity::new(Panel));
    let show = |t: &mut TestUi<Page>, movable: Option<Movable>| {
        t.update(|this, _| this.movable.set(movable));
        t.frame();
    };
    show(&mut t, Some(movable.clone()));
    let field = t.read(|this| this.field.clone());
    t.click(&field);
    t.write("a");
    assert!(t.has("panel 1 since 1") && t.has("popup 1 since 1"));
    assert!(t.read(|this| this.twice.get()) == 3);

    VERSION.set(2);
    edit(&mut t, code);
    assert!(t.has("panel 2 since 1") && t.has("popup 2 since 1"));
    // A derived value has the new function, although its source is the same.
    assert_eq!(t.read(|this| this.twice.get()), 6);
    t.write("b");
    assert_eq!(t.read(|this| this.text.get()), "ab");

    // It is in no window during the next edit.
    show(&mut t, None);
    VERSION.set(3);
    edit(&mut t, code);
    show(&mut t, Some(movable));
    assert!(t.has("panel 3 since 1"), "{:?}", t.texts());
    VERSION.set(1);
}

#[test]
fn a_panic_keeps_what_was_there() {
    let mut t = page(|_, ui| {
        ui.label("old");
        ui.part(|_, ui| {
            ui.label("old part");
        });
    });
    // Only the part fails.
    t.view().peek(|page| {
        page.code.set(|_, ui| {
            ui.label("new");
            ui.part(|_, _| panic!("on purpose"));
        });
    });
    assert_eq!(t.reload(), 1);
    t.frame();
    assert!(t.has("new") && t.has("old part"), "{:?}", t.texts());
    t.view()
        .peek(|page| page.code.set(|_, _| panic!("on purpose")));
    assert_eq!(t.reload(), 1);
    t.frame();
    assert!(t.has("new") && t.has("old part"));
    edit(&mut t, |_, ui| {
        ui.label("repaired");
    });
    assert_eq!(t.texts(), ["repaired"]);
}

#[test]
fn a_thousand_edits_leave_nothing_behind() {
    fn code(this: &Page, ui: &mut Ui<'_, Page>) {
        ui.add(Own("one"));
        ui.label(derive({
            let count = this.count.clone();
            move || count.get() + 1
        }));
        rows(this, ui);
        ui.popup(&this.open, |this, ui| {
            ui.label(&this.count).opacity(0.5);
            ui.add(Own("popup"));
        });
    }
    fn other(this: &Page, ui: &mut Ui<'_, Page>) {
        ui.label(&this.count).opacity(0.5);
        ui.add(Own("one"));
        other_rows(this, ui);
        ui.canvas(|this, canvas| {
            this.count.get();
            let _ = canvas;
        });
        ui.popup(&this.open, |this, ui| {
            ui.scroll().show(|ui| {
                ui.label(&this.count);
            });
            ui.add(Own("popup"));
        });
    }
    let mut t = page(code);
    let count = t.read(|this| this.count.clone());
    let mut most = None;
    for turn in 0..500 {
        edit(&mut t, other);
        edit(&mut t, code);
        let now = sizes(t.window(), &count);
        if turn < 5 {
            most = Some(now);
        }
        assert_eq!(most, Some(now), "after {} edits", turn * 2 + 2);
    }
    assert!(t.has(Find::containing("one")) && t.has("row 1"));
}
