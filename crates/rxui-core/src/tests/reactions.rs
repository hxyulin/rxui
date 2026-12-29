//! Messages from threads, handlers of changes, computed properties, and their warnings.
use super::{Test, logged};
use crate::{
    Align, DerivedList, Entity, ListValue, Selection, SendError, Sources as _, Ui, Value, View,
    derive, scene::Color, value::settle_values,
};
use std::{cell::Cell, rc::Rc, sync::Arc, thread, time::Duration};

/// Shows whether a machine runs, and stops it if its link is lost.
#[derive(Default)]
struct Machine {
    connected: Value<bool>,
    speed: Value<u32>,
    details: Value<bool>,
    resets: u32,
}
enum Link {
    Connected,
    Lost,
}
impl View for Machine {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.text(|this, out| write!(out, "speed{}", this.speed.get()));
        ui.when(
            |this| this.details.get(),
            |this, ui| {
                ui.label(&this.connected);
            },
        );
    }
}
fn machine() -> (Test<Machine>, crate::Sender<Link>) {
    let mut t = Test::new(Machine::default());
    let link = t.view.update(|this, cx| {
        cx.on_change(&this.connected, |this, connected, _| {
            if !connected {
                this.speed.set(0);
                this.resets += 1;
            }
        });
        cx.sender(|this, message, _| this.connected.set(matches!(message, Link::Connected)))
    });
    link.send(Link::Connected).unwrap();
    t.view.peek(|v| v.speed.set(7));
    assert_eq!(t.text(), "speed7");
    (t, link)
}
#[test]
fn a_lost_link_resets_the_state_in_the_next_frame() {
    let (mut t, link) = machine();
    let wakes = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let count = wakes.clone();
    crate::embed::set_waker(move || {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    });
    assert!(!t.window.needs_frame());
    thread::spawn(move || link.send(Link::Lost).unwrap())
        .join()
        .unwrap();
    assert_eq!(wakes.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(t.window.needs_frame());
    // The part that shows the link is closed. One frame is enough.
    assert_eq!(t.text(), "speed0");
    assert_eq!(t.view.peek(|v| v.resets), 1);
}
#[test]
fn a_lost_link_resets_the_state_without_a_window() {
    let (t, link) = machine();
    let view = t.view.clone();
    drop(t);
    thread::spawn(move || link.send(Link::Lost).unwrap())
        .join()
        .unwrap();
    crate::value::receive(Duration::from_millis(1));
    assert_eq!(view.peek(|v| (v.speed.get(), v.resets)), (0, 1));
}

#[derive(Default)]
struct Burst {
    seen: Vec<(usize, u32)>,
    clicks: Value<u32>,
    /// Number of messages at the time of each click.
    clicked_at: Vec<usize>,
}
impl View for Burst {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.button("click").on_click(|this, _| {
            this.clicks.update(|n| *n += 1);
            this.clicked_at.push(this.seen.len());
        });
    }
}
fn work(time: Duration) {
    let start = std::time::Instant::now();
    while start.elapsed() < time {}
}
#[test]
fn a_burst_from_four_threads_loses_nothing_and_lets_input_through() {
    let mut t = Test::new(Burst::default());
    let sender = t.view.update(|_, cx| {
        cx.sender(|this, message, _| {
            work(Duration::from_micros(5));
            this.seen.push(message);
        })
    });
    let threads: Vec<_> = (0..4)
        .map(|id| {
            let sender = sender.clone();
            thread::spawn(move || (0..2500).for_each(|n| sender.send((id, n)).unwrap()))
        })
        .collect();
    threads.into_iter().for_each(|t| t.join().unwrap());
    let mut frames = 0;
    while t.window.needs_frame() {
        t.click("click");
        t.window.frame(&mut t.engine);
        frames += 1;
        assert!(frames < 1000);
    }
    t.view.peek(|v| {
        assert_eq!(v.seen.len(), 10_000);
        for id in 0..4 {
            let of_thread = v.seen.iter().filter(|m| m.0 == id).map(|m| m.1);
            assert!(of_thread.eq(0..2500));
        }
        // 50 ms of work need at least 20 frames of 2 ms, with a click between them.
        assert!(frames >= 20, "{frames} frames");
        assert_eq!(v.clicked_at.len(), frames);
        let between = v.clicked_at.iter().filter(|n| (1..10_000).contains(*n));
        assert!(between.count() >= 19);
    });
}
#[test]
fn a_flood_does_not_delay_another_sender() {
    let mut t = Test::new(Burst::default());
    let make = |t: &Test<Burst>, id: usize| {
        t.view.update(|_, cx| {
            cx.sender(move |this, n, _| {
                work(Duration::from_micros(5));
                this.seen.push((id, n));
            })
        })
    };
    let (samples, link) = (make(&t, 0), make(&t, 1));
    (0..5000).for_each(|n| samples.send(n).unwrap());
    link.send(0).unwrap();
    let mut at = None;
    // On a busy computer, the time of a frame can be over early.
    for _ in 0..5 {
        t.window.frame(&mut t.engine);
        at = at.or(t.view.peek(|v| v.seen.iter().position(|m| m.0 == 1)));
    }
    assert!(at.is_some_and(|at| at <= 64), "{at:?}");
}
#[test]
fn a_full_sender_gives_the_message_back() {
    logged();
    let mut t = Test::new(Burst::default());
    let sender = t
        .view
        .update(|_, cx| cx.sender_with_limit(3, |this, n, _| this.seen.push((0, n))));
    (0..3).for_each(|n| sender.send(n).unwrap());
    assert_eq!(sender.send(3), Err(SendError::Full(3)));
    assert_eq!(sender.send(4), Err(SendError::Full(4)));
    let log = logged();
    assert!(log.len() == 1 && log[0].contains("3 wait"), "{log:?}");
    t.frame();
    sender.send(5).unwrap();
    t.frame();
    let seen: Vec<_> = t.view.peek(|v| v.seen.iter().map(|m| m.1).collect());
    assert_eq!(seen, [0, 1, 2, 5]);
}
#[test]
fn a_sender_and_its_messages_end_with_the_entity() {
    let entity = Entity::new(0);
    let guard = Arc::new(());
    let held = guard.clone();
    let sender = entity.update(|_, cx| {
        cx.sender(move |_, _: Arc<()>, _| {
            let _ = &held;
        })
    });
    sender.send(guard.clone()).unwrap();
    assert_eq!(Arc::strong_count(&guard), 3);
    drop(entity);
    assert_eq!(Arc::strong_count(&guard), 1);
    assert_eq!(sender.send(guard.clone()), Err(SendError::Closed(guard)));
    crate::value::receive(Duration::from_millis(1));
}
#[test]
fn a_message_can_end_its_entity_and_send_others() {
    let other = Rc::new(Cell::new(None));
    let runs = Rc::new(Cell::new(0));
    let entity = Entity::new(0);
    let sender = entity.update(|_, cx| {
        let (other, runs) = (other.clone(), runs.clone());
        cx.sender(move |_, n: u32, _| {
            runs.set(runs.get() + 1);
            if n == 1 {
                drop::<Option<Entity<i32>>>(other.take());
            }
        })
    });
    other.set(Some(entity));
    (0..4).for_each(|n| sender.send(n).unwrap());
    crate::value::receive(Duration::from_millis(100));
    assert_eq!(runs.get(), 2);

    // A message that sends itself again ends with the time of each frame.
    let entity = Entity::new(0);
    let again = Rc::new(std::cell::OnceCell::<crate::Sender<()>>::new());
    let own = again.clone();
    let sender = entity.update(|_, cx| {
        cx.sender(move |n, (), _| {
            *n += 1;
            own.get().unwrap().send(()).unwrap();
        })
    });
    again.set(sender.clone()).unwrap();
    sender.send(()).unwrap();
    crate::value::receive(Duration::from_millis(1));
    assert!(entity.peek(|n| *n) > 0 && crate::value::is_written());
}

/// Handlers that write what they saw into a log.
#[derive(Default)]
struct Log(Vec<String>);
#[test]
fn handlers_run_once_for_all_changes_and_in_order() {
    let (a, list, selection) = (Value::new(1), ListValue::from([1]), Selection::new());
    let entity = Entity::new(Log::default());
    entity.update(|_, cx| {
        cx.on_change(&a, |this, a, _| this.0.push(format!("a{a}")));
        cx.on_change(&a.derive(|a| a % 2), |this, odd, _| {
            this.0.push(format!("odd{odd}"));
        });
        cx.on_change(&list, |this, rows, _| {
            this.0.push(format!("rows{}", rows.len()));
        });
        cx.on_change(&selection, |this, row, _| {
            this.0.push(format!("selected{}", row.is_some()));
        });
    });
    let take = || {
        settle_values();
        entity.update(|log, _| std::mem::take(&mut log.0)).join(" ")
    };
    assert_eq!(take(), "");
    a.set(2);
    a.set(3);
    list.push(2);
    assert_eq!(take(), "a3 rows2");
    // Back at the start still counts as a change of the value, but the derived one stays.
    a.set(4);
    a.set(3);
    selection.set(list.get_at(0).map(|r| crate::Row::id(&r)));
    assert_eq!(take(), "a3 selectedtrue");
    a.set(4);
    assert_eq!(take(), "a4 odd0");
    drop(entity);
    a.set(5);
    settle_values();
}
#[test]
fn a_handler_can_limit_its_value_before_it_shows() {
    struct Volume(Value<i32>);
    impl View for Volume {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.label(&self.0);
        }
    }
    logged();
    let mut t = Test::new(Volume(Value::new(5)));
    t.view.update(|this, cx| {
        cx.on_change(&this.0, |this, new, _| this.0.set(new.clamp(0, 10)));
    });
    t.view.peek(|v| v.0.set(50));
    let frame = t.frame();
    assert_eq!((t.screen.text().as_str(), frame.bindings), ("10", 1));
    assert_eq!(logged(), Vec::<String>::new());
}
#[test]
fn handlers_that_change_each_other_end_with_a_report() {
    struct Two {
        a: Value<u32>,
        b: Value<u32>,
        runs: u32,
        other: u32,
    }
    logged();
    let entity = Entity::new(Two {
        a: Value::new(0),
        b: Value::new(0),
        runs: 0,
        other: 0,
    });
    entity.update(|this, cx| {
        cx.on_change(&this.a, |this, a, _| {
            this.runs += 1;
            this.b.set(a + 1);
        });
        cx.on_change(&this.b, |this, b, _| {
            this.runs += 1;
            this.a.set(b + 1);
        });
        cx.on_change(&this.b, |this, _, _| this.other += 1);
    });
    entity.peek(|v| v.a.set(1));
    settle_values();
    let log = logged();
    assert!(entity.peek(|v| v.runs) <= 200);
    // A handler that is not part of the loop still sees the end of it.
    assert!(entity.peek(|v| v.other) >= 1);
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0].matches("reactions.rs").count(), 2, "{log:?}");
    assert!(!crate::follow::has_reactions());
    // It starts again with the next change, and is not reported again.
    let before = entity.peek(|v| v.runs);
    entity.peek(|v| v.a.set(0));
    settle_values();
    assert!(entity.peek(|v| v.runs) > before);
    assert_eq!(logged(), Vec::<String>::new());
}

#[test]
fn values_lists_and_derived_values_can_be_combined() {
    let (a, list) = (Value::new(2), ListValue::from([1, 2, 3]));
    let double = a.derive(|a| a * 2);
    let more: DerivedList<i32> = list.derive_list(|rows| rows.retain(|r| **r > 1));
    let all = (&a, &double, &more).derive(|a, double, rows| a + double + rows.len() as i32);
    let is_long = list.derive(|rows| rows.len() > 3);
    assert_eq!((all.get(), is_long.get()), (8, false));
    a.set(3);
    list.push(9);
    assert_eq!((all.get(), is_long.get()), (12, true));
}

struct Bound {
    on: Value<bool>,
    size: Value<f32>,
    /// Not a value.
    plain: f32,
    rows: ListValue<f32>,
}
impl View for Bound {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.block()
            .bind_width(|this| this.size.get() * this.plain)
            .bind_height(|this| this.size.get())
            .bind_offset(|this| [this.size.get(), 0.])
            .bind_translate(|this| [0., this.size.get()])
            .bind_opacity(|this| if this.on.get() { 1. } else { 0.5 })
            .bind_background(|this| Color::theme(u32::from(this.on.get())))
            .bind_border_color(|_| Color::theme(3))
            .bind_border(|this| this.size.get() / 10.)
            .bind_radius(|this| this.size.get() / 5.);
        ui.button("")
            .align_self(Align::Start, Align::Start)
            .bind_disabled(|this| !this.on.get())
            .bind_color(|this| Color::theme(u32::from(this.on.get())))
            .bind_text(|this, out| write!(out, "size{}", this.size.get()))
            .bind_font_size(|this| this.size.get())
            .bind_line_height(|this| this.size.get() / 10.)
            .on_click(|this, _| this.size.set(20.));
        ui.each(&self.rows, |ui| {
            ui.button("")
                .bind_text(|this, row, out| write!(out, "row{}", **row * this.size.get()))
                .bind_opacity(|_, row| **row)
                .bind_translate(|_, row| [**row, 0.])
                .bind_offset(|_, row| [**row, 0.])
                .bind_font_size(|this, row| **row * this.size.get() * 4.)
                .bind_line_height(|_, row| **row * 4.)
                .bind_border(|_, row| **row * 2.)
                .bind_radius(|_, row| **row * 8.)
                .bind_border_color(|_, _| Color::theme(2));
        });
    }
}
#[test]
fn each_property_can_be_computed_from_the_view() {
    logged();
    let view = Entity::new(Bound {
        on: Value::new(false),
        size: Value::new(10.),
        plain: 3.,
        rows: ListValue::from([0.5]),
    });
    let mut t = Test::of(&view, [400., 300.]);
    let shown = t.screen.shown();
    assert_eq!(shown[0].rect[2..], [30., 10.]);
    assert_eq!((shown[0].opacity, shown[0].color), (0.5, Color::theme(0)));
    t.click("size10");
    assert_eq!(t.text(), "size10 row5");
    view.peek(|v| v.on.set(true));
    t.frame();
    t.click("size10");
    assert_eq!(t.text(), "size20 row10");
    let shown = t.screen.shown();
    assert_eq!(shown[0].rect[2..], [60., 20.]);
    assert_eq!((shown[0].opacity, shown[0].color), (1., Color::theme(1)));
    // A new window has no pointer over the button.
    t.window.pointer_moved([399., 299.]);
    t.frame();
    t.compare_with_new("bound");
    assert_eq!(logged(), Vec::<String>::new());
}
#[test]
fn a_condition_follows_what_it_read_last() {
    struct Either(Value<bool>, Value<u32>, Rc<Cell<u32>>);
    impl View for Either {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.when(
                |this| this.0.get() || this.1.get() > 5,
                |this, ui| {
                    this.2.set(this.2.get() + 1);
                    ui.label("yes");
                },
            );
        }
    }
    let runs = Rc::new(Cell::new(0));
    let (a, b) = (Value::new(false), Value::new(0));
    let mut t = Test::new(Either(a.clone(), b.clone(), runs.clone()));
    t.window.set_checks(false);
    b.set(6);
    assert_eq!((t.text().as_str(), runs.get()), ("yes", 1));
    // Another reason for the same result.
    a.set(true);
    assert_eq!((t.text().as_str(), runs.get()), ("yes", 1));
    // It does not read this one any more.
    b.set(7);
    assert_eq!(t.frame().bindings, 0);
    a.set(false);
    b.set(0);
    assert_eq!((t.text().as_str(), runs.get()), ("", 1));
}

#[test]
fn a_condition_with_a_plain_field_follows_notify() {
    struct Plain(bool);
    impl View for Plain {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.when(
                |this| this.0,
                |_, ui| {
                    ui.label("yes");
                },
            );
        }
    }
    logged();
    let mut t = Test::new(Plain(false));
    t.view.update(|this, cx| {
        this.0 = true;
        cx.notify();
    });
    assert_eq!(t.text(), "yes");
    assert_eq!(logged(), [""; 0]);
    t.view.update(|this, _| this.0 = false);
    #[cfg(debug_assertions)]
    assert!(t.window.needs_frame());
    t.frame();
    #[cfg(debug_assertions)]
    assert!(logged()[0].contains("Call `cx.notify()`"));
}

#[test]
fn a_row_stops_following_a_value_that_it_does_not_read_any_more() {
    type Sample = (Value<bool>, Value<u32>);
    struct Samples(ListValue<Sample>);
    impl View for Samples {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.each(&self.0, |ui| {
                ui.text(|_, row, out| match row.0.get() {
                    true => out.push("known"),
                    false => write!(out, "live{}", row.1.get()),
                });
                ui.label("x").bind_width(|_, row| row.1.get() as f32);
            });
        }
    }
    let (known, live) = (Value::new(false), Value::new(1));
    let list = ListValue::from([(known.clone(), live.clone())]);
    let mut t = Test::new(Samples(list.clone()));
    live.set(20);
    assert_eq!(t.frame().bindings, 2);
    known.set(true);
    assert_eq!(t.frame().bindings, 1);
    for n in 30..33 {
        live.set(n);
        // Only the width.
        assert_eq!(t.frame().bindings, 1);
    }
    known.set(false);
    assert_eq!(t.text(), "live32 x");
    live.set(40);
    assert_eq!(t.frame().bindings, 2);
    assert_eq!(t.screen.text(), "live40 x");
    // Many switches leave nothing behind.
    for n in 0..200 {
        known.set(n % 2 == 0);
        t.frame();
    }
    assert!(live.followers() < 20, "{}", live.followers());
    // Another row gets the place of the old one.
    list.remove_at(0);
    list.push((known.clone(), live.clone()));
    t.frame();
    live.set(50);
    assert_eq!(
        (t.frame().bindings, t.screen.text().as_str()),
        (2, "live50 x")
    );
}

#[test]
fn a_large_part_that_changes_nothing_is_reported() {
    struct Large(Value<u32>, usize);
    impl View for Large {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.part(|this, ui| {
                for i in 0..this.1 {
                    ui.label(if this.0.get() > 100 { "high" } else { "low" })
                        .key(i);
                }
            });
        }
    }
    logged();
    for (count, warnings) in [(40, 1), (5, 0)] {
        let mut t = Test::new(Large(Value::new(0), count));
        for n in [1, 2, 101, 102, 103] {
            t.view.peek(|v| v.0.set(n));
            t.frame();
        }
        assert_eq!(logged().len(), 0);
        for n in 104..110 {
            t.view.peek(|v| v.0.set(n));
            t.frame();
        }
        let log = logged();
        assert_eq!(log.len(), warnings, "{log:?}");
        assert!(
            log.iter()
                .all(|l| l.contains("40 elements") && l.contains("reactions.rs"))
        );
    }
}
#[test]
fn a_borrowed_entity_retries_after_an_unrelated_derived_read() {
    let count = Entity::new(1);
    let other = Value::new(0);
    let double = derive({
        let count = count.clone();
        move || *count.borrow() * 2
    });
    let unrelated = other.derive(|n| n + 1);
    count.update(|c, cx| {
        *c = 5;
        cx.notify();
        other.set(1);
        assert_eq!(unrelated.get(), 2);
    });
    assert_eq!(double.get(), 10);
}

#[test]
fn a_derived_value_waits_for_an_entity_that_is_being_updated() {
    logged();
    let count = Entity::new(1);
    let other = Value::new(0);
    let double = derive({
        let (count, other) = (count.clone(), other.clone());
        move || count.read(|c| c * 2) + other.get()
    });
    let unrelated = other.derive(|n| n + 1);
    count.update(|c, cx| {
        *c = 5;
        cx.notify();
        other.set(1);
        // This one does not need the entity.
        assert_eq!(unrelated.get(), 2);
        assert_eq!(logged(), Vec::<String>::new());
        assert_eq!(double.get(), 2);
    });
    let log = logged();
    assert!(log.len() == 1 && log[0].contains("reactions.rs"), "{log:?}");
    assert_eq!(double.get(), 11);
    assert_eq!(logged(), Vec::<String>::new());
}

#[test]
fn a_row_of_another_variant_follows_only_its_own_values() {
    struct Item {
        is_group: bool,
        known: Value<bool>,
        live: Value<u32>,
    }
    struct Items(ListValue<Item>);
    impl View for Items {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.each(&self.0, |ui| {
                ui.variant(
                    |item| item.is_group,
                    |ui| {
                        ui.label("group");
                        ui.text(|_, item, out| write!(out, "{}", item.known.get()));
                    },
                );
                ui.text(|_, item, out| match item.known.get() {
                    true => out.push("known"),
                    false => write!(out, "live{}", item.live.get()),
                });
            });
        }
    }
    let (known, live) = (Value::new(false), Value::new(1));
    let item = |is_group| Item {
        is_group,
        known: known.clone(),
        live: live.clone(),
    };
    let list = ListValue::from([item(false)]);
    let mut t = Test::new(Items(list.clone()));
    // The binding of the row gets a number of its own.
    for on in [true, false] {
        known.set(on);
        t.frame();
    }
    list.set_at(0, item(true));
    assert_eq!(t.text(), "group false");
    live.set(2);
    assert_eq!(t.frame().bindings, 0);
    known.set(true);
    assert_eq!(t.text(), "group true");
    list.set_at(0, item(false));
    assert_eq!(t.text(), "known");
    known.set(false);
    assert_eq!(t.text(), "live2");
    live.set(3);
    assert_eq!(t.text(), "live3");
}
#[test]
fn messages_reach_a_view_in_a_test_of_an_application() {
    struct Page(Value<u32>, Value<Option<u32>>);
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.label(self.0.derive(|n| format!("sum {n}")));
            ui.dialog(&self.1, |_, n, ui| {
                ui.label(format!("dialog {n}"));
            });
        }
    }
    let mut t = crate::TestUi::new(Page(Value::new(0), Value::new(None)), [200., 100.]);
    let sender = t.view().update(|this, cx| {
        cx.on_change(&this.0, |this, sum, _| this.1.set(Some(sum)));
        cx.sender(|this, n: u32, _| this.0.update(|sum| *sum += n))
    });
    let thread = std::thread::spawn(move || (1..=100).try_for_each(|n| sender.send(n)));
    assert!(thread.join().unwrap().is_ok());
    t.settle();
    t.find("sum 5050");
    t.find("dialog 5050");
}
#[test]
fn a_value_can_be_taken_and_a_bool_toggled() {
    struct Page(Value<Option<u32>>, Value<bool>);
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.text(|this, out| write!(out, "{:?} {}", this.0.get(), this.1.get()));
        }
    }
    let mut t = crate::TestUi::new(Page(Value::new(Some(1)), Value::new(false)), [200., 50.]);
    t.find("Some(1) false");
    assert_eq!(t.read(|page| page.0.take()), Some(1));
    t.read(|page| page.1.toggle());
    t.settle();
    t.find("None true");
    // Taking nothing changes nothing.
    assert_eq!(t.read(|page| page.0.take()), None);
    assert_eq!(t.frame().values, 0);
}

#[test]
fn observing_an_entity_coalesces_notifications_and_can_end_early() {
    let child = Entity::new(0);
    let parent = Entity::new_with(|cx| {
        cx.observe(&child, |seen: &mut Vec<i32>, child, _| {
            seen.push(child.read(|n| *n))
        });
        Vec::new()
    });
    let task = parent.update(|_, cx| cx.observe(&child, |seen, _, _| seen.push(9)).into_task());
    child.update(|n, _| *n = 1);
    settle_values();
    assert!(parent.read(Vec::is_empty));
    child.update(|n, cx| {
        cx.notify();
        *n = 2;
        cx.notify();
    });
    settle_values();
    assert_eq!(parent.read(Clone::clone), [2, 9]);
    drop(task);
    child.update(|_, cx| cx.notify());
    settle_values();
    assert_eq!(parent.read(Clone::clone), [2, 9, 2]);
}

#[test]
fn either_entity_ending_releases_an_observer_even_with_a_notification_pending() {
    for child_first in [true, false] {
        let child = Entity::new(());
        let parent = Entity::new(());
        let capture = Rc::new(());
        let weak = Rc::downgrade(&capture);
        parent.update(|_, cx| {
            cx.observe(&child, move |_, _, _| {
                let _ = &capture;
                panic!("observer should be gone");
            });
        });
        child.update(|_, cx| cx.notify());
        let (first, other) = if child_first {
            (child, parent)
        } else {
            (parent, child)
        };
        let gone = first.downgrade();
        drop(first);
        assert!(gone.upgrade().is_none());
        assert!(weak.upgrade().is_none());
        settle_values();
        drop(other);
    }
}
