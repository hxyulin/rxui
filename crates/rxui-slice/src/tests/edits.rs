use super::{
    Test,
    keys::{focused, shift},
    layout::Random,
};
use crate::{
    ElementRef, Entity, Key, KeyEvent, Modifiers, PointerButton, Ui, Value, View, edit::Clipboard,
    scene::Color, tree::Kind,
};
use std::{cell::RefCell, rc::Rc, time::Duration};

fn command(c: char) -> KeyEvent {
    let mac = cfg!(target_os = "macos");
    KeyEvent {
        modifiers: Modifiers {
            meta: mac,
            control: !mac,
            ..Modifiers::default()
        },
        ..Key::Char(c).into()
    }
}
fn word(key: Key) -> KeyEvent {
    let mac = cfg!(target_os = "macos");
    KeyEvent {
        modifiers: Modifiers {
            alt: mac,
            control: !mac,
            ..Modifiers::default()
        },
        ..key.into()
    }
}
struct Field(Value<String>);
impl View for Field {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        // The room for the text is 100 wide, and a character 7.
        ui.text_input(&self.0).width(112.).placeholder("empty");
        ui.label(&self.0);
    }
}
fn field(text: &str) -> (Test<Field>, Value<String>) {
    let value = Value::new(text.to_owned());
    let mut t = Test::new(Field(value.clone()));
    t.window.key_pressed(Key::Tab);
    t.frame();
    (t, value)
}
/// Where the caret and the start of the text are, relative to the padding of the input.
fn caret<V>(t: &Test<V>) -> f32 {
    t.window.caret_rect().unwrap()[0] - 6.
}

#[test]
fn typing_writes_the_value_and_shows_it() {
    let (mut t, value) = field("");
    assert_eq!(t.screen.text(), "empty");
    assert!(t.window.text_committed("abc"));
    assert!(t.window.key_pressed(Key::Left));
    t.window.text_committed("x\ny\n");
    assert_eq!(value.get(), "abx yc");
    assert_eq!(t.frame().parts, 0);
    assert_eq!(t.screen.text(), "abx yc abx yc");
    assert_eq!(t.window.selection(), Some((5, 5)));
    assert_eq!(caret(&t), 35.);
    t.compare_text();
}
impl<V: View> Test<V> {
    /// Compares the text on the screen with that of a new window.
    fn compare_text(&self) {
        let new = Test::of(&self.view, [400., 300.]);
        assert_eq!(self.screen.text(), new.screen.text());
    }
}
#[test]
fn keys_move_the_caret_and_delete() {
    let (mut t, value) = field("one two, three");
    let mut keys = |keys: &[KeyEvent]| {
        for key in keys {
            assert!(t.window.key_pressed(*key), "{key:?}");
        }
        (value.get(), t.window.selection().unwrap())
    };
    let of = |text: &str, a, b| (text.to_owned(), (a, b));
    assert_eq!(keys(&[word(Key::Left)]), of("one two, three", 9, 9));
    assert_eq!(keys(&[word(Key::Backspace)]), of("one three", 4, 4));
    assert_eq!(keys(&[word(Key::Delete)]), of("one ", 4, 4));
    assert_eq!(
        keys(&[Key::Home.into(), Key::Delete.into()]),
        of("ne ", 0, 0)
    );
    assert_eq!(keys(&[shift(Key::Right); 2]), of("ne ", 0, 2));
    // Without Shift, a selection collapses to its end.
    assert_eq!(keys(&[Key::Right.into()]), of("ne ", 2, 2));
    assert_eq!(
        keys(&[shift(Key::Home), Key::Backspace.into()]),
        of(" ", 0, 0)
    );
    assert_eq!(
        keys(&[Key::Backspace.into(), Key::Left.into()]),
        of(" ", 0, 0)
    );
    assert!(
        !t.window.key_pressed(Key::Enter),
        "Enter means nothing here"
    );
}
#[test]
fn copied_text_goes_to_the_clipboard() {
    #[derive(Clone, Default)]
    struct Shared(Rc<RefCell<String>>);
    impl Clipboard for Shared {
        fn read(&mut self) -> Option<String> {
            Some(self.0.borrow().clone())
        }
        fn write(&mut self, text: &str) -> bool {
            text.clone_into(&mut self.0.borrow_mut());
            true
        }
    }
    let (mut t, value) = field("abcdef");
    let shared = Shared::default();
    crate::embed::set_clipboard(shared.clone());
    t.window.key_pressed(shift(Key::Left));
    t.window.key_pressed(shift(Key::Left));
    t.window.key_pressed(command('c'));
    assert_eq!(
        (shared.0.borrow().as_str(), value.get().as_str()),
        ("ef", "abcdef")
    );
    t.window.key_pressed(command('x'));
    assert_eq!(value.get(), "abcd");
    *shared.0.borrow_mut() = "1\r\n2".into();
    t.window.key_pressed(Key::Home);
    t.window.key_pressed(command('v'));
    assert_eq!(value.get(), "1 2abcd");
    t.window.key_pressed(command('a'));
    t.window.key_pressed(command('v'));
    assert_eq!(value.get(), "1 2");
    assert!(
        !t.window.key_pressed(command('s')),
        "a shortcut of the application"
    );
}
#[test]
fn the_pointer_places_the_caret_and_selects() {
    let (mut t, _) = field("one two three");
    let press = |t: &mut Test<Field>, x: f32| {
        t.window.pointer_moved([6. + x, 10.]);
        t.window.pointer_pressed(PointerButton::Primary);
    };
    press(&mut t, 7. * 5. + 3.);
    assert_eq!(t.window.selection(), Some((5, 5)));
    // Outside of the input too, while the button is held.
    t.window.pointer_moved([6. + 7. * 2., 200.]);
    assert_eq!(t.window.selection(), Some((5, 2)));
    t.window.pointer_released(PointerButton::Primary);
    t.window.pointer_moved([80., 10.]);
    assert_eq!(t.window.selection(), Some((5, 2)));
    t.frame();
    assert!(
        t.screen
            .shown()
            .iter()
            .any(|s| s.rect == [20., 4., 21., 20.])
    );
    // Two presses select a word, and three select everything.
    for (ms, expected) in [
        (1000, (5, 5)),
        (1200, (4, 7)),
        (1400, (0, 13)),
        (3000, (5, 5)),
    ] {
        t.window.set_time(Duration::from_millis(ms));
        press(&mut t, 7. * 5. + 1.);
        t.window.pointer_released(PointerButton::Primary);
        assert_eq!(t.window.selection(), Some(expected), "{ms}");
    }
}
#[test]
fn a_long_text_scrolls_with_the_caret() {
    let (mut t, value) = field("");
    t.window.text_committed(&"abcdefghij".repeat(3));
    t.frame();
    // 210 wide in 100, with the caret at the right.
    assert_eq!(caret(&t), 100.);
    let input = t.kind(Kind::Input);
    let scroll = |t: &Test<Field>| t.window.tree.input(input).unwrap().scroll;
    assert_eq!(scroll(&t), 110.);
    for _ in 0..5 {
        t.window.key_pressed(Key::Left);
    }
    let frame = t.frame();
    assert_eq!((frame.laid_out, caret(&t), scroll(&t)), (0, 65., 110.));
    t.window.key_pressed(Key::Home);
    t.frame();
    assert_eq!((caret(&t), scroll(&t)), (0., 0.));
    t.window.key_pressed(Key::End);
    t.frame();
    // A press uses the scrolled places.
    t.window.pointer_moved([6. + 100. - 14., 10.]);
    t.window.pointer_pressed(PointerButton::Primary);
    assert_eq!(t.window.selection(), Some((28, 28)));
    // A shorter text leaves no empty room, and without the focus the start shows.
    value.set("abcdefghijabcdef".into());
    t.frame();
    assert_eq!((scroll(&t), t.window.selection()), (12., Some((16, 16))));
    t.window.pointer_moved([300., 200.]);
    t.window.pointer_pressed(PointerButton::Primary);
    t.frame();
    assert_eq!((scroll(&t), t.window.caret_rect()), (0., None));
}
#[test]
fn the_caret_blinks_with_one_instance() {
    let (mut t, _) = field("text");
    let visible = |t: &Test<Field>| t.screen.shown().iter().any(|s| s.rect[2] == 1.5);
    assert!(visible(&t));
    for step in 1..=4 {
        let at = t.window.wakes_at().unwrap();
        t.window.set_time(at - Duration::from_millis(1));
        assert!(!t.window.needs_frame());
        t.window.set_time(at);
        assert!(t.window.needs_frame());
        let frame = t.frame();
        assert_eq!(
            (
                frame.bindings,
                frame.parts,
                frame.laid_out,
                frame.texts,
                frame.instances
            ),
            (0, 0, 0, 0, 1)
        );
        assert_eq!(visible(&t), step % 2 == 0);
    }
    // A hidden caret shows again at once when it moves.
    t.window.set_time(t.window.wakes_at().unwrap());
    t.window.key_pressed(Key::Left);
    t.frame();
    assert!(visible(&t));
    // A blink and another change in one frame.
    t.window.set_time(t.window.wakes_at().unwrap());
    t.view.peek(|v| v.0.set("other".into()));
    t.frame();
    assert_eq!(t.screen.text(), "other other");
}
#[test]
fn an_input_method_shows_text_that_is_not_final() {
    let (mut t, value) = field("ab");
    t.window.key_pressed(shift(Key::Left));
    assert!(t.window.composition_changed("nihao", 2));
    t.frame();
    assert_eq!(value.get(), "ab");
    assert_eq!((t.screen.text().as_str(), caret(&t)), ("anihao ab", 21.));
    // Its keys do nothing here, and a value from elsewhere keeps the place.
    assert!(t.window.key_pressed(Key::Left));
    value.set("xab".into());
    assert_eq!((t.text().as_str(), caret(&t)), ("xanihao xab", 28.));
    t.window.text_committed("你");
    assert_eq!(
        (t.text().as_str(), value.get().as_str()),
        ("xa你 xa你", "xa你")
    );
    t.window.composition_changed("z", 1);
    t.window.composition_changed("", 0);
    assert_eq!(
        (t.text().as_str(), value.get().as_str()),
        ("xa你 xa你", "xa你")
    );
}

/// Accepts only digits, and at most four.
struct Port {
    port: Value<String>,
    input: ElementRef,
}
impl View for Port {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.text_input(&self.port)
            .reference(&self.input)
            .on_propose(|this, text, _| {
                let digits = text.chars().filter(char::is_ascii_digit);
                this.port.set(digits.take(4).collect());
            });
        ui.on_mount(|this, cx| cx.focus(&this.input));
    }
}
#[test]
fn an_input_that_rejects_letters_keeps_the_caret() {
    let port = Value::new("80".to_owned());
    let mut t = Test::new(Port {
        port: port.clone(),
        input: ElementRef::new(),
    });
    assert_eq!(focused(&t), Some("80"));
    t.window.key_pressed(Key::Left);
    // All keys come before the next frame.
    for (typed, value, caret) in [
        ("x", "80", 1),
        ("1", "810", 2),
        ("a2b", "8120", 3),
        ("5", "8125", 4),
        ("7", "8125", 4),
    ] {
        t.window.text_committed(typed);
        assert_eq!(port.get(), value);
        assert_eq!(t.window.selection(), Some((caret, caret)), "{typed}");
    }
    assert_eq!(t.text(), "8125");
    // A rejected edit keeps the selection too.
    t.window.key_pressed(shift(Key::Home));
    t.window.text_committed("812x5");
    assert_eq!(t.window.selection(), Some((4, 0)));
}
#[test]
fn an_input_in_two_windows_has_two_carets() {
    let (mut t, value) = field("abc");
    let mut other = Test::of(&t.view, [400., 300.]);
    other.window.key_pressed(Key::Tab);
    other.window.key_pressed(Key::Home);
    t.window.key_pressed(Key::Left);
    other.window.text_committed("12");
    t.window.text_committed("x");
    assert_eq!(value.get(), "12abxc");
    assert_eq!(
        (t.text(), other.text()),
        ("12abxc 12abxc".into(), "12abxc 12abxc".into())
    );
    let carets = (t.window.selection(), other.window.selection());
    assert_eq!(carets, (Some((5, 5)), Some((2, 2))));
}

#[test]
fn random_edits_agree_with_a_simple_model() {
    struct Screens(Value<String>, Value<f32>, Value<bool>);
    impl View for Screens {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.when(
                |this| this.2.get(),
                |_, ui| {
                    ui.block().height(10.).background(Color::theme(1));
                },
            );
            ui.scroll().height(100.).show(|ui| {
                ui.text_input(&self.0).width(&self.1);
                ui.block().height(200.);
            });
        }
    }
    let letters = ["a", "b ", "é", "e\u{301}", "👩‍🚀", "你", ".", ""];
    for seed in 0..150 {
        let r = &mut Random(seed * 13 + 1);
        let (value, width) = (Value::new(String::new()), Value::new(90.));
        let shown = Value::new(false);
        let view = Entity::new(Screens(value.clone(), width.clone(), shown.clone()));
        let mut t = Test::of(&view, [300., 200.]);
        t.window.key_pressed(Key::Tab);
        // Everything as characters, with the anchor and the caret.
        let (mut text, mut anchor, mut at) = (Vec::<&str>::new(), 0, 0);
        for step in 0..80 {
            let (from, to) = (at.min(anchor), at.max(anchor));
            let what = r.below(12);
            let mut put = |new: &[&'static str], from, to| {
                text.splice(from..to, new.iter().copied());
                from + new.len()
            };
            match what {
                0..4 => {
                    let new = letters[r.below(7) as usize];
                    // Marks would join with the character before.
                    let parts: &[&str] = if new == "b " { &["b", " "] } else { &[new] };
                    let parts: Vec<_> = parts.to_vec();
                    t.window.text_committed(new);
                    at = put(&parts, from, to);
                    anchor = at;
                }
                4 | 5 => {
                    let key = if what == 4 {
                        Key::Backspace
                    } else {
                        Key::Delete
                    };
                    t.window.key_pressed(key);
                    let len = text.len();
                    let (from, to) = match (from == to, what) {
                        (false, _) => (from, to),
                        (_, 4) => (at.saturating_sub(1), at),
                        _ => (at, (at + 1).min(len)),
                    };
                    text.drain(from..to);
                    (at, anchor) = (from, from);
                }
                6..9 => {
                    let left = r.below(2) == 0;
                    let hold = r.below(2) == 0;
                    let key = if left { Key::Left } else { Key::Right };
                    t.window
                        .key_pressed(if hold { shift(key) } else { key.into() });
                    at = match (hold || from == to, left) {
                        (true, true) => at.saturating_sub(1),
                        (true, false) => (at + 1).min(text.len()),
                        (false, true) => from,
                        (false, false) => to,
                    };
                    if !hold {
                        anchor = at;
                    }
                }
                9 => width.set(20. + r.below(100) as f32),
                10 => shown.set(r.below(2) == 0),
                _ => t.window.rebuild(),
            }
            let bytes = |n: usize| text[..n].iter().map(|c| c.len()).sum::<usize>();
            assert_eq!(value.get(), text.concat(), "seed {seed}, step {step}");
            let expected = Some((bytes(anchor), bytes(at)));
            assert_eq!(t.window.selection(), expected, "seed {seed}, step {step}");
            if r.below(3) == 0 {
                t.frame();
                let [x, .., w] = [0, 2].map(|a| t.window.caret_rect().unwrap()[a]).to_vec()[..]
                else {
                    unreachable!()
                };
                let room = width.get() - 12.;
                assert!(x >= 5.9 && x <= 6. + room.max(0.) + 0.1 && w == 1.5, "{x}");
                let before = t.screen.shown();
                t.window.invalidate_scene();
                t.frame();
                assert_eq!(before, t.screen.shown(), "seed {seed}, step {step}");
            }
        }
    }
}
