//! Making views with what belongs to them, and lists from vectors.
use super::*;
use crate::{
    Derived, Handler, ListValue, Sender, Ui, Value, Values as _, WeakEntity, derive_rows,
    value::settle_values,
};
use std::{cell::Cell, collections::HashMap, fmt::Write as _, rc::Rc, time::Duration};

struct Link {
    speed: Value<u32>,
    seen: Vec<u32>,
    sender: Sender<u32>,
    stop: Handler<()>,
    me: WeakEntity<Self>,
}
fn link() -> Entity<Link> {
    Entity::build(|cx| {
        let speed = Value::new(0);
        cx.on_change(&speed, |this: &mut Link, speed, _| this.seen.push(speed));
        assert!(cx.entity().upgrade().is_none());
        Link {
            speed,
            seen: Vec::new(),
            sender: cx.sender(|this, speed, _| this.speed.set(speed)),
            stop: cx.handler(|this, (), _| this.speed.set(0)),
            me: cx.entity().clone(),
        }
    })
}
#[test]
fn an_entity_is_built_with_what_belongs_to_it() {
    let link = link();
    let (sender, stop, speed) = link.peek(|l| (l.sender.clone(), l.stop.clone(), l.speed.clone()));
    assert!(link.peek(|l| l.me.upgrade()) == Some(link.clone()));
    sender.send(7).unwrap();
    crate::value::receive(Duration::from_secs(1));
    settle_values();
    stop.call(());
    crate::entity::run_deferred();
    settle_values();
    assert_eq!(link.peek(|l| l.seen.clone()), [7, 0]);
    // Its own handler does not keep it.
    drop(link);
    assert!(sender.send(1).is_err());
    speed.set(3);
    stop.call(());
    crate::entity::run_deferred();
    assert_eq!(speed.get(), 3);
}
#[test]
fn a_listener_gives_a_handler_to_the_view_that_it_makes() {
    struct Dialog(Handler<u32>);
    struct Page {
        saved: Value<u32>,
        dialog: Option<Entity<Dialog>>,
    }
    let page = Entity::new(Page {
        saved: Value::new(0),
        dialog: None,
    });
    page.update(|this, cx| {
        let save = cx.handler(|this, n, _| this.saved.set(n));
        this.dialog = Some(cx.new_entity(Dialog(save)));
    });
    let dialog = page.peek(|p| p.dialog.clone().unwrap());
    dialog.update(|dialog, _| dialog.0.call(5));
    assert_eq!(page.peek(|p| p.saved.get()), 5);
    // The page holds the dialog, and the handler does not hold the page.
    let weak = page.downgrade();
    drop(page);
    assert!(weak.upgrade().is_none());
    dialog.update(|dialog, _| dialog.0.call(6));
}
#[test]
#[expect(clippy::mutable_key_type, reason = "the hash is that of the identity")]
fn an_entity_is_a_key() {
    let [a, b] = [1, 1].map(Entity::new);
    let names = HashMap::from([(a.clone(), "a"), (b.clone(), "b")]);
    a.update(|n, _| *n = 2);
    assert_eq!((names[&a], names[&b]), ("a", "b"));
}

struct Events {
    all: Value<Vec<(u32, String)>>,
    shown: Derived<Vec<(u32, String)>>,
    runs: Rc<Cell<u32>>,
}
impl View for Events {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.each_by(
            &self.shown,
            |e| e.0,
            |ui| {
                ui.text(|this, event, out| {
                    this.runs.set(this.runs.get() + 1);
                    out.push(&event.1)
                });
            },
        );
        ui.list(&derive_rows(&self.all, |e| e.0), 20., |ui| {
            ui.text(|_, event, out| write!(out, "{}", event.0));
        })
        .height(100.);
    }
}
#[test]
fn a_vector_shows_as_rows_that_stay() {
    let all = Value::new(vec![]);
    let least = Value::new(0);
    let shown = (&all, &least).derive(|all: &Vec<(u32, String)>, least| {
        let mut shown = all.clone();
        shown.retain(|e| e.0 >= *least);
        shown
    });
    let runs = Rc::new(Cell::new(0));
    let mut t = Test::new(Events {
        all: all.clone(),
        shown,
        runs: runs.clone(),
    });
    t.window.set_checks(false);
    assert_eq!(t.text(), "");
    let event = |n: u32, text: &str| (n, text.to_owned());
    all.set(vec![event(1, "one"), event(2, "two"), event(3, "three")]);
    assert_eq!(t.text(), "one two three 1 2 3");
    assert_eq!(runs.replace(0), 3);
    let two = t.find("two");
    // One is gone, one moved, one differs, and one is new.
    all.set(vec![event(3, "three"), event(2, "zwei"), event(4, "four")]);
    assert_eq!(t.text(), "three zwei four 3 2 4");
    assert_eq!((runs.replace(0), t.find("zwei")), (2, two));
    // The same items change nothing.
    all.update(|_| ());
    let frame = t.frame();
    assert_eq!((frame.instances, runs.get()), (0, 0));
    least.set(3);
    assert_eq!(t.text(), "three four 3 2 4");
    assert_eq!(runs.get(), 0);
    let list = derive_rows(&all, |e| e.0);
    all.set(vec![event(9, "nine")]);
    assert_eq!(list.with(|rows| rows[0].0), 9);
}

#[derive(Clone)]
struct Notes {
    log: ListValue<u32>,
}
struct Counter {
    count: Value<u32>,
    notes: Notes,
}
impl crate::Control<Page> for Counter {
    fn show(self, ui: &mut Ui<'_, Page>) {
        ui.control(self, |this, ui| {
            ui.button("add").on_click(|this, _| {
                this.count.update(|n| *n += 1);
                this.notes.log.push(this.count.get());
            });
            ui.label(&this.count);
        });
    }
}
#[derive(Default)]
struct Page {
    again: Value<u32>,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.part(|this, ui| {
            this.again.get();
            ui.add(Counter {
                count: ui.keep("count", || Value::new(ui.keep("start", || 5))),
                notes: ui.keep("notes", || Notes {
                    log: ListValue::default(),
                }),
            });
        });
    }
}
#[test]
fn the_arguments_of_a_control_can_be_kept() {
    let again = Value::new(0);
    let mut t = Test::new(Page {
        again: again.clone(),
    });
    logged();
    t.click("add");
    assert_eq!(t.text(), "add 6");
    again.set(1);
    assert_eq!(t.text(), "add 6");
    t.click("add");
    assert_eq!(t.text(), "add 7");
    assert_eq!(logged(), [""; 0]);
}
