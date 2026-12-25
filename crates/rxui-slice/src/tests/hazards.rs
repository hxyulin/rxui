//! Findings of two reviews, each with the program that showed it.
use super::{Test, docking::Desk, logged};
use crate::{
    Command, Cx, Entity, ListValue, Listener, Movable, SendError, TestUi, Ui, Value, View,
    follow::repeat_numbers, key::KeyId, refs::request_count, scene::Color, siblings::STEPS,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    fmt::Write,
    hash::{Hash, Hasher},
    rc::Rc,
    time::Duration,
};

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
    let rows = ListValue::from([10, 20]);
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
    let mut t = TestUi::new(Units("V", ListValue::from([1, 2])), [300., 200.]);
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

/// Whether a clone is held somewhere.
fn is_held(guard: &Rc<()>) -> bool {
    Rc::strong_count(guard) > 1
}
#[test]
fn a_reaction_ends_with_its_task_and_otherwise_with_its_entity() {
    let (source, guard) = (Value::new(0), Rc::new(()));
    let entity = Entity::new(0);
    let watch = || {
        let held = guard.clone();
        entity.update(|_, cx| {
            cx.on_change(&source, move |seen, _, _| {
                let _ = &held;
                *seen += 1;
            })
        })
    };
    let change = |n| {
        source.set(n);
        crate::value::settle_values();
        entity.read(|seen| *seen)
    };
    // Dropping the name changes nothing, and neither does a detached task.
    let _ = watch();
    assert_eq!(change(1), 1);
    let task = watch().into_task();
    assert_eq!(change(2), 3);
    drop(task);
    assert_eq!(change(3), 4);
    watch().into_task().detach();
    assert_eq!(change(4), 6);
    // What an ended one held goes at once.
    let before = Rc::strong_count(&guard);
    (0..1000).for_each(|_| drop(watch().into_task()));
    assert_eq!(Rc::strong_count(&guard), before);
    drop(entity);
    assert!(!is_held(&guard));
}
#[test]
fn the_function_of_a_sender_ends_with_its_last_clone_or_when_it_is_closed() {
    let entity = Entity::new(Vec::new());
    let make = |guard: &Rc<()>| {
        let held = guard.clone();
        entity.update(|_, cx| {
            cx.sender(move |all: &mut Vec<u32>, n, _| {
                let _ = &held;
                all.push(n);
            })
        })
    };
    let [dropped, closed, other] = [(); 3].map(|()| Rc::new(()));
    let (sender, clone) = (make(&dropped), make(&closed));
    let again = clone.clone();
    std::thread::spawn(move || sender.send(1).unwrap())
        .join()
        .unwrap();
    again.send(2).unwrap();
    clone.close();
    assert_eq!(again.send(3), Err(SendError::Closed(3)));
    crate::value::receive(Duration::from_millis(1));
    assert_eq!(entity.read(Clone::clone), [1]);
    // Nothing woke the thread for the end alone, so the next message removes both.
    let third = make(&other);
    third.send(4).unwrap();
    crate::value::receive(Duration::from_millis(1));
    assert!(!is_held(&dropped) && !is_held(&closed) && is_held(&other));
    assert_eq!(entity.read(Clone::clone), [1, 4]);
}
#[test]
fn a_handler_of_a_view_does_not_keep_it() {
    type Kept = Rc<RefCell<Option<Listener<u32>>>>;
    struct Keeps(Kept, #[expect(dead_code, reason = "counts handles")] Rc<()>);
    impl View for Keeps {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            *self.0.borrow_mut() = Some(ui.listener(|_, _, _| ()));
        }
    }
    let (kept, guard) = (Rc::default(), Rc::new(()));
    let t = TestUi::new(Keeps(Rc::clone(&kept), guard.clone()), [100., 100.]);
    assert!(kept.borrow().is_some() && is_held(&guard));
    drop(t);
    assert!(!is_held(&guard));
}
#[test]
fn blur_without_a_window_collects_nothing() {
    logged();
    let view = Entity::new(Holder);
    let before = request_count();
    (0..100).for_each(|_| view.update(|_, cx| cx.blur()));
    assert_eq!(request_count(), before);
    assert!(logged()[0].contains("cx.blur()"));
}

/// Each one has the same hash, which `Hash` permits.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Document(u32);
impl Hash for Document {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u8(0);
    }
}
#[test]
fn the_state_of_a_document_does_not_go_to_another_one_with_the_same_hash() {
    struct Pages(Value<Document>, Value<Option<Document>>);
    impl View for Pages {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            fn page(name: &'static str, document: Document, ui: &mut Ui<'_, Pages>) {
                let first = ui.keep("first", || document.0);
                ui.label(format!("{name}{} {first}", document.0));
            }
            ui.switch(&self.0, |_, document, ui| page("a", *document, ui));
            ui.switch_by(&self.0, |d| *d, |_, document, ui| page("b", *document, ui));
            ui.dialog(&self.1, |_, document, ui| page("c", *document, ui));
            ui.dialog_by(&self.1, |d| *d, |_, document, ui| page("d", *document, ui));
        }
    }
    let (open, asked) = (Value::new(Document(1)), Value::new(Some(Document(1))));
    let mut t = TestUi::new(Pages(open.clone(), asked.clone()), [400., 300.]);
    for n in [1, 2, 2, 3] {
        open.set(Document(n));
        asked.set(Some(Document(n)));
        t.settle();
        let expected = ["a", "b", "c", "d"].map(|name| format!("{name}{n} {n}"));
        assert_eq!(t.texts(), expected);
    }
}
#[test]
fn a_key_has_128_bits_and_no_fixed_start() {
    let here = KeyId::of("key");
    assert_eq!(here, KeyId::of("key"));
    assert_eq!(here, KeyId::of(String::from("key")));
    assert_ne!(here, KeyId::of("other"));
    assert_eq!(size_of::<Option<KeyId>>(), 16);
    let there = std::thread::spawn(|| KeyId::of("key")).join().unwrap();
    assert_ne!(here, there);
}
#[test]
fn joined_places_differ() {
    let near = |n: u32| {
        [
            KeyId::join(n),
            KeyId::join((n, 0u8)),
            KeyId::join((0u8, n)),
            KeyId::join(&[0u8, 0][..(n % 3) as usize]),
            KeyId::join((KeyId::of_id(n), n)),
        ]
    };
    let mut seen: Vec<KeyId> = (1..=2_000).flat_map(near).collect();
    seen.sort_by_key(|key| format!("{key:?}"));
    seen.dedup();
    // The slices have three values.
    assert_eq!(seen.len(), 4 * 2_000 + 3);
}

#[test]
fn rows_get_new_fixed_text_next_to_a_binding() {
    struct Table(ListValue<u32>, Value<u32>);
    impl View for Table {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.part(|this, ui| {
                let n = this.1.get();
                ui.each(&this.0, move |ui| {
                    ui.label(format!("width {n}")).bind_width(|_, _| 50.);
                    ui.label(format!("color {n}"))
                        .bind_color(|_, _| Color::theme(1))
                        .bind_opacity(|_, _| 0.5);
                    // The number of bindings stays the same, but not what they set.
                    match n % 2 {
                        0 => ui.label(format!("fixed {n}")).bind_width(|_, _| 50.),
                        _ => ui.text(|_, row, out| write!(out, "bound {}", **row)),
                    };
                });
            });
        }
    }
    let shown = Value::new(0);
    let table = Table(ListValue::from([7]), shown.clone());
    let mut t = TestUi::new(table, [400., 300.]);
    for n in [0, 1, 2, 4, 5] {
        shown.set(n);
        t.settle();
        let last = match n % 2 {
            0 => format!("fixed {n}"),
            _ => "bound 7".into(),
        };
        assert_eq!(
            t.texts(),
            [format!("width {n}"), format!("color {n}"), last]
        );
    }
}

/// Areas inside of each other, whose content waits for the size of the area.
#[test]
fn many_nested_areas_all_get_their_content() {
    struct Nested;
    fn level(n: u32, ui: &mut Ui<'_, Nested>) {
        match n {
            0 => _ = ui.label("inside"),
            _ => _ = ui.sized(move |_, _, ui| level(n - 1, ui)),
        }
    }
    impl View for Nested {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            level(23, ui);
        }
    }
    logged();
    let mut t = TestUi::new(Nested, [100., 100.]);
    assert_eq!(t.texts(), ["inside"]);
    t.resize([200., 80.]);
    t.settle();
    assert_eq!(t.texts(), ["inside"]);
    assert_eq!(logged(), [""; 0]);
}

/// Children with keys, some of them with a state, in an order from outside.
struct Sorted(Value<Vec<u32>>);
impl View for Sorted {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.part(|this, ui| {
            for n in this.0.get() {
                let first = ui.keep(n, || Rc::new(n));
                assert_eq!(*first, n);
                match n % 3 {
                    0 => _ = ui.label(format!("{n}")).key(n),
                    1 => ui.column().key(n).show(|ui| _ = ui.label(format!("{n}"))),
                    _ => _ = ui.part(move |_, ui| _ = ui.label(format!("{n}"))).key(n),
                }
            }
        });
    }
}
#[test]
fn many_children_in_another_order_are_found_fast() {
    const N: u32 = 3_000;
    let all = || (0..N).collect::<Vec<_>>();
    let order = Value::new(all());
    let mut t = TestUi::new(Sorted(order.clone()), [300., 100_000.]);
    t.window().set_checks(false);
    let mut seed = 1u32;
    let mut random = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed >> 8
    };
    let births = |t: &mut TestUi<Sorted>| -> HashMap<String, u32> {
        let tree = &t.window().tree;
        let texts = tree.texts.iter().map(|text| text.as_str().to_owned());
        let births = tree.heads.iter().map(|head| head.birth);
        texts
            .zip(births)
            .filter(|(text, _)| !text.is_empty())
            .collect()
    };
    let mut mixed = all();
    for _ in 0..N {
        mixed.swap((random() % N) as usize, (random() % N) as usize);
    }
    let shorter = mixed.iter().copied().filter(|n| n % 5 != 0).collect();
    let mut moved = all();
    moved.rotate_left(1);
    for next in [
        all().into_iter().rev().collect(),
        mixed,
        shorter,
        all(),
        moved,
    ] {
        let before = births(&mut t);
        STEPS.set(0);
        order.set(next.clone());
        t.settle();
        assert!(STEPS.get() < 20 * N as usize, "{} steps", STEPS.get());
        assert!(t.texts() == next.iter().map(u32::to_string).collect::<Vec<_>>());
        // Each one keeps its element.
        let after = births(&mut t);
        assert!(
            after
                .iter()
                .all(|(n, e)| before.get(n).is_none_or(|old| old == e))
        );
    }
}

#[test]
fn numbers_that_repeat_replace_nothing_that_lives() {
    struct Page(Log);
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.label("");
        }
    }
    type Log = Rc<RefCell<Vec<String>>>;
    let log = Log::default();
    let values = [(); 2].map(|()| Value::new(0));
    let sent = [(); 2].map(|()| Value::new(0));
    let mut writers = Vec::new();
    let mut senders = Vec::new();
    let mut tasks = Vec::new();
    let page = Entity::new(Page(log.clone()));
    let mut t = TestUi::of(&page, [100., 100.]);
    for i in [0, 1] {
        repeat_numbers();
        writers.push(sent[i].writer());
        page.update(|_, cx| {
            let note = move |kind: &'static str| {
                move |this: &mut Page, n: u32, _: &mut Cx<'_, Page>| {
                    this.0.borrow_mut().push(format!("{kind}{i}:{n}"));
                }
            };
            cx.on_change(&values[i], note("value"));
            senders.push(cx.sender(note("sender")));
            tasks.push(cx.after(Duration::from_secs(1), move |this, _| {
                this.0.borrow_mut().push(format!("timer{i}"));
            }));
        });
    }
    let heard = |t: &mut TestUi<Page>, n: u32| {
        values.iter().for_each(|v| v.set(n));
        writers.iter().for_each(|w| w.set(n));
        senders.iter().for_each(|s| s.send(n).unwrap());
        t.advance(Duration::from_secs(1));
        t.settle();
        assert_eq!(sent.each_ref().map(Value::get), [n; 2]);
        let mut all = log.take();
        all.sort();
        all.join(" ")
    };
    let expected = "sender0:1 sender1:1 timer0 timer1 value0:1 value1:1";
    assert_eq!(heard(&mut t, 1), expected);
    // The sweep of the followers finds both halves of the number.
    values.iter().for_each(|v| {
        for _ in 0..100 {
            v.derive(|n| *n).get();
        }
    });
    assert_eq!(heard(&mut t, 2), "sender0:2 sender1:2 value0:2 value1:2");
}

#[test]
fn notify_reaches_the_condition_of_a_command() {
    struct Page(bool, Command);
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column()
                .on_command_when(&self.1, |this| this.0, |_, _| {})
                .show(|ui| _ = ui.button("Save").key("save").command(&self.1));
        }
    }
    let mut t = TestUi::new(Page(false, Command::new("Save")), [100., 100.]);
    for is_enabled in [true, false, true] {
        t.update(|this, cx| {
            this.0 = is_enabled;
            cx.notify();
        });
        t.settle();
        assert_eq!(!t.find("Save").is_disabled, is_enabled);
    }
}
