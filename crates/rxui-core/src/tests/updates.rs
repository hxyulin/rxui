use super::{Test, VIDEO, logged};
use crate::{
    Cx, Entity, Key, ListValue, Listener, Role, Sources, TestUi, Ui, Value, View, derive,
    scene::{Color, VideoId},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

struct Counter {
    count: Value<i32>,
    open: Value<bool>,
    plain: i32,
}
impl Counter {
    fn new() -> Self {
        Self {
            count: Value::new(1),
            open: Value::new(false),
            plain: 5,
        }
    }
}
impl View for Counter {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label("fixed");
        ui.label(&self.count).width(80.);
        ui.label(self.count.derive(|c| c % 2 == 0));
        ui.button("more")
            .on_click(|this, _| this.count.update(|c| *c += 1));
        ui.when(
            |this| this.open.get(),
            |this, ui| {
                ui.label("open");
                ui.label(&this.count);
            },
        );
        ui.part(|this, ui| {
            if this.plain > 5 {
                ui.label("large");
            }
            ui.label(format_args!("plain {}", this.plain));
        });
    }
}

#[test]
fn a_value_updates_only_what_follows_it() {
    let mut t = Test::new(Counter::new());
    assert_eq!(t.screen.text(), "fixed 1 false more plain 5");
    let quiet = t.frame();
    assert_eq!(
        (quiet.bindings, quiet.laid_out, quiet.texts, quiet.instances),
        (0, 0, 0, 0)
    );
    let count = t.view.peek(|v| v.count.clone());
    // Several changes before a frame run each binding once.
    count.set(2);
    count.set(4);
    count.set(3);
    let frame = t.frame();
    // The derived value stays `false`, so its label does not run.
    assert_eq!((frame.values, frame.bindings, frame.parts), (3, 1, 0));
    // The label has a fixed width.
    assert_eq!((frame.laid_out, frame.texts), (0, 1));
    assert_eq!(t.screen.text(), "fixed 3 false more plain 5");
    count.set(3);
    assert_eq!(t.frame().bindings, 0);
    t.click("more");
    assert_eq!(t.text(), "fixed 4 true more plain 5");
}
#[test]
fn when_adds_and_removes_elements() {
    let mut t = Test::new(Counter::new());
    let (open, count) = t.view.peek(|v| (v.open.clone(), v.count.clone()));
    open.set(true);
    assert_eq!(t.text(), "fixed 1 false more open 1 plain 5");
    t.compare_with_new("open");
    open.set(false);
    count.set(7);
    // The binding inside is gone and does not run, although its value changed.
    assert_eq!(t.frame().bindings, 2);
    assert_eq!(t.screen.text(), "fixed 7 false more plain 5");
    t.compare_with_new("closed");
}
#[test]
fn a_part_runs_after_notify_and_keeps_elements() {
    let mut t = Test::new(Counter::new());
    let label = t.find("plain 5");
    t.view.update(|v, cx| {
        v.plain = 6;
        cx.notify();
        cx.notify();
    });
    let frame = t.frame();
    // The condition runs too, because it can read the field.
    assert_eq!((frame.parts, frame.bindings), (1, 1));
    assert_eq!(t.screen.text(), "fixed 1 false more large plain 6");
    // The label is found by its kind although one is before it now. It keeps its place in
    // memory only if nothing of the same kind comes first, so a key is needed for state.
    assert_ne!(t.find("plain 6"), label);
    t.compare_with_new("after notify");
}
#[test]
fn followers_end_with_their_element() {
    let mut t = Test::new(Counter::new());
    let (open, count) = t.view.peek(|v| (v.open.clone(), v.count.clone()));
    for i in 0..200 {
        open.set(i % 2 == 0);
        t.frame();
    }
    assert!(count.followers() < 40, "{} followers", count.followers());
    drop(t);
    count.set(100);
}

#[test]
fn a_view_in_two_placements_shares_values_but_not_state() {
    struct Child {
        text: Value<String>,
    }
    impl View for Child {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let opened = ui.keep("opened", || Entity::new(Counter::new()));
            ui.label(&self.text);
            let count = opened.peek(|c| c.count.clone());
            ui.control(count.clone(), |_, ui| {
                ui.button(count)
                    .on_click(|count, _| count.update(|c| *c += 1));
            });
        }
    }
    struct Twice(Entity<Child>);
    impl View for Twice {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.view(&self.0);
            ui.view(&self.0);
        }
    }
    let text = Value::new("a".to_owned());
    let child = Entity::new(Child { text: text.clone() });
    let mut t = Test::new(Twice(child.clone()));
    let mut other = Test::of(&child, [200., 100.]);
    assert_eq!(t.screen.text(), "a 1 a 1");
    t.click("1");
    assert_eq!(t.text(), "a 2 a 1");
    text.set("b".to_owned());
    let frame = t.frame();
    assert_eq!((frame.bindings, t.screen.text().as_str()), (2, "b 2 b 1"));
    // The other window gets the same change in its own frame.
    assert_eq!(
        (other.frame().bindings, other.screen.text().as_str()),
        (1, "b 1")
    );
}

#[test]
fn switch_starts_again_for_another_variant() {
    struct Pick(Value<Option<i32>>);
    impl View for Pick {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.switch(&self.0, |_, item, ui| match item {
                Some(n) => {
                    ui.label(format!("some {n}"));
                }
                None => {
                    ui.label("none");
                }
            });
            // Numbers with the same tens are the same item.
            ui.switch_by(
                &self.0,
                |n| n.map(|n| n / 10),
                |_, item, ui| {
                    ui.label(format!("by {}", item.unwrap_or(-1)));
                },
            );
        }
    }
    let value = Value::new(None);
    let mut t = Test::new(Pick(value.clone()));
    let birth = |t: &Test<Pick>, s: &str| t.window.tree.heads[t.find(s) as usize].birth;
    let none = birth(&t, "none");
    value.set(Some(1));
    assert_eq!(t.text(), "some 1 by 1");
    let [some, by] = ["some 1", "by 1"].map(|s| birth(&t, s));
    assert_ne!(none, some);
    value.set(Some(2));
    assert_eq!(t.text(), "some 2 by 2");
    assert_ne!(birth(&t, "some 2"), some);
    assert_eq!(birth(&t, "by 2"), by);
    value.set(Some(10));
    assert_eq!(t.text(), "some 10 by 10");
    assert_ne!(birth(&t, "by 10"), by);
}

#[test]
fn when_some_keeps_its_elements_while_there_is_something() {
    struct Note(Value<Option<String>>, Value<String>);
    impl View for Note {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.when_some(&self.0, |this, note, ui| {
                let first = ui.keep("first", || note.clone());
                ui.label(format!("{note} after {first}"));
                ui.text_input(&this.1);
            });
            ui.label("end");
        }
    }
    let note = Value::new(None);
    let text = Value::new("text".to_owned());
    let mut t = TestUi::new(Note(note.clone(), text.clone()), [300., 200.]);
    assert_eq!(t.texts(), ["end"]);
    note.set(Some("a".to_owned()));
    t.settle();
    t.click(Role::TextInput);
    t.key(Key::Home);
    note.set(Some("b".to_owned()));
    t.settle();
    // The state, the focus and the caret stay.
    assert!(t.has("b after a"), "{:?}", t.texts());
    assert!(t.find(Role::TextInput).has_focus);
    t.write("more ");
    assert_eq!(text.get(), "more text");
    note.set(None);
    t.settle();
    assert_eq!(t.texts(), ["end"]);
    note.set(Some("c".to_owned()));
    t.settle();
    assert!(t.has("c after c") && !t.find(Role::TextInput).has_focus);
    assert_eq!(t.warnings(), []);
}

#[test]
fn properties_follow_values_and_derived_values() {
    struct Bar {
        part: Value<f32>,
        high: Value<bool>,
    }
    impl View for Bar {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let (part, high) = (self.part.clone(), self.high.clone());
            let level = derive(move || part.with(|p| *p > 0.5) || high.get());
            ui.stack().width(200.).height(20.).show(|ui| {
                ui.block()
                    .height(20.)
                    .width(self.part.derive(|p| p * 200.))
                    .background(level.derive(|high| match high {
                        true => Color::theme(1),
                        false => Color::theme(2),
                    }));
            });
            ui.label((&self.part, &self.high).derive(|p, h| format!("{p} {h}")));
        }
    }
    let (part, high) = (Value::new(0.25), Value::new(false));
    let mut t = Test::new(Bar {
        part: part.clone(),
        high: high.clone(),
    });
    let bar = |t: &Test<Bar>| (t.screen.shown()[0].rect[2], t.screen.shown()[0].color);
    assert_eq!(bar(&t), (50., Color::theme(2)));
    part.set(0.75);
    // The width, the color and the label.
    assert_eq!(t.frame().bindings, 3);
    assert_eq!(bar(&t), (150., Color::theme(1)));
    // The derived value stays the same, so only the label runs.
    high.set(true);
    assert_eq!(t.frame().bindings, 1);
}
#[test]
fn opacity_and_translation_write_one_entry() {
    struct Fade(Value<f32>, Value<[f32; 2]>);
    impl View for Fade {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().opacity(&self.0).translate(&self.1).show(|ui| {
                ui.label("some text");
            });
        }
    }
    let (opacity, by) = (Value::new(1.), Value::new([0.; 2]));
    let mut t = Test::new(Fade(opacity.clone(), by.clone()));
    // The first step makes the element visible from anywhere; it writes nothing either.
    for (o, x) in [(0.5, 10.), (0.25, 20.)] {
        opacity.set(o);
        by.set([x, 0.]);
        let frame = t.frame();
        assert_eq!((frame.laid_out, frame.instances, frame.texts), (0, 0, 0));
        let first = &t.screen.shown()[0];
        assert_eq!((first.opacity, first.rect[0]), (o, x));
    }
}

#[test]
fn building_again_keeps_elements_and_replaces_functions() {
    struct Code {
        version: Cell<i32>,
        count: Value<i32>,
        broken: Cell<bool>,
    }
    impl View for Code {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let version = self.version.get();
            let kept = ui.keep("own", || version);
            if version > 1 {
                ui.label("new");
            }
            ui.scroll().height(40.).show(|ui| {
                for _ in 0..9 {
                    ui.label("row");
                }
            });
            ui.label(self.count.derive(move |c| c * version));
            ui.button("click").on_click(move |this, _| {
                this.count.update(|c| *c += version);
            });
            ui.label(format!("state {kept}"));
            assert!(!self.broken.get(), "broken on purpose");
        }
    }
    let count = Value::new(1);
    let mut t = Test::new(Code {
        version: Cell::new(1),
        count: count.clone(),
        broken: Cell::new(false),
    });
    t.window.pointer_moved([5., 5.]);
    assert!(t.window.wheel([0., 30.]));
    let scroll = t.kind(crate::tree::Kind::Scroll);
    t.view.peek(|v| v.version.set(10));
    t.window.rebuild();
    let text = t.text();
    assert!(text.starts_with("new row"), "{text}");
    assert!(text.ends_with("10 click state 1"), "{text}");
    assert_eq!(t.kind(crate::tree::Kind::Scroll), scroll);
    assert_eq!(t.window.tree.extra(scroll).unwrap().scroll, [0., 30.]);
    // Old bindings and listeners are gone.
    t.click("click");
    assert_eq!((count.get(), t.frame().bindings), (11, 1));
    assert!(t.screen.text().contains("110 click"));

    // A panic keeps everything, and the old functions go on.
    logged();
    t.view.peek(|v| (v.version.set(20), v.broken.set(true)));
    t.window.set_checks(false);
    let before = t.screen.shown();
    t.window.rebuild();
    t.frame();
    assert_eq!(t.screen.shown(), before);
    assert_eq!(logged().len(), 1);
    count.set(1);
    assert!(t.text().contains(" 10 click"));
}
#[test]
fn a_panic_in_a_binding_keeps_the_old_property() {
    struct Risky(Value<i32>);
    impl View for Risky {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.label(self.0.derive(|n| 100 / n));
            ui.text(|this, out| write!(out, "{}", 100 / this.0.get()));
            ui.label(&self.0);
        }
    }
    let value = Value::new(5);
    let mut t = Test::new(Risky(value.clone()));
    logged();
    value.set(0);
    assert_eq!(t.text(), "20 20 0");
    assert_eq!(logged().len(), 2);
    value.set(4);
    assert_eq!(t.text(), "25 25 4");
}
#[test]
fn a_panic_in_a_part_keeps_its_elements() {
    struct Risky(Value<i32>);
    impl View for Risky {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.part(|this, ui| {
                ui.label("first");
                ui.label(format!("{}", 100 / this.0.get()));
            });
        }
    }
    let value = Value::new(5);
    let mut t = Test::new(Risky(value.clone()));
    logged();
    value.set(0);
    assert_eq!(t.text(), "first 20");
    assert_eq!(logged().len(), 1);
    value.set(4);
    assert_eq!(t.text(), "first 25");
}

#[test]
fn debug_builds_find_plain_fields() {
    struct Wrong {
        plain: i32,
        shown: Value<bool>,
    }
    impl View for Wrong {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.label(format!("built {}", self.plain));
            ui.text(|this, out| write!(out, "bound {}", this.plain));
            ui.part(|this, ui| {
                ui.label(format!("part {}", this.plain));
            });
            ui.when(
                |this| this.shown.get(),
                |_, ui| {
                    ui.label("right");
                },
            );
        }
    }
    let shown = Value::new(false);
    let mut t = Test::new(Wrong {
        plain: 1,
        shown: shown.clone(),
    });
    logged();
    shown.set(true);
    t.frame();
    assert_eq!(logged(), [""; 0]);
    t.view.update(|v, _| v.plain = 2);
    t.frame();
    let found = logged();
    let expected = [("nothing follows", 1), ("cx.notify()", 2)];
    for (message, count) in expected {
        let n = found.iter().filter(|l| l.contains(message)).count();
        assert_eq!(n, count, "{message}: {found:#?}");
    }
    assert!(
        found.iter().all(|l| l.contains("updates.rs:")),
        "{found:#?}"
    );
    // Each place is reported once.
    t.view.update(|v, _| v.plain = 3);
    t.frame();
    assert_eq!(logged(), [""; 0]);
}

#[cfg(debug_assertions)]
#[test]
fn debug_builds_find_a_value_that_only_build_reads() {
    struct Wrong {
        shown: Value<u32>,
        unused: Value<u32>,
        first: Value<u32>,
        bound: Value<u32>,
        rows: ListValue<u32>,
    }
    impl View for Wrong {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.label(format!("wrong {}", self.shown.get()));
            // It is read, but nothing would look different.
            self.unused.get();
            let first = ui.keep("first", || self.first.get());
            ui.label(format!("first {first}"));
            ui.label(&self.bound);
            let shown = self.shown.get();
            ui.each(&self.rows, |row| {
                row.label(format!("row {shown}"));
            });
        }
    }
    let [shown, unused, first, bound] = [(); 4].map(|()| Value::new(1));
    let mut t = Test::new(Wrong {
        shown: shown.clone(),
        unused: unused.clone(),
        first: first.clone(),
        bound: bound.clone(),
        rows: ListValue::from([1]),
    });
    logged();
    for value in [&unused, &first, &bound] {
        value.set(2);
        assert!(t.window.needs_frame());
        t.frame();
        assert!(!t.window.needs_frame());
    }
    assert_eq!(logged(), [""; 0]);
    // No listener changes it, and nothing follows it.
    shown.set(2);
    assert!(t.window.needs_frame());
    t.frame();
    let found = logged();
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("updates.rs:") && found[0].contains("`ui.keep`"));
    // The place is reported once.
    shown.set(3);
    t.frame();
    assert_eq!(logged(), [""; 0]);
    // Without the check, nothing asks for a frame.
    t.window.set_checks(false);
    shown.set(4);
    assert!(!t.window.needs_frame());
}

#[test]
fn a_control_calls_the_application() {
    /// A combobox: its open state and highlight are its own.
    struct Combo {
        open: Value<bool>,
        choose: Listener<usize>,
    }
    fn combobox<V: 'static>(
        ui: &mut Ui<'_, V>,
        items: &'static [&'static str],
        choose: Listener<usize>,
    ) {
        let open = ui.keep("combo", Value::<bool>::default);
        let combo = Combo {
            open: open.clone(),
            choose,
        };
        ui.control(combo, |_, ui| {
            ui.button("choose").on_click(|this, _| this.open.toggle());
            ui.when(
                move |_| open.get(),
                move |_, ui| {
                    for (i, item) in items.iter().enumerate() {
                        ui.button(*item).on_click(
                            move |this: &mut Combo, _: &mut Cx<'_, Combo>| {
                                this.open.set(false);
                                this.choose.call(i);
                            },
                        );
                    }
                },
            );
        });
    }
    struct Form(Value<usize>);
    impl View for Form {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let choose = ui.listener(|this, i, _| this.0.set(i));
            combobox(ui, &["zero", "one", "two"], choose);
            ui.label(&self.0);
        }
    }
    let mut t = Test::new(Form(Value::new(9)));
    t.click("choose");
    assert_eq!(t.text(), "choose zero one two 9");
    t.click("two");
    assert_eq!(t.text(), "choose 2");
}
#[test]
fn state_ends_with_its_part() {
    struct Guarded(Value<bool>, Rc<()>);
    impl View for Guarded {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.when(
                |this| this.0.get(),
                |this, ui| {
                    let guard = this.1.clone();
                    ui.keep("guard", || guard);
                    let content = ui.content(|_, ui| {
                        ui.label("content");
                    });
                    ui.control((), |_, ui| ui.insert(&content));
                },
            );
        }
    }
    let (on, guard) = (Value::new(true), Rc::new(()));
    let mut t = Test::new(Guarded(on.clone(), guard.clone()));
    assert_eq!(
        (t.text().as_str(), Rc::strong_count(&guard)),
        ("content", 3)
    );
    on.set(false);
    t.frame();
    assert_eq!(Rc::strong_count(&guard), 2);
}
#[test]
fn views_and_controls_know_when_they_appear_and_leave() {
    type Log = Rc<RefCell<Vec<String>>>;
    struct Child(Log, &'static str, Value<bool>);
    impl View for Child {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.label(self.1);
            ui.on_mount(|this, _| {
                this.0.borrow_mut().push(format!("+{}", this.1));
                this.2.set(true);
            });
            ui.on_unmount(|this, _| this.0.borrow_mut().push(format!("-{}", this.1)));
            ui.when(
                |this| this.2.get(),
                |_, ui| {
                    ui.label("mounted");
                },
            );
        }
    }
    struct Outer {
        log: Log,
        shown: Value<u8>,
        first: Entity<Child>,
        second: Entity<Child>,
    }
    impl View for Outer {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.part(|this, ui| {
                let shown = this.shown.get();
                if shown & 1 != 0 {
                    ui.view(&this.first);
                }
                if shown & 2 != 0 {
                    ui.view(&this.second);
                }
                if shown & 4 != 0 {
                    // A control without elements of its own that end.
                    let log = this.log.clone();
                    ui.control(log, |_, ui| {
                        ui.on_mount(|log, _| log.borrow_mut().push("+c".into()));
                        ui.on_unmount(|log, _| log.borrow_mut().push("-c".into()));
                    });
                }
            });
        }
    }
    let log = Log::default();
    let take = || log.take().join(" ");
    let [first, second] =
        ["a", "b"].map(|name| Entity::new(Child(log.clone(), name, Value::new(false))));
    let shown = Value::new(1);
    let mut t = Test::new(Outer {
        log: log.clone(),
        shown: shown.clone(),
        first: first.clone(),
        second,
    });
    assert_eq!(take(), "+a");
    // What a hook changes shows in the same frame.
    assert_eq!(t.screen.text(), "a mounted");
    shown.set(6);
    t.frame();
    assert_eq!(take(), "-a +b +c");
    shown.set(7);
    t.frame();
    assert_eq!(take(), "+a");
    t.window.rebuild();
    t.frame();
    assert_eq!(take(), "");
    shown.set(3);
    t.frame();
    assert_eq!(take(), "-c");
    // The view is in a second window too, which closes while the view is updated.
    let other = Test::of(&first, [100., 100.]);
    assert_eq!(take(), "+a");
    first.update(|_, _| drop(other));
    assert_eq!(take(), "-a");
    drop(t);
    assert_eq!(take(), "-a -b");
}
#[test]
fn a_control_gets_new_arguments_and_keeps_its_state() {
    type Log = Rc<RefCell<Vec<String>>>;
    /// An inner control, inside another one.
    fn counter<V: 'static>(ui: &mut Ui<'_, V>, key: &'static str, log: &Log, step: i32) {
        struct Counting(Value<i32>, i32, &'static str, Log);
        let count = ui.keep(key, Value::<i32>::default);
        let this = Counting(count.clone(), step, key, log.clone());
        ui.control(this, |_, ui| {
            ui.on_mount(|this, _| this.3.borrow_mut().push(format!("+{}", this.2)));
            ui.on_unmount(|this, _| {
                let left = format!("-{}{}", this.2, this.1);
                this.3.borrow_mut().push(left);
            });
            ui.button(count.derive(move |n| format!("{key}{n}")))
                .on_click(|this, _| this.0.update(|n| *n += this.1));
        });
    }
    struct Frame(Value<i32>, Value<bool>, Log);
    impl View for Frame {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.part(|this, ui| {
                let step = this.0.get();
                let (first, log) = (this.1.get(), this.2.clone());
                ui.control((), |_, ui| {
                    if first {
                        counter(ui, "a", &log, step);
                    }
                    counter(ui, "b", &log, step);
                });
            });
        }
    }
    let (step, first, log) = (Value::new(1), Value::new(true), Log::default());
    let mut t = Test::new(Frame(step.clone(), first.clone(), log.clone()));
    let take = || log.take().join(" ");
    assert_eq!(take(), "+a +b");
    t.click("b0");
    t.frame();
    step.set(5);
    t.frame();
    t.click("b1");
    // The state stays, the argument is new, and nothing appears again.
    assert_eq!((t.text().as_str(), take().as_str()), ("a0 b6", ""));
    first.set(false);
    assert_eq!((t.text().as_str(), take().as_str()), ("b6", "-a5"));
    first.set(true);
    assert_eq!((t.text().as_str(), take().as_str()), ("a0 b6", "+a"));
}
#[test]
fn a_handler_waits_for_the_outermost_update() {
    struct Plain;
    let outer = Entity::new((0, None));
    let handler = Listener::new(
        outer.downgrade(),
        |this: &mut (i32, Option<Entity<Plain>>), n, _| {
            this.0 = n;
        },
    );
    let inner = Entity::new(Plain);
    outer.update(|this, _| {
        inner.update(|_, _| handler.call(5));
        assert_eq!(this.0, 0);
    });
    assert_eq!(outer.peek(|this| this.0), 5);
}
#[test]
fn views_and_values_end_with_the_window() {
    struct Leaf(
        Value<i32>,
        #[expect(dead_code, reason = "counts handles")] Rc<()>,
    );
    impl View for Leaf {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.label(&self.0).on_click(|_, _| ());
            ui.part(|this, ui| {
                ui.label(&this.0);
            });
        }
    }
    let guard = Rc::new(());
    let t = Test::new(Leaf(Value::new(1), guard.clone()));
    drop(t);
    assert_eq!(Rc::strong_count(&guard), 1);
}
#[test]
fn one_label_among_many_costs_one_binding() {
    struct Grid(Vec<Value<u32>>);
    impl View for Grid {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            for row in self.0.chunks(20) {
                ui.row().show(|ui| {
                    for cell in row {
                        ui.label(cell).width(52.);
                    }
                });
            }
        }
    }
    let cells: Vec<_> = (0..25_600).map(Value::new).collect();
    let view = Entity::new(Grid(cells.clone()));
    // Tall enough to show everything.
    let mut t = Test::of(&view, [1100., 25_600.]);
    t.window.set_checks(false);
    cells[12_345].set(7);
    let frame = t.frame();
    assert_eq!(
        (
            frame.values,
            frame.bindings,
            frame.laid_out,
            frame.texts,
            frame.draws
        ),
        (1, 1, 0, 1, 1)
    );
    // The old text had five digits, whose room is cleared.
    assert_eq!(frame.instances, 5);
}
#[test]
fn a_video_is_between_what_is_below_and_above() {
    struct Player(Value<f32>, Value<String>, Value<bool>);
    impl View for Player {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.scaled([200., 100.]).height(200.).show(|ui| {
                ui.label("below");
                ui.video(&VideoId(3))
                    .margin(10.)
                    .background(Color::theme(1));
                ui.label(&self.1).offset(self.0.derive(|x| [*x, 0.]));
            });
            ui.scroll().fill_width().height(100.).show(|ui| {
                ui.when(
                    |this| this.2.get(),
                    |_, ui| {
                        ui.video(&VideoId(4)).height(80.);
                    },
                );
                ui.block().height(200.);
                ui.label("end");
            });
        }
    }
    let (x, text, second) = (
        Value::new(0.),
        Value::new("hud".to_owned()),
        Value::new(false),
    );
    let mut t = Test::new(Player(x.clone(), text.clone(), second.clone()));
    let all = |t: &Test<Player>| -> String { t.screen.shown().iter().map(|s| s.glyph).collect() };
    assert_eq!(all(&t), "below□▷hud");
    let video = |t: &Test<Player>, n| {
        let mut shown = t.screen.shown().into_iter();
        shown.find(|s| s.kind == VIDEO + n).map(|s| s.rect)
    };
    // The canvas is scaled by 2.
    assert_eq!(video(&t, 3), Some([20., 20., 360., 160.]));
    let quiet = t.frame();
    assert_eq!((quiet.instances, quiet.draws), (0, 3));
    // A text that needs a new place in the buffer stays above the video.
    text.set("a much longer text".into());
    x.set(5.);
    t.frame();
    assert_eq!(all(&t), "below□▷amuchlongertext");
    second.set(true);
    t.frame();
    assert_eq!(video(&t, 4), Some([0., 200., 400., 80.]));
    assert_eq!(all(&t), "below□▷amuchlongertext▷");
    t.window.pointer_moved([5., 250.]);
    t.window.wheel([0., 30.]);
    // Scrolling moves it with its space, and writes the two scroll bars.
    assert_eq!(t.frame().instances, 2);
    assert_eq!(video(&t, 4), Some([0., 170., 400., 80.]));
    t.window.wheel([0., 500.]);
    t.frame();
    // The last box is the scroll bar.
    assert_eq!(
        (video(&t, 4), all(&t)),
        (None, "below□▷amuchlongertextend□".into())
    );
    second.set(false);
    t.window.wheel([0., -500.]);
    t.frame();
    t.compare_with_new("without the second one");
}
#[test]
fn a_moved_glyph_texture_writes_everything_again() {
    let mut t = Test::new(Counter::new());
    let all = t.screen.shown();
    t.engine.generation = 1;
    t.view.peek(|v| v.count.set(3));
    let frame = t.frame();
    assert!(frame.instances as usize >= all.len());
    assert_eq!(t.screen.text(), "fixed 3 false more plain 5");
}
#[test]
fn a_lost_frame_can_be_written_again() {
    let mut t = Test::new(Counter::new());
    let before = t.screen.shown();
    t.screen = Default::default();
    t.window.invalidate_scene();
    t.window.frame(&mut t.engine);
    let frame = t.window.scene();
    assert!(crate::valid::tables_are_complete(&frame));
    t.screen.draw(&frame);
    assert_eq!(t.screen.shown(), before);
}
#[test]
fn a_condition_can_be_computed_and_runs_only_if_it_differs() {
    struct Many(Value<u32>, Cell<u32>);
    impl View for Many {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let n = self.0.clone();
            ui.when(
                move |_| n.get() > 5,
                |_, ui| {
                    ui.label("derived");
                },
            );
            ui.when(
                |this| this.0.get() > 2,
                |this, ui| {
                    this.1.set(this.1.get() + 1);
                    ui.label("many");
                },
            );
        }
    }
    let mut t = Test::new(Many(Value::new(0), Cell::new(0)));
    t.window.set_checks(false);
    assert_eq!(t.text(), "");
    for n in 3..6 {
        t.view.peek(|v| v.0.set(n));
        assert_eq!(t.text(), "many");
    }
    assert_eq!(t.view.peek(|v| v.1.get()), 1);
    t.view.peek(|v| v.0.set(6));
    assert_eq!(t.text(), "derived many");
}
#[test]
fn conditional_content_follows_notify() {
    struct Plain(Value<Option<bool>>, u32, ListValue<u32>);
    impl View for Plain {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.when(
                |this| this.0.with(Option::is_some),
                |this, ui| {
                    ui.label(format!("when{}", this.1));
                },
            );
            ui.switch(&self.0, |this, _, ui| {
                ui.label(format!("switch{}", this.1));
            });
            ui.each(&self.2, |ui| {
                ui.when(
                    |this, row| this.1 >= **row,
                    |this, _, ui| {
                        ui.label(format!("row{}", this.1));
                    },
                );
            });
        }
    }
    logged();
    let list = ListValue::from([2]);
    let mut t = Test::new(Plain(Value::new(Some(true)), 1, list));
    assert_eq!(t.text(), "when1 switch1");
    t.view.update(|v, cx| {
        v.1 = 2;
        cx.notify();
    });
    assert_eq!(t.text(), "when2 switch2 row2");
    assert_eq!(logged(), Vec::<String>::new());
}

#[test]
fn a_borrowed_entity_tracks_updates_in_a_part() {
    struct Label(Entity<(String, usize)>);
    impl View for Label {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.part(|this, ui| {
                let state = this.0.borrow();
                ui.label(format!("{} {}", state.0, state.1));
            });
        }
    }
    let value = Entity::new(("Row".to_owned(), 1));
    let mut ui = TestUi::new(Label(value.clone()), [200., 100.]);
    assert!(ui.has("Row 1"));
    value.update(|row, cx| {
        row.1 = 2;
        cx.notify();
    });
    ui.settle();
    assert!(ui.has("Row 2"));
}
