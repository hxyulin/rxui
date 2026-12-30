//! Controls that use only the public interface, as an application uses them.
use super::{keys::shift, logged};
use crate::{
    Binding, Checked, Content, Control, Cursor, ElementRef, Entity, Find, Key, KeyEvent, ListValue,
    Movable, PointerButton, Role, Task, TestUi, Ui, Value, View, Windows,
    controls::{SplitPosition, checkbox, select, split_row},
    scene::Color,
};
use std::{cell::RefCell, rc::Rc, time::Duration};

type Fill = Box<dyn Fn(&mut Ui<'_, Page>)>;
/// A view with a function in place of a type.
struct Page(Fill);
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        (self.0)(ui);
    }
}
fn page(f: impl Fn(&mut Ui<'_, Page>) + 'static) -> TestUi<Page> {
    // Alone, a control would fill the window, and a popup has no room.
    sized([400., 300.], move |ui| ui.column().show(|ui| f(ui)))
}
fn sized(size: [f32; 2], f: impl Fn(&mut Ui<'_, Page>) + 'static) -> TestUi<Page> {
    logged();
    TestUi::new(Page(Box::new(f)), size)
}
/// Without the second run of debug builds, for tests that count.
fn once<V: View>(mut t: TestUi<V>) -> TestUi<V> {
    #[cfg(debug_assertions)]
    t.window().set_checks(false);
    t.frame();
    t
}
#[derive(Clone, Default)]
struct Log(Rc<RefCell<Vec<String>>>);
impl Log {
    fn add(&self, what: impl Into<String>) {
        self.0.borrow_mut().push(what.into());
    }
    fn take(&self) -> String {
        self.0.take().join(" ")
    }
}
fn log() -> Log {
    Log::default()
}
/// The options that the tests choose from.
fn sizes(ui: &mut Ui<'_, Page>, chosen: &Value<u32>) {
    let select = select(chosen).placeholder("Size");
    let select = select.option(1, "Small").option(2, "Medium");
    ui.add(select.option(3, "Mega").option(4, "Large"));
}

#[test]
fn a_checkbox_follows_the_pointer_and_the_keys() {
    let (on, around) = (Value::new(false), Value::new(0));
    let mut t = page({
        let (on, around) = (on.clone(), around.clone());
        move |ui| {
            let around = around.clone();
            ui.column()
                .on_click(move |_, _| around.update(|n| *n += 1))
                .show(|ui| {
                    ui.add(checkbox(&on, "Wrap"));
                });
        }
    });
    assert_eq!(t.find(Role::CheckBox).checked, Some(Checked::No));
    t.click("Wrap");
    assert_eq!(
        (on.get(), t.find(Role::CheckBox).checked),
        (true, Some(Checked::Yes))
    );
    assert!(t.key(Key::Char(' ')));
    assert!(!on.get());
    // Enter is for the default button of a dialog.
    assert!(!t.key(Key::Enter));
    assert!(!on.get());
    assert!(t.key(Key::Char(' ')));
    assert!(on.get());
    // A held key does not press again.
    t.key(KeyEvent {
        is_repeat: true,
        ..Key::Char(' ').into()
    });
    assert!(on.get());
    // The click ended at the checkbox.
    assert_eq!(around.get(), 0);
}

#[test]
fn controls_say_what_they_are() {
    let (on, size) = (Value::new(false), Value::new(0));
    let at = Value::new(SplitPosition::Pixels(100.));
    let mut t = sized([408., 300.], {
        let (on, size, at) = (on.clone(), size.clone(), at.clone());
        move |ui| {
            ui.column().show(|ui| {
                ui.add(checkbox(&on, "Wrap"));
                sizes(ui, &size);
                let select = select(&size).option(1, "Small");
                ui.add(select).accessibility_label("Other size");
                let empty = ui.content(|_, _| ());
                let split = split_row(&at, empty.clone(), empty);
                ui.add(split.min(50., 100.).label("Sidebar"));
            });
        }
    });
    t.click((Role::CheckBox, "Wrap"));
    assert_eq!(t.find(Role::CheckBox).checked, Some(Checked::Yes));
    let trigger = t.find((Role::ComboBox, "Size"));
    assert_eq!((&*trigger.value, trigger.expanded), ("", Some(false)));
    assert!(t.has((Role::ComboBox, "Other size")));
    t.click((Role::ComboBox, "Size"));
    t.key(Key::Down);
    t.key(Key::Enter);
    t.key(Key::Enter);
    t.key(Key::Down);
    let state = |t: &TestUi<Page>, name| {
        let option = t.find((Role::Option, name));
        (option.selected, option.is_active)
    };
    // The keyboard is at another option than the chosen one.
    assert_eq!(state(&t, "Medium"), (Some(true), false));
    assert_eq!(state(&t, "Mega"), (Some(false), true));
    let trigger = t.find((Role::ComboBox, "Size"));
    assert_eq!((&*trigger.value, trigger.expanded), ("Medium", Some(true)));
    assert_eq!(t.find((Role::Splitter, "Sidebar")).number, Some(100.));
}

#[test]
fn an_application_can_refuse() {
    let (on, may) = (Value::new(false), Value::new(false));
    let mut t = page({
        let (on, may) = (on.clone(), may.clone());
        move |ui| {
            let (set, may) = (on.clone(), may.clone());
            ui.add(checkbox(&on, "Share").on_propose(ui, move |_, new, _| {
                if may.get() {
                    set.set(new);
                }
            }));
        }
    });
    t.click("Share");
    assert_eq!(
        (on.get(), t.find(Role::CheckBox).checked),
        (false, Some(Checked::No))
    );
    may.set(true);
    t.click("Share");
    assert_eq!(
        (on.get(), t.find(Role::CheckBox).checked),
        (true, Some(Checked::Yes))
    );
}

#[test]
fn a_derived_value_needs_a_listener() {
    let number = Value::new(1);
    let mut t = page({
        let number = number.clone();
        move |ui| {
            ui.add(checkbox(number.derive(|n| *n > 1), "fixed"));
            let set = number.clone();
            let large = checkbox(number.derive(|n| *n > 1), "large");
            ui.add(large.on_propose(ui, move |_, on, _| set.set(if on { 5 } else { 0 })));
        }
    });
    t.click("fixed");
    assert_eq!(number.get(), 1);
    let errors = logged();
    assert!(
        errors.len() == 1 && errors[0].contains("on_propose"),
        "{errors:?}"
    );
    t.click("large");
    assert_eq!(number.get(), 5);
    assert!(logged().is_empty());
}

#[test]
fn a_disabled_control_gets_no_input() {
    let (on, busy) = (Value::new(false), Value::new(true));
    let mut t = page({
        let (on, busy) = (on.clone(), busy.clone());
        move |ui| {
            ui.add(checkbox(&on, "Wrap")).disabled(&busy);
            ui.button("next");
        }
    });
    t.click("Wrap");
    t.key(Key::Tab);
    assert_eq!(t.focused().unwrap().text, "next");
    assert!(!on.get() && t.find("Wrap").is_disabled);
    busy.set(false);
    t.click("Wrap");
    assert!(on.get());
}

#[test]
fn the_pointer_chooses_in_a_select() {
    let size = Value::new(0);
    let mut t = page({
        let size = size.clone();
        move |ui| sizes(ui, &size)
    });
    t.click("Size");
    assert!(t.has(Role::ListBox));
    t.click("Medium");
    assert_eq!((size.get(), t.has(Role::ListBox)), (2, false));
    t.click("Medium");
    // The row and the trigger.
    assert_eq!(t.find_all("Medium").len(), 2);
    // A press at the trigger closes it, and does not open it again.
    t.click(Find::text("Medium").nth(0));
    assert!(!t.has(Role::ListBox));
}

#[test]
fn the_keys_choose_in_a_select() {
    let size = Value::new(2);
    let mut t = page({
        let size = size.clone();
        move |ui| sizes(ui, &size)
    });
    t.key(Key::Tab);
    t.key(Key::Down);
    assert!(t.has(Role::ListBox));
    t.key(Key::Down);
    t.key(Key::Enter);
    assert_eq!((size.get(), t.has(Role::ListBox)), (3, false));
    // Escape keeps the value.
    t.key(Key::Enter);
    t.key(Key::Home);
    t.key(Key::Escape);
    assert_eq!((size.get(), t.has(Role::ListBox)), (3, false));
    t.key(Key::Char(' '));
    t.key(Key::End);
    t.key(Key::Char(' '));
    assert_eq!(size.get(), 4);
}

#[test]
fn typing_searches_for_all_letters_of_a_short_time() {
    let size = Value::new(1);
    let mut t = page({
        let size = size.clone();
        move |ui| sizes(ui, &size)
    });
    t.key(Key::Tab);
    t.key(Key::Char('m'));
    assert_eq!(size.get(), 2);
    t.advance(Duration::from_millis(500));
    t.key(Key::Char('e'));
    t.advance(Duration::from_millis(500));
    // Each letter starts the time again.
    t.key(Key::Char('g'));
    assert_eq!(size.get(), 3);
    t.advance(Duration::from_secs(1));
    t.key(Key::Char('m'));
    assert_eq!(size.get(), 2);
}

#[test]
fn a_select_closes_when_the_focus_leaves() {
    let size = Value::new(1);
    let mut t = page(move |ui| {
        sizes(ui, &size);
        ui.button("next");
    });
    t.key(Key::Tab);
    t.key(Key::Enter);
    assert!(t.has(Role::ListBox));
    t.key(Key::Tab);
    assert_eq!(t.focused().unwrap().text, "next");
    assert!(!t.has(Role::ListBox));
}

#[test]
fn a_popup_closes_when_its_control_becomes_disabled() {
    for around in [false, true] {
        let (size, busy) = (Value::new(1), Value::new(false));
        let mut t = page({
            let (size, busy) = (size.clone(), busy.clone());
            move |ui| {
                if around {
                    ui.column().disabled(&busy).show(|ui| sizes(ui, &size));
                } else {
                    let select = select(&size).option(1, "Small").option(2, "Medium");
                    ui.add(select).disabled(&busy);
                }
            }
        });
        t.click("Small");
        assert!(t.has(Role::ListBox));
        busy.set(true);
        t.settle();
        assert!(!t.has(Role::ListBox));
        // It does not come back by itself.
        busy.set(false);
        t.settle();
        assert!(!t.has(Role::ListBox));
        t.click("Small");
        assert!(t.has(Role::ListBox));
    }
}

#[test]
fn two_selects_beside_each_other_need_no_key() {
    let (a, b) = (Value::new(1), Value::new(2));
    let mut t = page({
        let (a, b) = (a.clone(), b.clone());
        move |ui| {
            ui.row().show(|ui| {
                sizes(ui, &a);
                sizes(ui, &b);
            });
        }
    });
    t.click("Small");
    t.click("Large");
    assert_eq!((a.get(), b.get()), (4, 2));
    t.click("Medium");
    t.click("Mega");
    assert_eq!((a.get(), b.get()), (4, 3));
    assert!(logged().is_empty());
}

/// Counts its clicks by itself.
struct Counter(String);
impl<V: 'static> Control<V> for Counter {
    fn show(self, ui: &mut Ui<'_, V>) {
        let count = ui.keep("count", || Value::new(0));
        let shown = count.derive(move |n| format!("{}{n}", self.0));
        ui.control(count, |_, ui| {
            ui.button(&shown)
                .on_click(|count, _| count.update(|n| *n += 1));
        });
    }
}

#[test]
fn a_key_moves_the_state_of_a_control_in_a_loop() {
    let names = Value::new(vec!["a", "b", "c"]);
    let mut t = page({
        let names = names.clone();
        move |ui| {
            let names = names.clone();
            ui.part(move |_, ui| {
                for name in names.get() {
                    ui.add_keyed(name, Counter(name.into()));
                }
            });
        }
    });
    t.click("a0");
    t.click("b0");
    t.click("b1");
    names.set(vec!["c", "b", "d", "a"]);
    t.settle();
    assert_eq!(t.texts(), ["c0", "b2", "d0", "a1"]);
    // What left starts again.
    names.set(vec!["b"]);
    t.settle();
    names.set(vec!["a", "b"]);
    t.settle();
    assert_eq!(t.texts(), ["a0", "b2"]);
    assert!(logged().is_empty());
}

#[test]
fn a_repeated_key_is_reported_and_all_is_shown() {
    let mut t = page(|ui| {
        for _ in 0..2 {
            ui.add_keyed("same", Counter("x".into()));
        }
    });
    assert_eq!(t.texts(), ["x0", "x0"]);
    let errors = logged();
    assert!(
        !errors.is_empty() && errors[0].contains("key"),
        "{errors:?}"
    );
    t.click(Find::text("x0").nth(1));
    assert_eq!(t.texts(), ["x0", "x1"]);

    struct Twice;
    impl<V: 'static> Control<V> for Twice {
        fn show(self, ui: &mut Ui<'_, V>) {
            let [a, b] = [1, 2].map(|n| ui.keep("same", || Value::new(n)));
            ui.label(format!("{} {}", a.get(), b.get()));
        }
    }
    let t = page(|ui| {
        ui.add(Twice);
    });
    assert_eq!(t.texts(), ["1 2"]);
    assert_eq!(logged().len(), 1);
}

#[test]
fn a_control_without_an_element_is_reported() {
    struct Nothing;
    impl<V: 'static> Control<V> for Nothing {
        fn show(self, _: &mut Ui<'_, V>) {}
    }
    let t = page(|ui| {
        ui.label("before");
        ui.add(Nothing).width(20.);
        ui.label("after");
    });
    assert_eq!(t.texts(), ["before", "after"]);
    assert_eq!(logged().len(), 1);
}

#[test]
fn the_builder_means_the_outermost_element() {
    let (size, outside, clicks) = (Value::new(1), ElementRef::new(), Value::new(0));
    let mut t = page({
        let (outside, clicks) = (outside.clone(), clicks.clone());
        move |ui| {
            let clicks = clicks.clone();
            ui.add(select(&size).option(1, "Small"))
                .width(222.)
                .key("size")
                .reference(&outside)
                .on_click(move |_, _| clicks.update(|n| *n += 1));
        }
    });
    let found = t.find(Find::key("size"));
    assert_eq!((found.rect[2], found.role), (222., Role::ComboBox));
    assert_eq!(t.find(&outside).rect, found.rect);
    // Both listeners are on the same element, so both run.
    t.click("Small");
    assert!(t.has(Role::ListBox));
    assert_eq!(clicks.get(), 1);
}

#[test]
fn a_property_of_the_application_replaces_that_of_the_control() {
    struct Bound(Value<f32>, ElementRef);
    impl<V: 'static> Control<V> for Bound {
        fn show(self, ui: &mut Ui<'_, V>) {
            ui.control(self, |this, ui| {
                ui.block()
                    .bind_width(|this| this.0.get())
                    .height(10.)
                    .reference(&this.1);
            });
        }
    }
    let (width, inside, outside) = (Value::new(50.), ElementRef::new(), ElementRef::new());
    let mut t = page({
        let (width, inside, outside) = (width.clone(), inside.clone(), outside.clone());
        move |ui| {
            ui.add(Bound(width.clone(), inside.clone()))
                .width(80.)
                .reference(&outside);
        }
    });
    assert_eq!(t.find(&outside).rect[2], 80.);
    width.set(60.);
    t.settle();
    // Both references work.
    assert_eq!(t.find(&inside).rect, t.find(&outside).rect);
    assert_eq!(t.find(&inside).rect[2], 80.);
}

/// Hears from outside, long after it was made.
struct Listening {
    name: String,
    source: Value<u32>,
    log: Log,
    out: Rc<RefCell<Option<crate::Sender<&'static str>>>>,
}
impl<V: 'static> Control<V> for Listening {
    fn show(self, ui: &mut Ui<'_, V>) {
        ui.control(self, |this, ui| {
            ui.on_mount(|this, cx| {
                this.log.add("mount");
                let sender = cx.sender(|this, text, _| {
                    this.log.add(format!("{} got {text}", this.name));
                });
                *this.out.borrow_mut() = Some(sender);
                cx.on_change(&this.source, |this, n, _| {
                    this.log.add(format!("{} saw {n}", this.name));
                });
                cx.after(Duration::from_secs(1), |this, _| {
                    this.log.add(format!("{} waited", this.name));
                })
                .detach();
            });
            ui.on_unmount(|this, _| this.log.add(format!("{} ends", this.name)));
            ui.label(&this.name);
        });
    }
}

#[test]
fn what_a_control_started_lives_as_long_and_calls_the_newest_struct() {
    let (name, source, shown) = (Value::new("old"), Value::new(0), Value::new(true));
    let (log, out) = (log(), Rc::default());
    let mut t = page({
        let (name, source, shown) = (name.clone(), source.clone(), shown.clone());
        let (log, out) = (log.clone(), Rc::clone(&out));
        move |ui| {
            let (name, source, shown) = (name.clone(), source.clone(), shown.clone());
            let (log, out) = (log.clone(), Rc::clone(&out));
            ui.part(move |_, ui| {
                if shown.get() {
                    ui.add(Listening {
                        name: name.get().into(),
                        source: source.clone(),
                        log: log.clone(),
                        out: Rc::clone(&out),
                    });
                }
            });
        }
    });
    let sender = out.borrow().clone().unwrap();
    name.set("new");
    t.settle();
    assert_eq!(t.texts(), ["new"]);
    sender.send("a").unwrap();
    source.set(1);
    t.settle();
    assert_eq!(log.take(), "mount new got a new saw 1");
    t.advance(Duration::from_secs(1));
    assert_eq!(log.take(), "new waited");
    shown.set(false);
    t.settle();
    assert_eq!(log.take(), "new ends");
    assert!(sender.send("b").is_err());
    source.set(2);
    t.settle();
    assert_eq!(log.take(), "");
}

/// A split whose panes and position write a log.
fn panes(size: [f32; 2], at: &Value<SplitPosition>, log: &Log) -> TestUi<Page> {
    let (at, log) = (at.clone(), log.clone());
    sized(size, move |ui| {
        let ran = |name: &'static str| {
            let log = log.clone();
            move |_: &Page, ui: &mut Ui<'_, Page>| {
                log.add(name);
                ui.label(name);
            }
        };
        let done = log.clone();
        ui.add(
            split_row(&at, ui.content(ran("left")), ui.content(ran("right")))
                .min(50., 100.)
                .on_commit(ui, move |_, at, _| done.add(format!("{at:?}"))),
        );
    })
}

#[test]
fn a_drag_of_a_split_runs_one_binding() {
    let (at, log) = (Value::new(SplitPosition::Pixels(100.)), log());
    let mut t = once(panes([408., 300.], &at, &log));
    log.take();
    t.hover(Find::key("bar"));
    t.window().pointer_pressed(PointerButton::Primary);
    t.settle();
    for step in 1..=10 {
        t.window().pointer_moved([104. + step as f32 * 10., 150.]);
        let frame = t.frame();
        assert_eq!((frame.bindings, frame.parts), (1, 0));
        assert_eq!(at.get(), SplitPosition::Pixels(100. + step as f32 * 10.));
    }
    assert_eq!(log.take(), "");
    t.window().pointer_released(PointerButton::Primary);
    t.settle();
    assert_eq!(log.take(), "Pixels(200.0)");
    assert_eq!(t.find("right").rect[0], 208.);
}

#[test]
fn a_new_size_of_a_split_runs_no_pane() {
    let (at, log) = (Value::new(SplitPosition::Fraction(0.5)), log());
    let mut t = once(panes([408., 300.], &at, &log));
    log.take();
    for width in [308., 508., 258., 608.] {
        t.resize([width, 300.]);
        assert_eq!(t.find("right").rect[0], (width + 8.) / 2.);
    }
    assert_eq!(log.take(), "");
    // A small window keeps the least widths.
    t.resize([158., 300.]);
    assert_eq!(t.find("right").rect[0], 58.);
    t.resize([100., 300.]);
    assert_eq!(t.find(Find::key("bar")).rect[0], 50.);
    assert_eq!(at.get(), SplitPosition::Fraction(0.5));
}

#[test]
fn a_pane_runs_for_what_it_reads_itself() {
    let (word, log) = (Value::new("one"), log());
    let mut t = once(page({
        let (word, log) = (word.clone(), log.clone());
        move |ui| {
            let (word, seen) = (word.clone(), log.clone());
            let first = ui.content(move |_, ui| {
                seen.add("first");
                ui.label(word.get());
            });
            let seen = log.clone();
            let second = ui.content(move |_, _| seen.add("second"));
            ui.add(split_row(
                Value::new(SplitPosition::Pixels(100.)),
                first,
                second,
            ));
        }
    }));
    log.take();
    word.set("two");
    t.settle();
    assert_eq!((log.take().as_str(), t.has("two")), ("first", true));
}

#[test]
fn escape_ends_a_drag_without_a_commit() {
    let (at, log) = (Value::new(SplitPosition::Fraction(0.25)), log());
    let mut t = panes([408., 300.], &at, &log);
    t.hover(Find::key("bar"));
    log.take();
    t.window().pointer_pressed(PointerButton::Primary);
    t.window().pointer_moved([250., 150.]);
    t.settle();
    assert_ne!(at.get(), SplitPosition::Fraction(0.25));
    assert!(t.key(Key::Escape));
    assert_eq!(at.get(), SplitPosition::Fraction(0.25));
    t.window().pointer_moved([300., 150.]);
    t.window().pointer_released(PointerButton::Primary);
    t.settle();
    assert_eq!(at.get(), SplitPosition::Fraction(0.25));
    assert!(!log.take().contains("Fraction"));
}

#[test]
fn keys_move_a_split() {
    let (at, log) = (Value::new(SplitPosition::Pixels(100.)), log());
    let mut t = once(panes([408., 300.], &at, &log));
    t.key(Key::Tab);
    log.take();
    t.key(Key::Right);
    assert_eq!(log.take(), "Pixels(116.0)");
    for _ in 0..9 {
        t.key(Key::Left);
    }
    assert_eq!(at.get(), SplitPosition::Pixels(50.));
}

#[test]
fn a_split_commits_what_the_application_made_of_it() {
    let (at, log) = (Value::new(SplitPosition::Pixels(100.)), log());
    let mut t = page({
        let (at, log) = (at.clone(), log.clone());
        move |ui| {
            let (set, log) = (at.clone(), log.clone());
            let empty = ui.content(|_, _| ());
            ui.add(
                split_row(&at, empty.clone(), empty)
                    .on_propose(ui, move |_, new, _| {
                        let SplitPosition::Pixels(new) = new else {
                            return;
                        };
                        set.set(SplitPosition::Pixels((new / 50.).round() * 50.));
                    })
                    .on_commit(ui, move |_, at, _| log.add(format!("{at:?}"))),
            );
        }
    });
    t.drag(Find::key("bar"), [90., 0.]);
    assert_eq!(log.take(), "Pixels(200.0)");
    assert_eq!(t.find(Find::key("bar")).rect[0], 200.);
}

#[test]
fn a_control_works_in_a_row() {
    struct Rows(ListValue<Value<bool>>, Value<u32>);
    impl View for Rows {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.each(&self.0, |ui| {
                ui.row()
                    .on_click(|this, _, _| this.1.update(|n| *n += 1))
                    .show(|ui| {
                        ui.part(|_, on, ui| {
                            ui.add(checkbox(&**on, "done"));
                        });
                        ui.label("text");
                    });
            });
        }
    }
    let rows: Vec<_> = (0..3).map(|_| Value::new(false)).collect();
    let mut t = TestUi::new(
        Rows(ListValue::from_iter(rows.clone()), Value::new(0)),
        [400., 300.],
    );
    t.click(Find::text("done").nth(1));
    let on: Vec<_> = rows.iter().map(Value::get).collect();
    assert_eq!(on, [false, true, false]);
    // The row around it did not get the click.
    assert_eq!(t.read(|r| r.1.get()), 0);
    t.click(Find::text("text").nth(1));
    assert_eq!(t.read(|r| r.1.get()), 1);
}

#[test]
fn controls_work_in_a_dialog() {
    let (open, size, on) = (Value::new(None), Value::new(1), Value::new(false));
    let mut t = page({
        let (open, size, on) = (open.clone(), size.clone(), on.clone());
        move |ui| {
            let (size, on) = (size.clone(), on.clone());
            ui.dialog(&open, move |_, _: &u32, ui| {
                ui.column().width(200.).height(150.).show(|ui| {
                    ui.add(checkbox(&on, "Wrap"));
                    sizes(ui, &size);
                    let left = ui.content(|_, ui| {
                        ui.label("left");
                    });
                    let right = ui.content(|_, _| ());
                    ui.add(split_row(
                        Value::new(SplitPosition::Pixels(60.)),
                        left,
                        right,
                    ));
                });
            });
        }
    });
    open.set(Some(1));
    t.settle();
    t.key(Key::Tab);
    t.key(Key::Char(' '));
    assert!(on.get());
    t.click("Small");
    t.click("Large");
    assert_eq!(size.get(), 4);
    t.click("Large");
    // Escape closes the popup first.
    t.key(Key::Escape);
    assert!(!t.has(Role::ListBox) && t.has(Role::Dialog));
    t.drag(Find::key("bar"), [30., 0.]);
    assert_eq!(
        t.find(Find::key("bar")).rect[0] - t.find("left").rect[0],
        90.
    );
    t.key(Key::Escape);
    assert!(!t.has(Role::Dialog));
}

#[test]
fn a_dialog_closes_with_its_control_but_not_with_the_view_around_it() {
    struct Ask(Value<Option<()>>);
    impl<V: 'static> Control<V> for Ask {
        fn show(self, ui: &mut Ui<'_, V>) {
            ui.control(self, |this, ui| {
                ui.column().show(|ui| {
                    ui.button("ask").on_click(|this, _| this.0.set(Some(())));
                    ui.dialog(&this.0, |_, (), ui| {
                        ui.label("sure?");
                    });
                });
            });
        }
    }
    let (busy, own, other) = (Value::new(false), Value::new(Some(())), Value::new(None));
    let mut t = page({
        let (busy, own, other) = (busy.clone(), own.clone(), other.clone());
        move |ui| {
            ui.column().disabled(&busy).show(|ui| {
                ui.add(Ask(own.clone()));
                ui.dialog(&other, |_, (), ui| {
                    ui.label("working");
                });
            });
        }
    });
    assert!(t.has("sure?"));
    busy.set(true);
    other.set(Some(()));
    t.settle();
    assert_eq!((own.get(), t.has("sure?")), (None, false));
    assert!(t.has("working"));
}

/// Shows a movable while its value is true.
struct Room(Movable, Value<bool>);
impl View for Room {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.when(
            |this| this.1.get(),
            |this, ui| {
                ui.movable(&this.0);
            },
        );
    }
}

#[test]
fn controls_move_between_windows() {
    let mut engine = super::FakeText::default();
    let (at, log) = (Value::new(SplitPosition::Pixels(100.)), log());
    let (on, size, out) = (Value::new(false), Value::new(1), Rc::default());
    let inner = Entity::new(Page(Box::new({
        let (on, size, at, log) = (on.clone(), size.clone(), at.clone(), log.clone());
        let out = Rc::clone(&out);
        move |ui: &mut Ui<'_, Page>| {
            ui.column().width(300.).height(200.).show(|ui| {
                ui.add(checkbox(&on, "Wrap"));
                sizes(ui, &size);
                ui.add(Counter("n".into()));
                ui.add(Listening {
                    name: "it".into(),
                    source: size.clone(),
                    log: log.clone(),
                    out: Rc::clone(&out),
                });
                let ran = log.clone();
                let left = ui.content(move |_, ui| {
                    ran.add("left");
                    ui.label("left");
                });
                ui.add(split_row(&at, left, ui.content(|_, _| ())));
            });
        }
    })));
    let movable = Movable::new(&inner);
    let shown = [true, false].map(Value::new);
    let mut windows = Windows::default();
    let ids = [0, 1].map(|i| {
        let room = Room(movable.clone(), shown[i].clone());
        let id = windows.open(&Entity::new(room), [400., 300.], 1.);
        #[cfg(debug_assertions)]
        windows.get(id).unwrap().set_checks(false);
        id
    });
    let mut frames = |windows: &mut Windows| {
        for _ in 0..4 {
            for id in ids {
                let window = windows.get(id).unwrap();
                window.frame(&mut engine);
                window.scene();
            }
        }
    };
    let click = |windows: &mut Windows, id, at: [f32; 2]| {
        let window = windows.get(id).unwrap();
        window.pointer_moved(at);
        window.pointer_pressed(PointerButton::Primary);
        window.pointer_released(PointerButton::Primary);
    };
    let place = |windows: &mut Windows, id, text: &str| {
        let window = windows.get(id).unwrap();
        let tree = &window.tree;
        let e = (0..tree.heads.len() as u32)
            .find(|e| {
                tree.heads[*e as usize].birth != 0 && tree.texts[*e as usize].as_str() == text
            })
            .unwrap_or_else(|| panic!("nothing shows {text:?}"));
        let [x, y, w, h] = tree.window_rect(e);
        [x + w / 2., y + h / 2.]
    };
    frames(&mut windows);
    let n = place(&mut windows, ids[0], "n0");
    click(&mut windows, ids[0], n);
    frames(&mut windows);
    assert_eq!(log.take(), "mount left");
    for (from, to) in [(0, 1), (1, 0)] {
        shown[from].set(false);
        shown[to].set(true);
        frames(&mut windows);
        // Nothing runs again and nothing starts again.
        assert_eq!(log.take(), "");
        let id = ids[to];
        let before = on.get();
        let wrap = place(&mut windows, id, "Wrap");
        click(&mut windows, id, wrap);
        assert_eq!(on.get(), !before);
        let [first, second] = [["Small", "Mega"], ["Mega", "Small"]][from];
        let trigger = place(&mut windows, id, first);
        click(&mut windows, id, trigger);
        frames(&mut windows);
        let row = place(&mut windows, id, second);
        click(&mut windows, id, row);
        frames(&mut windows);
        assert_eq!(size.get(), [3, 1][from]);
        assert_eq!(log.take(), format!("it saw {}", size.get()));
        place(&mut windows, id, "n1");
        out.borrow().as_ref().unwrap().send("hello").unwrap();
        frames(&mut windows);
        assert_eq!(log.take(), "it got hello");
        // The bar still moves, and no pane runs.
        let SplitPosition::Pixels(now) = at.get() else {
            unreachable!()
        };
        let window = windows.get(id).unwrap();
        window.pointer_moved([now + 4., 190.]);
        window.pointer_pressed(PointerButton::Primary);
        window.pointer_moved([now + 34., 190.]);
        window.pointer_released(PointerButton::Primary);
        frames(&mut windows);
        assert_eq!(at.get(), SplitPosition::Pixels(now + 30.));
        assert_eq!(log.take(), "");
    }
}

#[test]
fn pressable_content_acts_as_a_button() {
    let log = log();
    let mut t = page({
        let log = log.clone();
        move |ui| {
            let [a, b, c, d] = [0; 4].map(|_| log.clone());
            ui.column()
                .on_click(move |_, _| a.add("around"))
                .on_key(move |_, e, _| b.add(format!("{:?}", e.key)))
                .show(|ui| {
                    ui.row()
                        .pressable()
                        .on_click(move |_, _| c.add("pressed"))
                        .show(|ui| {
                            ui.label("★").pointer_events(false);
                            ui.label("Star");
                        });
                    ui.row().pressable().show(|ui| {
                        ui.label("nothing");
                    });
                    ui.label("plain").on_click(move |_, _| d.add("plain"));
                });
        }
    });
    t.click("Star");
    assert_eq!(log.take(), "pressed");
    // A click gave it the focus.
    t.key(Key::Enter);
    t.key(Key::Char(' '));
    assert_eq!(log.take(), "pressed pressed");
    t.key(Key::Left);
    assert_eq!(log.take(), "Left");
    // Without a listener, nothing used the click.
    t.click("nothing");
    assert_eq!(log.take(), "around");
    t.click("plain");
    assert_eq!(log.take(), "plain around");
    t.key(shift(Key::Tab));
    log.take();
}

#[test]
fn a_mark_on_a_button_lets_the_pointer_through() {
    for through in [true, false] {
        let clicks = Value::new(0);
        let mut t = page({
            let clicks = clicks.clone();
            move |ui| {
                let clicks = clicks.clone();
                ui.stack().width(80.).height(20.).show(|ui| {
                    ui.button("Save")
                        .fill_width()
                        .on_click(move |_, _| clicks.update(|n| *n += 1));
                    ui.row().pointer_events(!through).show(|ui| {
                        ui.label("new");
                    });
                });
            }
        });
        let [x, y] = t.find("new").center();
        t.click_at([x, y]);
        assert_eq!(clicks.get(), u32::from(through));
    }
}

#[test]
fn the_cursor_is_that_of_the_innermost_element_with_one() {
    let at = Value::new(SplitPosition::Pixels(100.));
    let mut t = panes([408., 300.], &at, &log());
    t.hover("left");
    assert_eq!(t.window().cursor(), Cursor::default());
    t.hover(Find::key("bar"));
    assert_eq!(t.window().cursor(), Cursor::ColumnResize);
    // It stays while the bar has the pointer.
    t.window().pointer_pressed(PointerButton::Primary);
    t.window().pointer_moved([20., 150.]);
    t.settle();
    assert_eq!(t.window().cursor(), Cursor::ColumnResize);
}

#[test]
fn a_task_ends_with_its_handle_or_its_entity() {
    struct Clock(Log, Option<Task>);
    impl View for Clock {
        fn build(&self, _: &mut Ui<'_, Self>) {}
    }
    let log = log();
    let second = Duration::from_secs(1);
    let mut t = TestUi::new(Clock(log.clone(), None), [100., 100.]);
    let start = |t: &mut TestUi<Clock>, what: &'static str| {
        t.update(|this, cx| this.1 = Some(cx.after(second, move |this, _| this.0.add(what))));
    };
    start(&mut t, "a");
    t.advance(second / 2);
    // This replaces the first one.
    start(&mut t, "b");
    t.advance(second / 2);
    assert_eq!(log.take(), "");
    t.advance(second / 2);
    assert_eq!(log.take(), "b");
    // One task can start the next, and each runs at its own time.
    fn tick(this: &mut Clock, cx: &mut crate::Cx<'_, Clock>) {
        this.0.add("tick");
        this.1 = Some(cx.after(Duration::from_millis(100), tick));
    }
    t.update(tick);
    t.advance(Duration::from_millis(350));
    assert_eq!(log.take(), "tick tick tick tick");
    t.update(|this, _| this.1 = None);
    t.advance(second);
    assert_eq!(log.take(), "");
    let other = Entity::new(Clock(log.clone(), None));
    other.update(|_, cx| cx.after(second, |this, _| this.0.add("late")).detach());
    drop(other);
    t.advance(second * 2);
    assert_eq!(log.take(), "");
}

#[test]
fn a_binding_reads_and_proposes() {
    let value = Value::new(1);
    let binding = Binding::from(&value);
    binding.propose(2);
    assert_eq!((value.get(), binding.get()), (2, 2));
    // A listener decides alone.
    let (log, handler) = (log(), Rc::new(RefCell::new(Some(Binding::from(&value)))));
    let mut t = page({
        let (log, handler) = (log.clone(), Rc::clone(&handler));
        move |ui| {
            let log = log.clone();
            let binding = handler.take().unwrap();
            let binding = binding.on_propose(ui, move |_, n, _| log.add(n.to_string()));
            *handler.borrow_mut() = Some(binding);
        }
    });
    let binding = handler.take().unwrap();
    t.update(|_, _| binding.propose(3));
    assert_eq!((binding.get(), log.take().as_str()), (2, "3"));
}

#[cfg(debug_assertions)]
#[test]
fn a_listener_that_forgets_to_notify_gets_a_warning() {
    struct Plain {
        count: u32,
        notifies: bool,
    }
    impl View for Plain {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.button("more").on_click(|this, cx| {
                this.count += 1;
                if this.notifies {
                    cx.notify();
                }
            });
            ui.part(|this, ui| {
                ui.label(this.count.to_string());
            });
            ui.button("nothing").on_click(|_, _| ());
        }
    }
    for notifies in [true, false] {
        let mut t = TestUi::new(Plain { count: 0, notifies }, [100., 100.]);
        logged();
        t.click("nothing");
        assert!(logged().is_empty());
        t.click("more");
        let warnings = logged();
        match notifies {
            true => assert!(warnings.is_empty() && t.has("1"), "{warnings:?}"),
            false => {
                assert_eq!(warnings.len(), 1, "{warnings:?}");
                assert!(warnings[0].contains("cx.notify()"), "{warnings:?}");
                assert!(warnings[0].contains("Only the listener at"), "{warnings:?}");
            }
        }
    }
}

#[test]
fn plain_settings_of_a_control_are_new_after_each_run() {
    struct Colored(Color, Content);
    impl<V: 'static> Control<V> for Colored {
        fn show(self, ui: &mut Ui<'_, V>) {
            ui.control(self, |this, ui| {
                ui.stack().background(this.0).show(|ui| ui.insert(&this.1));
            });
        }
    }
    let red = Value::new(false);
    let mut t = page({
        let red = red.clone();
        move |ui| {
            let red = red.clone();
            ui.part(move |_, ui| {
                let color = Color::rgba(if red.get() { 255 } else { 0 }, 0, 0, 255);
                let inside = ui.content(|_, ui| {
                    ui.add(Counter("n".into()));
                });
                ui.add(Colored(color, inside)).key("box");
            });
        }
    });
    t.click("n0");
    red.set(true);
    t.settle();
    // The content keeps its state although the control is made again.
    assert!(t.has("n1"));
    assert_eq!(
        t.find(Find::key("box")).background,
        Color::rgba(255, 0, 0, 255)
    );
}

/// Content that takes a plain field, and other state of the view.
struct Selecting {
    file: u32,
    other: u32,
    word: Value<&'static str>,
    log: Log,
}
impl View for Selecting {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let log = self.log.clone();
        let word = self.word.clone();
        // As a dock keeps its panels.
        let content = ui.keep("content", || {
            Entity::new(ui.content_from(
                |this| this.file,
                move |file, ui| {
                    log.add(format!("{file}"));
                    ui.label(format!("file {file} {}", word.get()));
                    ui.text(|this, out| write!(out, "other {}", this.other));
                    ui.button("next").on_click(|this, cx| {
                        this.file += 1;
                        cx.notify();
                    });
                    let entity = ui.entity().clone();
                    ui.part(move |_, ui| {
                        ui.label(format!("read {}", entity.read(|this| this.other)));
                    });
                },
            ))
        });
        ui.column().show(|ui| {
            ui.view(&content);
        });
    }
}
fn selecting() -> (TestUi<Selecting>, Log) {
    logged();
    let log = log();
    let view = Selecting {
        file: 1,
        other: 0,
        word: Value::new("a"),
        log: log.clone(),
    };
    (once(TestUi::new(view, [300., 200.])), log)
}
#[test]
fn selected_content_runs_only_for_what_it_needs() {
    let (mut t, log) = selecting();
    log.take();
    for other in 1..5 {
        t.update(|this, cx| {
            this.other = other;
            cx.notify();
        });
        // What is inside follows the view as always.
        assert!(t.has(format!("other {other}").as_str()));
        assert!(t.has(format!("read {other}").as_str()));
    }
    assert_eq!(log.take(), "");
    // The selected field, from outside and from a listener inside.
    t.update(|this, cx| {
        this.file = 2;
        cx.notify();
    });
    assert!(t.has("file 2 a"));
    t.click("next");
    assert!(t.has("file 3 a"));
    // A value that the content reads itself.
    t.read(|this| this.word.set("b"));
    t.settle();
    assert!(t.has("file 3 b"));
    assert_eq!(log.take(), "2 3 3");
}
#[test]
fn selected_content_misses_no_change_while_it_is_hidden() {
    struct Hiding(Value<bool>, u32);
    impl View for Hiding {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let content = ui.content_from(
                |this| this.1,
                |n, ui| {
                    ui.label(format!("n {n}"));
                },
            );
            ui.when(|this| this.0.get(), move |_, ui| ui.insert(&content));
        }
    }
    logged();
    let mut t = TestUi::new(Hiding(Value::new(true), 1), [300., 200.]);
    assert!(t.has("n 1"));
    t.read(|this| this.0.set(false));
    t.settle();
    t.update(|this, cx| {
        this.1 = 2;
        cx.notify();
    });
    t.read(|this| this.0.set(true));
    t.settle();
    assert!(t.has("n 2") && !t.has("n 1"));
    assert_eq!(t.warnings(), []);
}
