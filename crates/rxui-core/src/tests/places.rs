//! Each kind of interaction inside of a dialog, in content that moves between windows, and below a
//! disabled element.
use super::*;
use crate::{
    Command, DragEvent, ElementRef, Entity, Key, KeyEvent, Movable, PointerButton, Pose, Role,
    ScrollHandle, Spring, Task, TestUi, Ui, Value,
};
use std::{cell::RefCell, rc::Rc, time::Duration};

struct Parts {
    text: Value<String>,
    is_shown: Value<bool>,
    is_off: Value<bool>,
    save: Command,
    log: Value<Vec<String>>,
    task: Option<Task>,
}
impl Parts {
    fn new() -> Self {
        Self {
            text: Value::new("one".into()),
            is_shown: Value::new(true),
            is_off: Value::new(false),
            save: Command::new("Save").with_shortcut(Key::Char('s').with_command()),
            log: Value::default(),
            task: None,
        }
    }
    fn say(&self, text: impl Into<String>) {
        self.log.update(|log| log.push(text.into()));
    }
}
impl View for Parts {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .width(200.)
            .disabled(&self.is_off)
            .on_command(&self.save, |this, _| this.say("save"))
            .show(|ui| {
                ui.button("load").tooltip("Load it").on_click(|this, cx| {
                    this.task = Some(cx.spawn_blocking(
                        || 7,
                        |this, n, _| {
                            this.say(format!("loaded {}", n.unwrap()));
                        },
                    ));
                });
                ui.text_area(&self.text).min_lines(2).key("area");
                ui.label("some words").selectable();
                ui.label("source").on_drag_start(|_, _, cx| {
                    cx.start_drag(7_u32, |_, ui| {
                        ui.label("preview");
                    });
                });
                ui.label("target")
                    .on_drop(|this, e: &DragEvent<u32>, _| this.say(format!("drop {}", e.payload)));
                ui.when(
                    |this| this.is_shown.get(),
                    |_, ui| {
                        ui.label("fades")
                            .transition(Spring::default())
                            .enter_from(Pose::FADED)
                            .exit_to(Pose::FADED);
                    },
                );
            });
    }
}

struct Holder {
    content: Movable,
    is_here: Value<bool>,
    dialog: Value<Option<u32>>,
}
impl View for Holder {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.block().height(40.);
        ui.when(
            |this| this.is_here.get(),
            |this, ui| {
                ui.movable(&this.content);
            },
        );
        ui.dialog(&self.dialog, |this, _, ui| {
            ui.movable(&this.content);
        });
    }
}
fn holder(content: &Movable) -> Entity<Holder> {
    Entity::new(Holder {
        content: content.clone(),
        is_here: Value::new(false),
        dialog: Value::new(None),
    })
}
fn control(c: char) -> KeyEvent {
    Key::Char(c).with_command()
}
fn said(parts: &Entity<Parts>) -> String {
    parts.read(|p| p.log.update(std::mem::take)).join(", ")
}

/// Uses each part once, and looks whether the window rests at the end.
fn use_all(t: &mut TestUi<Holder>, parts: &Entity<Parts>) {
    let start = parts.read(|p| p.text.get());
    // A tooltip and a task.
    t.hover("load");
    t.advance(Duration::from_millis(600));
    assert!(t.has("Load it") && !t.window().needs_frame());
    t.click("load");
    assert!(!t.has("Load it"));
    t.finish_tasks();
    assert_eq!(said(parts), "loaded 7");
    // Edits, undo and a command from the focus.
    t.click(crate::Find::key("area"));
    t.key(Key::End);
    t.write("x");
    assert_eq!(parts.read(|p| p.text.get()), format!("{start}x"));
    assert!(t.key(control('z')));
    assert_eq!(parts.read(|p| p.text.get()), start);
    assert!(t.key(control('s')));
    assert_eq!(said(parts), "save");
    // A selection.
    let words = t.find((Role::Label, "some words")).rect;
    let y = words[1] + words[3] / 2.;
    t.window().pointer_moved([words[0] + 0.1, y]);
    t.window().pointer_pressed(PointerButton::Primary);
    t.settle();
    t.window().pointer_moved([words[0] + 200., y]);
    t.window().pointer_released(PointerButton::Primary);
    t.settle();
    assert_eq!(t.window().selected_text().as_deref(), Some("some words"));
    assert!(!t.window().needs_frame());
    // A drag. In a dialog the input keeps the focus, and its caret does not follow the press.
    t.click(crate::Find::key("area"));
    t.key(Key::End);
    assert!(t.drag_onto("source", "target"));
    if t.focused().is_some() {
        t.write("y");
        assert_eq!(parts.read(|p| p.text.get()), format!("{start}y"));
        t.key(control('z'));
    }
    assert_eq!(said(parts), "drop 7");
    // Leaving and entering.
    parts.update(|p, _| p.is_shown.set(false));
    t.settle();
    assert!(!t.has("fades"));
    assert!(t.window().moves_at().is_some());
    t.advance(Duration::from_secs(3));
    parts.update(|p, _| p.is_shown.set(true));
    t.settle();
    assert!(t.window().moves_at().is_some());
    t.advance(Duration::from_secs(3));
    assert!(t.window().moves_at().is_none() && !t.window().needs_frame());
}

#[test]
fn all_parts_work_in_a_dialog_and_in_content_that_moves() {
    let parts = Entity::new(Parts::new());
    let content = Movable::new(&parts);
    let [first, second] = [0; 2].map(|_| holder(&content));
    let mut t = TestUi::of(&first, [400., 300.]);
    let one = t.current();
    let two = t.open(&second, [400., 300.]);
    let show = |t: &mut TestUi<Holder>, at: usize, dialog: bool| {
        for (n, holder) in [&first, &second].into_iter().enumerate() {
            holder.update(|h, _| {
                h.is_here.set(false);
                h.dialog.set(None);
                if n == at {
                    h.is_here.set(!dialog);
                    h.dialog.set(dialog.then_some(1));
                }
            });
        }
        t.settle();
        t.switch_to([one, two][at]);
        // An entrance can run.
        t.advance(Duration::from_secs(3));
        use_all(t, &parts);
    };
    for (at, dialog) in [(0, false), (1, false), (1, true), (0, true), (0, false)] {
        show(&mut t, at, dialog);
    }
}

#[test]
fn nothing_works_below_a_disabled_element_but_reading() {
    let parts = Entity::new(Parts::new());
    let content = Movable::new(&parts);
    let first = holder(&content);
    let mut t = TestUi::of(&first, [400., 300.]);
    first.update(|h, _| h.is_here.set(true));
    t.settle();
    t.click(crate::Find::key("area"));
    parts.update(|p, _| p.is_off.set(true));
    t.settle();
    t.advance(Duration::from_secs(3));
    // The input keeps the focus, and gets no keys.
    assert!(!t.window().text_committed("x"));
    assert!(!t.key(control('z')) && !t.key(control('s')));
    assert_eq!(parts.read(|p| p.text.get()), "one");
    t.drag("source", [0., 20.]);
    assert!(!t.window().is_drag_source());
    let load = t.find((Role::Button, "load")).center();
    t.click_at(load);
    t.finish_tasks();
    assert_eq!(said(&parts), "");
    // The tooltip can say why it is disabled.
    t.window().pointer_moved([300., 200.]);
    t.settle();
    t.hover((Role::Button, "load"));
    t.advance(Duration::from_millis(600));
    assert!(t.has("Load it") && !t.window().needs_frame());
    // Movement goes on.
    parts.update(|p, _| p.is_shown.set(false));
    t.settle();
    assert!(t.window().moves_at().is_some());
    t.advance(Duration::from_secs(3));
    assert!(!t.window().needs_frame());
}

/// A box beside a button, which follows it.
struct Beside {
    button: ElementRef,
    top: Value<f32>,
    is_shown: Value<bool>,
    scroll: ScrollHandle,
    seen: Rc<RefCell<Vec<Option<[f32; 4]>>>>,
}
impl View for Beside {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        self.seen.borrow_mut().push(self.button.rect());
        ui.stack().width(300.).height(200.).show(|ui| {
            ui.scroll()
                .scroll_handle(&self.scroll)
                .height(100.)
                .show(|ui| {
                    ui.block().width(1.).bind_height(|this| this.top.get());
                    ui.when(
                        |this| this.is_shown.get(),
                        |this, ui| {
                            ui.button("here")
                                .width(50.)
                                .height(20.)
                                .reference(&this.button)
                                .on_click(|this, _| {
                                    this.seen.borrow_mut().push(this.button.rect());
                                });
                        },
                    );
                    ui.block().width(1.).height(500.);
                });
            ui.label("beside").bind_translate(|this| {
                let rect = this.button.rect().unwrap_or_default();
                [rect[0] + rect[2], rect[1]]
            });
        });
    }
}
#[test]
fn a_measured_reference_tells_where_its_element_is() {
    let view = Beside {
        button: ElementRef::measured(),
        top: Value::new(30.),
        is_shown: Value::new(true),
        scroll: ScrollHandle::new(),
        seen: Rc::default(),
    };
    let mut t = TestUi::new(view, [400., 300.]);
    let place = |t: &TestUi<Beside>| t.read(|b| b.button.rect());
    // What follows it is right in the same frame.
    assert_eq!(place(&t), Some([0., 30., 50., 20.]));
    assert_eq!(t.find("beside").rect[..2], [50., 30.]);
    t.click("here");
    let seen = t.read(|b| b.seen.take());
    // The view reads it while it is built, so it is built again as soon as there is a place.
    assert_eq!(seen[0], None);
    assert_eq!(seen[1..], vec![Some([0., 30., 50., 20.]); seen.len() - 1]);
    t.update(|b, _| b.top.set(60.));
    t.frame();
    assert_eq!(t.find("beside").rect[..2], [50., 60.]);
    t.update(|b, _| b.scroll.set_offset([0., 25.]));
    t.frame();
    assert_eq!(place(&t), Some([0., 35., 50., 20.]));
    assert_eq!(t.find("beside").rect[..2], [50., 35.]);
    // Then nothing runs any more.
    assert_eq!(t.frame().bindings, 0);
    t.update(|b, _| b.is_shown.set(false));
    t.frame();
    assert_eq!(place(&t), None);
    assert_eq!(t.find("beside").rect[..2], [0., 0.]);
    t.update(|b, _| b.is_shown.set(true));
    t.frame();
    assert_eq!(place(&t), Some([0., 35., 50., 20.]));
    assert!(t.warnings().is_empty());
    assert_eq!(ElementRef::new().rect(), None);
    assert_eq!(t.warnings().len(), 1);
}
#[test]
fn a_measured_reference_follows_its_element_to_another_window() {
    struct Shared(ElementRef);
    impl View for Shared {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.button("one").width(50.).height(20.).reference(&self.0);
            ui.text(|this, out| write!(out, "{:?}", this.0.rect().map(|r| r[0])));
        }
    }
    struct Second(Entity<Shared>);
    impl View for Second {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.row().padding(7.).show(|ui| {
                ui.view(&self.0);
            });
        }
    }
    let shared = Entity::new(Shared(ElementRef::measured()));
    let mut t = TestUi::of(&shared, [200., 100.]);
    let first = t.current();
    let second = t.open(&Entity::new(Second(shared.clone())), [200., 100.]);
    // Each window shows its own.
    assert!(t.has("Some(0.0)"));
    t.switch_to(second);
    t.settle();
    assert!(t.has("Some(7.0)"));
    t.close(first);
    t.switch_to(second);
    assert_eq!(shared.read(|s| s.0.rect()), Some([7., 7., 50., 20.]));
    t.close(second);
    assert_eq!(shared.read(|s| s.0.rect()), None);
}
