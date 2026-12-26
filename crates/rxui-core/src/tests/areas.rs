//! Text in several lines, and passwords.
use super::{keys::shift, layout::Random};
use crate::{
    Entity, Key, KeyEvent, Modifiers, PointerButton, Role, TestUi, Ui, Value, View,
    edit::OwnClipboard,
};
use std::time::Duration;

/// A character is 7 wide and a line 20 high. The first line starts at 8, 6 in the window.
struct Note {
    text: Value<String>,
    sent: Value<u32>,
    most: u32,
    is_chat: bool,
    submits: bool,
}
impl Note {
    fn new(text: &str) -> Self {
        Self {
            text: Value::new(text.to_owned()),
            sent: Value::new(0),
            most: 6,
            is_chat: false,
            submits: true,
        }
    }
}
impl View for Note {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(2.).show(|ui| {
            // Room for ten characters.
            let mut area = (ui.text_area(&self.text))
                .width(82.)
                .min_lines(2)
                .max_lines(self.most)
                .placeholder("Note");
            if self.submits {
                area = area.on_submit(|this, _| this.sent.update(|n| *n += 1));
            }
            if self.is_chat {
                area = area.submit_with_enter();
            }
            area.key("area");
            ui.button("next");
        });
    }
}
fn note(view: Note) -> TestUi<Note> {
    let mut t = TestUi::new(view, [400., 300.]);
    t.key(Key::Tab);
    t
}
fn at(t: &mut TestUi<Note>) -> (usize, usize) {
    t.window().selection().unwrap()
}
fn caret(t: &mut TestUi<Note>) -> [f32; 2] {
    let [x, y, ..] = t.window().caret_rect().unwrap();
    [(x - 8.) / 7., (y - 7.) / 20.]
}
fn go(t: &mut TestUi<Note>, at: usize) {
    let e = t.window().focused().unwrap();
    t.window().go_to(e, at, at);
    t.settle();
}
fn height(t: &TestUi<Note>) -> f32 {
    t.find(Find::key("area")).rect[3] - 8.
}
use crate::Find;
fn text(t: &TestUi<Note>) -> String {
    t.read(|this| this.text.get())
}
/// The key that goes by words, or to the ends of lines with Command on a Mac.
fn held(key: Key, meta: bool) -> KeyEvent {
    let mac = cfg!(target_os = "macos");
    KeyEvent {
        modifiers: Modifiers {
            meta: mac && meta,
            alt: mac && !meta,
            control: !mac,
            ..Modifiers::default()
        },
        ..key.into()
    }
}

#[test]
fn an_area_grows_with_its_text_and_then_scrolls() {
    let mut t = note(Note::new(""));
    assert_eq!(height(&t), 40.);
    t.write("one");
    t.key(Key::Enter);
    t.key(Key::Enter);
    t.write("two");
    assert_eq!(text(&t), "one\n\ntwo");
    assert_eq!((height(&t), caret(&mut t)), (60., [3., 2.]));
    // The third line wraps.
    t.write(" and some more");
    assert_eq!((height(&t), caret(&mut t)), (80., [7., 3.]));
    t.update(|this, _| this.text.set("a\nb\nc\nd\ne\nf\ng\nh".into()));
    assert_eq!(height(&t), 120.);
    // The caret is at the end, so it is in the last visible line.
    assert_eq!(caret(&mut t), [1., 5.]);
    t.key(shift(Key::Up));
    assert_eq!(caret(&mut t), [1., 4.]);
    t.key(Key::PageUp);
    assert_eq!(caret(&mut t), [1., 0.]);
    // A text that becomes shorter needs no scrolling.
    t.update(|this, _| this.text.set("a".into()));
    assert_eq!((height(&t), caret(&mut t)), (40., [1., 0.]));
    assert!(!t.window().needs_frame());
}
#[test]
fn a_composed_text_can_need_another_line() {
    let mut t = note(Note::new("0123456\n8"));
    go(&mut t, 0);
    t.window().composition_changed("composing", 9);
    t.settle();
    assert_eq!(height(&t), 60.);
    t.window().composition_changed("", 0);
    t.settle();
    assert_eq!((height(&t), text(&t)), (40., "0123456\n8".into()));
}
#[test]
fn up_and_down_keep_the_column() {
    let mut t = note(Note::new("long line\nab\n\nanother"));
    t.key(Key::Up);
    assert_eq!(caret(&mut t), [0., 2.]);
    t.key(Key::Up);
    assert_eq!(caret(&mut t), [2., 1.]);
    t.key(Key::Up);
    assert_eq!(caret(&mut t), [7., 0.]);
    t.key(Key::Up);
    assert_eq!(at(&mut t), (0, 0));
    for _ in 0..3 {
        t.key(Key::Down);
    }
    assert_eq!(caret(&mut t), [7., 3.]);
    t.key(Key::Down);
    assert_eq!(caret(&mut t), [7., 3.]);
    // Another movement ends it.
    t.key(Key::Left);
    t.key(Key::Up);
    t.key(Key::Up);
    assert_eq!(caret(&mut t), [2., 1.]);
}
#[test]
fn the_caret_can_be_at_both_sides_of_a_wrap() {
    let mut t = note(Note::new("0123456789abcdef\nx"));
    go(&mut t, 0);
    t.click_at([8. + 9.9 * 7., 10.]);
    assert_eq!((at(&mut t), caret(&mut t)), ((10, 10), [10., 0.]));
    let start = held(Key::Left, true);
    let end = held(Key::Right, true);
    let (start, end) = match cfg!(target_os = "macos") {
        true => (start, end),
        false => (Key::Home.into(), Key::End.into()),
    };
    t.key(start);
    assert_eq!(at(&mut t), (0, 0));
    t.key(end);
    assert_eq!(caret(&mut t), [10., 0.]);
    // From there, the next character is in the next line.
    t.key(Key::Right);
    assert_eq!((at(&mut t), caret(&mut t)), ((11, 11), [1., 1.]));
    t.key(Key::Left);
    assert_eq!((at(&mut t), caret(&mut t)), ((10, 10), [0., 1.]));
    t.key(end);
    assert_eq!((at(&mut t), caret(&mut t)), ((16, 16), [6., 1.]));
    // The ends of everything.
    let (first, last) = match cfg!(target_os = "macos") {
        true => (held(Key::Up, true), held(Key::Down, true)),
        false => (held(Key::Home, true), held(Key::End, true)),
    };
    t.key(last);
    assert_eq!(at(&mut t), (18, 18));
    t.key(first);
    assert_eq!(at(&mut t), (0, 0));
}
#[test]
fn words_and_deletions_cross_lines() {
    let mut t = note(Note::new("one two\nthree"));
    for expected in [8, 4, 0, 0] {
        t.key(held(Key::Left, false));
        assert_eq!(at(&mut t).1, expected);
    }
    for expected in [3, 7, 13] {
        t.key(held(Key::Right, false));
        assert_eq!(at(&mut t).1, expected);
    }
}
#[test]
fn the_pointer_selects_words_paragraphs_and_lines() {
    let mut t = note(Note::new("one two\nthree\nfour"));
    let press = |t: &mut TestUi<Note>, at: [f32; 2]| {
        t.window().pointer_moved(at);
        t.window().pointer_pressed(PointerButton::Primary);
    };
    let area = t.find(Find::key("area")).rect;
    let place =
        |column: f32, line: f32| [area[0] + 6. + column * 7., area[1] + 4. + line * 20. + 9.];
    t.advance(Duration::from_secs(2));
    t.click_at(place(5.2, 0.));
    assert_eq!(at(&mut t), (5, 5));
    t.advance(Duration::from_millis(100));
    press(&mut t, place(5.2, 0.));
    assert_eq!(at(&mut t), (4, 7));
    // Dragging adds whole words, in both directions.
    t.window().pointer_moved(place(2., 1.));
    assert_eq!(at(&mut t), (4, 13));
    t.window().pointer_moved(place(1., 0.));
    assert_eq!(at(&mut t), (7, 0));
    t.window().pointer_released(PointerButton::Primary);
    t.settle();
    t.advance(Duration::from_millis(100));
    press(&mut t, place(1., 0.));
    t.window().pointer_released(PointerButton::Primary);
    t.advance(Duration::from_secs(2));
    // Three presses select everything up to the next line.
    for _ in 0..3 {
        t.advance(Duration::from_millis(50));
        press(&mut t, place(1., 1.));
        t.window().pointer_released(PointerButton::Primary);
    }
    assert_eq!(at(&mut t), (8, 14));
    t.key(Key::Char('c').with_command());
    t.key(Key::Delete);
    assert_eq!(text(&t), "one two\nfour");
    t.key(Key::Char('v').with_command());
    assert_eq!(text(&t), "one two\nthree\nfour");
    // Shift keeps the other end.
    t.advance(Duration::from_secs(2));
    t.click_at(place(2., 0.));
    t.advance(Duration::from_secs(2));
    t.window().set_modifiers(shift(Key::Tab).modifiers);
    t.click_at(place(2., 2.));
    assert_eq!(at(&mut t), (2, 16));
}
#[test]
fn enter_breaks_or_submits() {
    let command = Key::Enter.with_command();
    let mut t = note(Note::new("a"));
    t.key(Key::Enter);
    t.key(shift(Key::Enter));
    assert_eq!((text(&t).as_str(), t.read(|n| n.sent.get())), ("a\n\n", 0));
    t.key(command);
    assert_eq!((text(&t).as_str(), t.read(|n| n.sent.get())), ("a\n\n", 1));
    let mut chat = Note::new("a");
    chat.is_chat = true;
    let mut t = note(chat);
    t.key(Key::Enter);
    t.key(shift(Key::Enter));
    t.key(command);
    assert_eq!((text(&t).as_str(), t.read(|n| n.sent.get())), ("a\n", 2));
    // Without a listener, Enter still writes, and Command with Enter is free for others.
    let mut plain = Note::new("a");
    (plain.is_chat, plain.submits) = (true, false);
    let mut t = note(plain);
    t.key(Key::Enter);
    assert!(!t.window().key_pressed(command));
    assert_eq!(text(&t), "a\n");
    // Tab is no text.
    t.key(Key::Tab);
    assert_eq!(t.focused().unwrap().text, "next");
}
#[test]
fn the_wheel_scrolls_an_area_without_its_caret() {
    let mut view = Note::new(&(0..100).map(|n| format!("{n}\n")).collect::<String>());
    view.most = 4;
    let mut t = note(view);
    let area = Find::key("area");
    assert!(t.scroll(area.clone(), [0., -100.]));
    let before = caret(&mut t)[1];
    assert!(before > 4., "{before}");
    // It stays away from the caret until the user types.
    t.frame();
    assert_eq!(caret(&mut t)[1], before);
    t.write("x");
    assert_eq!(caret(&mut t)[1], 3.);
    // Small steps only move the space.
    t.scroll(area.clone(), [0., -30.]);
    t.window().pointer_moved([30., 30.]);
    t.window().wheel([0., -5.]);
    let frame = t.frame();
    assert_eq!((frame.laid_out, frame.texts), (0, 0));
    // At its end, the wheel goes on to what is around it.
    t.scroll(area.clone(), [0., 9000.]);
    assert!(!t.scroll(area, [0., 10.]));
}
#[test]
fn a_password_shows_dots_and_keeps_its_secret() {
    struct Login(Value<String>);
    impl View for Login {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.text_input(&self.0).password().width(200.);
        }
    }
    let secret = Value::new("two words".to_owned());
    let mut t = TestUi::new(Login(secret.clone()), [400., 300.]);
    crate::embed::set_clipboard(OwnClipboard::default());
    t.key(Key::Tab);
    assert_eq!(t.texts(), ["•••••••••"]);
    assert_eq!(t.find(Role::PasswordInput).text, "•••••••••");
    t.key(held(Key::Left, false));
    assert_eq!(t.window().selection(), Some((0, 0)));
    t.write("é👩‍🚀");
    assert_eq!(secret.get(), "é👩‍🚀two words");
    assert_eq!(t.texts(), ["•••••••••••"]);
    let x = t.window().caret_rect().unwrap()[0];
    t.key(Key::Left);
    assert_eq!(t.window().caret_rect().unwrap()[0], x - 7.);
    assert_eq!(t.window().selection().unwrap().1, "é".len());
    // Copying and cutting do nothing, and pasting works.
    t.key(Key::Char('a').with_command());
    for c in ['c', 'x'] {
        assert!(t.key(Key::Char(c).with_command()));
    }
    t.key(Key::Char('v').with_command());
    assert_eq!(secret.get(), "");
    t.key(Key::Char('z').with_command());
    assert_eq!(secret.get(), "é👩‍🚀two words");
    assert!(!t.window().composition_changed("n", 1));
    t.double_click(Role::PasswordInput);
    let all = secret.with(String::len);
    assert_eq!(t.window().selection(), Some((0, all)));
}
#[test]
fn random_edits_of_lines_agree_with_a_simple_model() {
    // The text engine of the tests breaks lines inside of characters with several parts.
    let letters = [
        "a",
        "bc",
        "é",
        "🚀",
        "你",
        "ש",
        " ",
        "\n",
        "x\ny\n",
        "0123456789abc",
    ];
    for seed in 0..150 {
        let r = &mut Random(seed * 17 + 3);
        let view = Note::new("start\nline");
        let value = view.text.clone();
        let mut t = TestUi::of(&Entity::new(view), [400., 300.]);
        crate::embed::set_clipboard(OwnClipboard::default());
        t.key(Key::Tab);
        for step in 0..60 {
            let what = r.below(12);
            let (anchor, caret) = t.window().selection().unwrap();
            let (from, to) = (anchor.min(caret), anchor.max(caret));
            let mut expected = value.get();
            match what {
                0..5 => {
                    let new = letters[r.below(letters.len() as u32) as usize];
                    t.window().text_committed(new);
                    expected.replace_range(from..to, new);
                }
                5 => {
                    t.window().key_pressed(Key::Backspace);
                    if from != to {
                        expected.replace_range(from..to, "");
                    }
                }
                6..10 => {
                    let keys = [
                        Key::Left,
                        Key::Right,
                        Key::Up,
                        Key::Down,
                        Key::PageUp,
                        Key::PageDown,
                        Key::Home,
                        Key::End,
                    ];
                    let key = keys[r.below(8) as usize];
                    let is_held = r.below(2) == 0;
                    t.window()
                        .key_pressed(if is_held { shift(key) } else { key.into() });
                    let new = t.window().selection().unwrap();
                    assert_eq!(new.0, if is_held { anchor } else { new.1 });
                }
                10 => {
                    t.window().key_pressed(Key::Char('z').with_command());
                    expected = value.get();
                }
                _ => {
                    let place = [r.below(100) as f32, r.below(130) as f32];
                    t.window().pointer_moved(place);
                    t.window().pointer_pressed(PointerButton::Primary);
                    t.window().pointer_released(PointerButton::Primary);
                    t.key(Key::Escape);
                    while t.focused().is_none_or(|e| e.role != Role::TextArea) {
                        t.key(Key::Tab);
                    }
                }
            }
            if what != 5 || from != to {
                assert_eq!(value.get(), expected, "seed {seed}, step {step}");
            }
            let (anchor, caret) = t.window().selection().unwrap();
            for end in [anchor, caret] {
                assert!(value.with(|text| text.is_char_boundary(end)));
            }
            if r.below(3) > 0 {
                continue;
            }
            t.settle();
            // The caret is in the view, and at the place that a new window finds.
            let lines = value.with(|text| {
                let count = |p: &str| p.chars().count().div_ceil(10).max(1);
                text.split('\n').map(count).sum::<usize>()
            });
            let shown = lines.clamp(2, 6) as f32 * 20.;
            assert_eq!(height(&t), shown, "seed {seed}, step {step}");
            if t.window().selection().is_some() {
                let [x, y, _, h] = t.window().caret_rect().unwrap();
                assert!((7.9..=78.1).contains(&x), "{x}, seed {seed}, step {step}");
                assert!(
                    y >= 6. && y + h <= 6. + shown,
                    "{y}, seed {seed}, step {step}"
                );
            }
        }
    }
}

#[test]
fn an_input_that_never_accepts_warns_once() {
    struct Silent(Value<String>, u32);
    impl View for Silent {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.text_input(&self.0).on_propose(|this, _, _| this.1 += 1);
        }
    }
    let mut t = TestUi::new(Silent(Value::default(), 0), [400., 300.]);
    t.key(Key::Tab);
    t.write("ab");
    assert!(t.warnings().is_empty());
    t.write("cde");
    assert_eq!((t.read(|this| this.1), t.warnings().len()), (5, 1));
    assert!(t.warnings()[0].message.contains("`on_propose`"));
}

#[test]
fn a_page_scrolls_to_the_caret_of_a_long_area() {
    struct Page(Value<String>);
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.scroll().height(100.).show(|ui| {
                ui.text_area(&self.0).width(200.);
                ui.block().height(100.);
            });
        }
    }
    let text = Value::new("line\n".repeat(30));
    let mut t = TestUi::new(Page(text), [400., 300.]);
    let y = |t: &mut TestUi<Page>| t.window().caret_rect().unwrap()[1];
    t.click_at([10., 10.]);
    for _ in 0..12 {
        t.key(Key::Down);
    }
    assert_eq!(y(&mut t), 81.);
    // The page can leave the caret, until the user types.
    t.scroll(Role::TextArea, [0., -200.]);
    t.settle();
    assert!(y(&mut t) > 100.);
    t.write("x");
    assert_eq!(y(&mut t), 81.);
}

#[test]
fn a_key_in_a_long_text_writes_only_the_view() {
    let mut view = Note::new(&"some text\n".repeat(300));
    view.most = 10;
    let mut t = note(view);
    go(&mut t, 0);
    assert!(t.window().text_committed("x"));
    t.frame();
    let mut window = t.window();
    // Unused room is all zeros.
    let written = window.scene().data.iter().filter(|i| i.space_kind != 0);
    let written = written.count();
    // Ten lines of eight letters, and little else.
    assert!((80..100).contains(&written), "{written}");
}
