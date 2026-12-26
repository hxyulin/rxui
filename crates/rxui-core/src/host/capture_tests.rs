use super::*;
use crate::{
    Entity, Key, KeyCode, Movable, PointerButton, Ui, Value, View, Windows,
    host::{
        guarded,
        keyboard::{Keyboard, Press, Step, SystemEdit},
    },
    tests::FakeText,
    unlock_pointer,
};
use std::{cell::RefCell, rc::Rc};
use winit::{
    event::{Ime, WindowEvent},
    keyboard::{KeyCode as Place, PhysicalKey},
};

/// What listeners and the system got, in one order.
type Log = Rc<RefCell<Vec<String>>>;

struct Game {
    log: Log,
    /// The listener panics for this entry.
    panics_at: Value<String>,
    disabled: Value<bool>,
    text: Value<String>,
}
impl Game {
    fn note(&self, text: String) {
        let panics = self.panics_at.get() == text;
        self.log.borrow_mut().push(text);
        assert!(!panics, "a listener panicked");
    }
}
impl View for Game {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .disabled(&self.disabled)
            .on_raw_key(|this, e, cx| {
                let repeat = if e.is_repeat { " again" } else { "" };
                let way = if e.is_pressed { "down" } else { "up" };
                this.note(format!("{:?} {way}{repeat}", e.code));
                if e.code == KeyCode::Escape {
                    cx.window().unwrap().unlock_pointer();
                }
            })
            .on_raw_motion(|this, e, _| {
                this.note(format!("motion {}", e.delta[0]));
                if e.delta[0] < 0. {
                    unlock_pointer();
                }
            })
            .on_pointer_down(|this, _, _| this.note("press".into()))
            .on_pointer_up(|this, _, _| this.note("release".into()))
            .on_pointer_move(|this, _, _| this.note("move".into()))
            .on_click(|this, _| this.note("click".into()))
            .on_window(|this, change, _| this.note(format!("{change:?}")))
            .show(|ui| {
                ui.text_input(&self.text).width(100.).height(20.);
            });
    }
}

/// The system, which writes what it does.
struct Fake {
    log: Log,
    lock: Result<Lock, String>,
}
impl Native for Fake {
    fn lock(&mut self, _: bool) -> Result<Lock, String> {
        self.log.borrow_mut().push("[lock]".into());
        self.lock.clone()
    }
    fn unlock(&mut self) {
        self.log.borrow_mut().push("[unlock]".into());
    }
    fn set_cursor_visible(&mut self, is_visible: bool) {
        self.log.borrow_mut().push(format!("[cursor {is_visible}]"));
    }
    fn set_fullscreen(&mut self, is_fullscreen: bool) {
        let entry = format!("[fullscreen {is_fullscreen}]");
        self.log.borrow_mut().push(entry);
    }
}

struct Bench {
    window: Window,
    input: Input,
    system: Fake,
    view: Entity<Game>,
    log: Log,
    now: f64,
}
impl Bench {
    /// A window with the focus, on a system that locks at once.
    fn new() -> Self {
        let log = Log::default();
        let view = Entity::new(Game {
            log: log.clone(),
            panics_at: Value::default(),
            disabled: Value::new(false),
            text: Value::default(),
        });
        let mut bench = Self {
            window: Window::new(&view, [400., 300.], 1.),
            input: Input::new(true),
            system: Fake {
                log: log.clone(),
                lock: Ok(Lock::Locked),
            },
            view,
            log,
            now: 100.,
        };
        bench.window.frame(&mut FakeText::default());
        bench.focus(true);
        assert_eq!(bench.take(), "Focus(true)");
        bench
    }
    fn take(&self) -> String {
        self.log.take().join(", ")
    }
    fn focus(&mut self, has_focus: bool) {
        (self.input).focus(has_focus, &mut self.window, &mut self.system);
    }
    fn key(&mut self, place: Place, is_down: bool, repeat: bool) {
        let press = Press {
            place: PhysicalKey::Code(place),
            key: match place {
                Place::KeyW => Key::Char('w'),
                Place::KeyI => Key::Char('i'),
                _ => Key::Other,
            },
            is_down,
            repeat,
            text: (place == Place::KeyW).then(|| "w".into()),
        };
        self.input.keyboard.key(&mut self.window, press);
        self.fulfill();
    }
    fn fulfill(&mut self) -> bool {
        (self.input).fulfill(&mut self.window, &mut self.system, self.now)
    }
    fn with_handle(&mut self, f: impl FnOnce(&crate::WindowHandle)) {
        let id = self.window.id;
        crate::refs::in_window(id, id, || {
            self.view.update(|_, cx| f(&cx.window().unwrap()));
        });
    }
    fn wish(&mut self, wish: impl FnOnce(&crate::WindowHandle)) {
        self.with_handle(wish);
        self.fulfill();
    }
    fn motion(&mut self, x: f64) {
        let event = MotionEvent {
            delta: [x, 0.],
            time: self.now,
        };
        self.input.motion(&mut self.window, event);
        self.fulfill();
    }
    /// Locks the pointer, holds W and the primary button, and forgets the log.
    fn play(&mut self) {
        self.window.pointer_moved([200., 200.]);
        self.input.has_left = false;
        self.wish(|w| w.lock_pointer());
        self.key(Place::KeyW, true, false);
        (self.input).button(&mut self.window, PointerButton::Primary, true);
        self.take();
    }
    fn is_free(&self) -> bool {
        self.input.keyboard.down.is_empty()
            && self.input.buttons.is_empty()
            && self.input.capture.lock() == PointerLock::Off
            && self.window.known().lock == PointerLock::Off
    }
}
const END: &str = "[unlock], [cursor true], Char('W') up, release, Lock(Off)";

#[test]
fn a_key_counts_from_its_press_until_its_release() {
    let mut b = Bench::new();
    b.key(Place::KeyW, true, false);
    b.key(Place::KeyW, true, true);
    b.key(Place::KeyW, false, false);
    assert_eq!(
        b.take(),
        "Char('W') down, Char('W') down again, Char('W') up"
    );
    // These were pressed in another window.
    b.key(Place::KeyA, true, true);
    b.key(Place::KeyA, false, false);
    assert_eq!(b.take(), "");
    // The system lost a release.
    b.key(Place::KeyW, true, false);
    b.key(Place::KeyW, true, false);
    b.key(Place::KeyW, false, false);
    assert_eq!(
        b.take(),
        "Char('W') down, Char('W') up, Char('W') down, Char('W') up"
    );
}
#[test]
fn the_focus_takes_everything_with_it() {
    let mut b = Bench::new();
    b.play();
    b.focus(false);
    assert_eq!(b.take(), format!("{END}, Focus(false)"));
    assert!(b.is_free());
    // What happens later belongs to a key and a button that no longer count.
    b.key(Place::KeyW, true, true);
    b.key(Place::KeyW, false, false);
    (b.input).button(&mut b.window, PointerButton::Primary, false);
    b.motion(5.);
    assert_eq!(b.take(), "");
    // The lock does not come back.
    b.focus(true);
    assert_eq!(b.take(), "Focus(true)");
    assert!(b.is_free());
}
#[test]
fn a_lock_without_the_focus_is_refused() {
    let mut b = Bench::new();
    b.focus(false);
    b.take();
    b.wish(|w| w.lock_pointer());
    assert_eq!(b.take(), "LockRefused");
    b.focus(true);
    b.system.lock = Err("the system cannot".into());
    b.take();
    b.wish(|w| w.lock_pointer());
    assert_eq!(b.take(), "[lock], LockRefused");
    assert!(b.is_free());
}
#[test]
fn motion_comes_only_while_the_pointer_is_locked() {
    let mut b = Bench::new();
    b.system.lock = Ok(Lock::Waiting);
    b.motion(1.);
    b.wish(|w| w.lock_pointer());
    b.motion(2.);
    // A listener that ends a lock at each change would otherwise end its own request.
    assert_eq!(b.take(), "[lock]");
    let is_waiting = |b: &mut Bench| {
        let mut waits = false;
        b.with_handle(|w| waits = w.is_waiting_for_lock());
        waits
    };
    assert!(is_waiting(&mut b));
    assert!(b.input.capture.wakes_at(b.now).is_some());
    b.input.lock_started(&mut b.window, &mut b.system);
    b.motion(3.);
    // The listener ends the lock, so the next one does not come.
    b.motion(-1.);
    b.motion(4.);
    assert_eq!(
        b.take(),
        "[cursor false], Lock(Locked), motion 3, motion -1, [unlock], [cursor true], Lock(Off)"
    );
    // An answer that comes late.
    b.input.lock_started(&mut b.window, &mut b.system);
    assert_eq!(b.take(), "");
    assert!(!is_waiting(&mut b));
}
#[test]
fn each_request_for_the_pointer_gets_one_answer() {
    let mut b = Bench::new();
    b.system.lock = Ok(Lock::Waiting);
    b.wish(|w| w.lock_pointer());
    b.wish(|w| w.lock_pointer());
    b.focus(false);
    assert_eq!(b.take(), "[lock], [unlock], LockRefused, Focus(false)");
    b.focus(true);
    b.take();
    b.wish(|w| w.lock_pointer());
    b.wish(|w| w.unlock_pointer());
    assert_eq!(b.take(), "[lock], [unlock], LockRefused");
    assert!(b.is_free());
}
#[test]
fn a_confined_pointer_does_not_move_for_the_elements() {
    let mut b = Bench::new();
    b.system.lock = Ok(Lock::Confined);
    let moved = WindowEvent::CursorMoved {
        device_id: winit::event::DeviceId::dummy(),
        position: (50., 50.).into(),
    };
    let step = |b: &mut Bench| {
        (b.input).event(&mut b.window, &mut b.system, &moved, 1., || None);
        b.take()
    };
    assert_eq!(step(&mut b), "move");
    b.wish(|w| w.lock_pointer());
    assert_eq!(step(&mut b), "[lock], [cursor false], Lock(Confined)");
    b.motion(1.);
    b.wish(|w| w.unlock_pointer());
    assert_eq!(
        step(&mut b),
        "motion 1, [unlock], [cursor true], Lock(Off), move"
    );
}
#[test]
fn escape_and_a_call_from_anywhere_end_the_lock() {
    let mut b = Bench::new();
    b.play();
    b.key(Place::Escape, true, false);
    assert_eq!(
        b.take(),
        "Escape down, [unlock], [cursor true], Escape up, Char('W') up, release, Lock(Off)"
    );
    // Its repeats and its real release do not count.
    b.key(Place::Escape, true, true);
    b.key(Place::Escape, false, false);
    assert_eq!(b.take(), "");
    b.key(Place::KeyW, false, false);
    b.play();
    // For example, a message says that a link is lost.
    unlock_pointer();
    assert!(b.fulfill());
    assert_eq!(b.take(), END);
    unlock_pointer();
    b.fulfill();
    assert_eq!(b.take(), "");
}
#[test]
fn a_disabled_view_still_gets_the_releases() {
    let mut b = Bench::new();
    b.play();
    b.view.read(|v| v.disabled.set(true));
    b.window.frame(&mut FakeText::default());
    b.key(Place::KeyA, true, false);
    b.motion(1.);
    b.focus(false);
    assert_eq!(b.take(), format!("{END}, Focus(false)"));
}
#[test]
fn a_panic_of_a_listener_leaves_nothing_held() {
    // The panic comes from an event, from a release, and from the end of the lock.
    for (panics_at, rest) in [
        ("motion 7", END),
        (
            "Char('W') up",
            "[unlock], [cursor true], Char('W') up, release, Lock(Off)",
        ),
        ("Lock(Off)", END),
    ] {
        let mut b = Bench::new();
        b.play();
        b.view.read(|v| v.panics_at.set(panics_at.to_owned()));
        let result = catch_unwind(AssertUnwindSafe(|| {
            guarded(
                &mut b,
                |b| (b.input).let_go_after_panic(&mut b.window, &mut b.system),
                |b| {
                    b.motion(7.);
                    b.focus(false);
                },
            );
        }));
        assert!(result.is_err());
        assert!(b.is_free(), "{panics_at}");
        let log = b.take();
        let log = log.strip_prefix("motion 7, ").unwrap();
        let log = log.trim_end_matches(", Focus(false)");
        assert_eq!(log, rest, "{panics_at}");
    }
}
#[test]
fn changes_of_fullscreen_wait_for_each_other() {
    let mut b = Bench::new();
    b.wish(|w| w.set_fullscreen(true));
    b.wish(|w| w.set_fullscreen(false));
    b.wish(|w| w.set_fullscreen(true));
    b.wish(|w| w.set_fullscreen(false));
    assert_eq!(b.take(), "[fullscreen true]");
    let ended = |b: &mut Bench, is_on| {
        (b.input).fullscreen_ended(is_on, &mut b.window, &mut b.system, b.now);
        b.take()
    };
    // Only the last wish counts.
    assert_eq!(ended(&mut b, true), "[fullscreen false], Fullscreen(true)");
    assert_eq!(ended(&mut b, false), "Fullscreen(false)");
    b.wish(|w| w.set_fullscreen(false));
    assert_eq!(b.take(), "");
    // The user does it, and the application asks for the same during the animation.
    b.input.capture.fullscreen_started(b.now);
    b.wish(|w| w.set_fullscreen(true));
    assert_eq!(ended(&mut b, true), "Fullscreen(true)");
    assert_eq!(b.input.capture.wakes_at(b.now), None);
    // The system never tells the end.
    b.wish(|w| w.set_fullscreen(false));
    assert!(!b.input.capture.is_overdue(b.now + 1.));
    assert!(b.input.capture.is_overdue(b.now + LONGEST_CHANGE));
    assert_eq!(b.take(), "[fullscreen false]");
    assert_eq!(ended(&mut b, true), "");
    b.wish(|w| w.set_fullscreen(false));
    assert_eq!(b.take(), "[fullscreen false]");
}
#[test]
fn a_system_without_an_animation_gets_each_wish() {
    let mut b = Bench::new();
    b.input.capture = Capture::new(false);
    b.wish(|w| w.set_fullscreen(true));
    b.wish(|w| w.set_fullscreen(false));
    assert_eq!(b.take(), "[fullscreen true], [fullscreen false]");
}
#[test]
fn the_application_can_hide_the_pointer_without_a_lock() {
    let mut b = Bench::new();
    b.wish(|w| w.set_cursor_hidden(true));
    b.wish(|w| w.lock_pointer());
    b.wish(|w| w.unlock_pointer());
    assert_eq!(
        b.take(),
        "[cursor false], [lock], Lock(Locked), [unlock], Lock(Off)"
    );
    b.wish(|w| w.set_cursor_hidden(false));
    assert_eq!(b.take(), "[cursor true]");
}
#[test]
fn an_input_method_composes_and_knows_the_caret() {
    let mut b = Bench::new();
    let ime = |b: &mut Bench, event| {
        let event = WindowEvent::Ime(event);
        (b.input).event(&mut b.window, &mut b.system, &event, 1., || None);
        b.window.frame(&mut FakeText::default());
        b.window.caret_rect().map(|rect| rect[0])
    };
    assert_eq!(b.window.caret_rect(), None);
    b.window.key_pressed(Key::Tab);
    let start = ime(&mut b, Ime::Enabled).unwrap();
    // The caret goes with the text that is not final, so the list of the input method does too.
    let composing = ime(&mut b, Ime::Preedit("にほ".into(), Some((6, 6)))).unwrap();
    assert!(composing > start);
    assert_eq!(b.view.read(|v| v.text.get()), "");
    // As winit does: first an empty text, then the final one.
    assert_eq!(ime(&mut b, Ime::Preedit(String::new(), None)), Some(start));
    ime(&mut b, Ime::Commit("日本".into()));
    assert_eq!(b.view.read(|v| v.text.get()), "日本");
    // It ends without a final text, because the window lost the focus.
    let end = b.window.caret_rect().map(|rect| rect[0]);
    ime(&mut b, Ime::Preedit("ご".into(), None));
    assert_eq!(ime(&mut b, Ime::Disabled), end);
    assert_eq!(b.view.read(|v| v.text.get()), "日本");
}

/// Shows a panel with an input, or only another input.
struct Desk {
    is_here: Value<bool>,
    panel: Movable,
    other: Value<String>,
}
impl View for Desk {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.when(
            |this| this.is_here.get(),
            |this, ui| {
                ui.movable(&this.panel);
            },
        );
        ui.text_input(&self.other).width(100.).height(20.);
    }
}
struct Note(Value<String>);
impl View for Note {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.text_input(&self.0).width(100.).height(20.);
    }
}
#[test]
fn an_input_method_stays_in_its_window() {
    let note = Value::new(String::new());
    let panel = Movable::new(&Entity::new(Note(note.clone())));
    let here = [Value::new(true), Value::new(false)];
    let others = [Value::<String>::default(), Value::default()];
    let mut windows = Windows::new();
    let ids = [0, 1].map(|i| {
        let desk = Desk {
            is_here: here[i].clone(),
            panel: panel.clone(),
            other: others[i].clone(),
        };
        windows.open(&Entity::new(desk), [200., 200.], 1.)
    });
    let mut keyboards = [Keyboard::default(), Keyboard::default()];
    let frames = |windows: &mut Windows| {
        for id in ids.into_iter().chain(ids) {
            windows.get(id).unwrap().frame(&mut FakeText::default());
        }
    };
    let preedit = |text: &str| Ime::Preedit(text.into(), None);
    frames(&mut windows);
    let first = windows.get(ids[0]).unwrap();
    first.key_pressed(Key::Tab);
    keyboards[0].input_method(first, &preedit("ni"));
    assert!(first.is_composing() && !keyboards[0].check_composition(first));
    // The panel goes to the other window, where the unfinished text ends.
    here[0].set(false);
    here[1].set(true);
    frames(&mut windows);
    let second = windows.get(ids[1]).unwrap();
    assert!(second.focused_input().is_some() && second.is_composing());
    assert!(!keyboards[1].check_composition(second) && !second.is_composing());
    // Events that were already on their way reach nothing in the first window.
    let first = windows.get(ids[0]).unwrap();
    first.key_pressed(Key::Tab);
    assert!(first.focused_input().is_some());
    keyboards[0].input_method(first, &preedit("nih"));
    keyboards[0].input_method(first, &Ime::Commit("你".into()));
    assert!(!first.is_composing());
    assert_eq!(others[0].get(), "");
    // The input method starts again, now for the other input.
    assert!(keyboards[0].check_composition(first));
    keyboards[0].input_method(first, &preedit("ha"));
    assert!(first.is_composing() && !keyboards[0].check_composition(first));
    keyboards[0].input_method(first, &Ime::Commit("好".into()));
    let second = windows.get(ids[1]).unwrap();
    keyboards[1].input_method(second, &preedit("ma"));
    keyboards[1].input_method(second, &Ime::Commit("吗".into()));
    assert_eq!(
        (others[0].get().as_str(), note.get().as_str()),
        ("好", "吗")
    );
}
/// Steps of an input method of Wayland for an input with a text.
fn after_steps(text: &str, steps: &[Step]) -> (String, bool) {
    let mut b = Bench::new();
    b.window.key_pressed(Key::Tab);
    b.window.text_committed(text);
    for step in steps {
        b.input.keyboard.step(&mut b.window, step.clone());
    }
    (b.view.read(|v| v.text.get()), b.window.is_composing())
}
#[test]
fn an_input_method_of_wayland_deletes_around_the_caret() {
    let text = |text: &str| Step {
        text: Some(text.into()),
        ..Step::default()
    };
    let composed = |text: &str| Step {
        composed: Some((text.into(), None)),
        ..Step::default()
    };
    let deletes = |before, after| Step {
        deletes: [before, after],
        ..Step::default()
    };
    let is = |text: &str, composes| (text.to_owned(), composes);
    assert_eq!(after_steps("a", &[text("é")]), is("aé", false));
    assert_eq!(after_steps("a", &[composed("ni")]), is("a", true));
    // A step without an unfinished text ends the one before.
    let over = [composed("ni"), Step::default()];
    assert_eq!(after_steps("a", &over), is("a", false));
    assert_eq!(
        after_steps("a", &[composed("ni"), text("你")]),
        is("a你", false)
    );
    assert_eq!(after_steps("cafe", &[deletes(1, 0)]), is("caf", false));
    let accent = Step {
        text: Some("é".into()),
        composed: Some(("s".into(), None)),
        ..deletes(1, 0)
    };
    assert_eq!(
        after_steps("cafe", std::slice::from_ref(&accent)),
        is("café", true)
    );
    assert_eq!(
        after_steps("cafe", &[composed("x"), accent]),
        is("café", true)
    );
    // It counts too far, or into the middle of a letter.
    assert_eq!(after_steps("né", &[deletes(9, 9)]), is("", false));
    assert_eq!(after_steps("né", &[deletes(1, 0)]), is("n", false));
}
#[test]
fn macos_replaces_and_composes_elsewhere() {
    let mut b = Bench::new();
    b.window.key_pressed(Key::Tab);
    b.window.text_committed("cafe au");
    let keyboard = &mut b.input.keyboard;
    let insert = SystemEdit::Insert(Some(3..4), "é".into());
    assert!(keyboard.edit(&mut b.window, insert));
    assert_eq!(b.view.read(|v| v.text.get()), "café au");
    assert!(keyboard.edit(&mut b.window, SystemEdit::ComposeAt(0..5)));
    keyboard.input_method(&mut b.window, &Ime::Preedit("the".into(), None));
    keyboard.input_method(&mut b.window, &Ime::Commit("thé".into()));
    assert_eq!(b.view.read(|v| v.text.get()), "thé au");
}

#[cfg(feature = "devtools")]
#[test]
fn the_keys_of_the_inspector_are_no_raw_keys() {
    use winit::keyboard::ModifiersState;
    struct Nothing;
    impl crate::devtools::Tool for Nothing {
        fn toggle(&self, _: crate::WindowId) {}
        fn refresh(&self, _: &mut crate::devtools::Desk<'_>) {}
    }
    crate::devtools::install(Rc::new(Nothing));
    let mut b = Bench::new();
    b.key(Place::KeyI, true, false);
    b.key(Place::KeyI, false, false);
    assert_eq!(b.take(), "Char('I') down, Char('I') up");
    let held = match cfg!(target_os = "macos") {
        true => ModifiersState::SUPER | ModifiersState::SHIFT,
        false => ModifiersState::CONTROL | ModifiersState::SHIFT,
    };
    let held = WindowEvent::ModifiersChanged(held.into());
    b.input.keyboard.event(&mut b.window, &held);
    b.key(Place::KeyI, true, false);
    b.key(Place::KeyI, true, true);
    b.key(Place::KeyI, false, false);
    assert_eq!(b.take(), "");
}
