//! Each kind of interaction inside of a dialog, in content that moves between windows, and below a
//! disabled element.
use super::*;
use crate::{
    Command, DragEvent, Key, KeyEvent, Movable, PointerButton, Pose, Role, Spring, Task, TestUi,
    Ui, Value,
};
use std::time::Duration;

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
    Key::Char(c).with_command().into()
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
        t.select([one, two][at]);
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
