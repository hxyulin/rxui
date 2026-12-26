//! The selected range of an input as a value.
use super::Test;
use crate::{Find, Key, KeyEvent, TestUi, Ui, Value, View};
use std::ops::Range;

#[derive(Default)]
struct Editor {
    text: Value<String>,
    range: Value<Range<usize>>,
    is_password: bool,
    /// Accepts only digits.
    is_strict: bool,
    twice: bool,
}
impl View for Editor {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            let mut input = ui
                .text_input(&self.text)
                .key("input")
                .selected_range(&self.range);
            if self.is_password {
                input = input.password();
            }
            if self.is_strict {
                input.on_propose(|this, text, _| {
                    if text.chars().all(|c| c.is_ascii_digit()) {
                        this.text.set(text);
                    }
                });
            }
            if self.twice {
                ui.text_area(&self.text)
                    .key("area")
                    .selected_range(&self.range);
            }
            ui.label(self.range.derive(|r| format!("{} to {}", r.start, r.end)));
        });
    }
}
fn shift(key: Key) -> KeyEvent {
    KeyEvent::from(key).with_shift()
}
fn start(editor: Editor) -> TestUi<Editor> {
    TestUi::new(editor, [300., 200.])
}
fn range<E: crate::render::text::TextEngine>(t: &TestUi<Editor, E>) -> Range<usize> {
    t.read(|v| v.range.get())
}

#[test]
fn the_user_and_the_application_change_the_same_range() {
    let mut t = start(Editor::default());
    t.key(Key::Tab);
    t.write("one two");
    assert!(t.has("7 to 7"));
    for _ in 0..3 {
        t.key(shift(Key::Left));
    }
    assert!(t.has("4 to 7"));
    // The end that moves stays the same after the value was written.
    t.key(shift(Key::Left));
    assert_eq!(range(&t), 3..7);
    t.read(|v| v.range.set(0..3));
    t.settle();
    t.write("1");
    assert_eq!(t.read(|v| v.text.get()), "1 two");
    assert!(t.has("1 to 1"));
    assert!(!t.window().needs_frame());
}
#[test]
fn a_range_counts_for_the_text_of_the_same_frame() {
    let mut t = start(Editor::default());
    t.key(Key::Tab);
    t.read(|v| {
        v.text.set("from:me é".into());
        v.range.set(5..7);
    });
    t.settle();
    assert_eq!(t.window().selection(), Some((5, 7)));
    // Also if a key comes before the next frame.
    t.read(|v| {
        v.text.set("to:you".into());
        v.range.set(3..6);
    });
    t.window().text_committed("me");
    t.settle();
    assert_eq!(t.read(|v| v.text.get()), "to:me");
    // Another text alone keeps the caret at its place.
    t.read(|v| v.text.set("and to:me".into()));
    t.settle();
    assert_eq!(range(&t), 9..9);
}
#[test]
fn a_wrong_range_moves_into_the_text() {
    let mut t = start(Editor {
        text: Value::new("aé".into()),
        range: Value::new(0..1),
        ..Editor::default()
    });
    assert_eq!(range(&t), 0..1);
    // `é` has two bytes. The second range is written backwards on purpose.
    #[expect(
        clippy::reversed_empty_ranges,
        reason = "an application can compute one"
    )]
    let cases = [(2..99, 1..3), (3..0, 3..3), (9..9, 3..3), (0..0, 0..0)];
    for (wanted, shown) in cases {
        t.read(|v| v.range.set(wanted));
        t.settle();
        assert_eq!(range(&t), shown);
        assert!(!t.window().needs_frame());
    }
}
#[test]
fn a_password_and_a_strict_input_have_ranges_too() {
    let mut t = start(Editor {
        is_password: true,
        ..Editor::default()
    });
    t.key(Key::Tab);
    t.write("éa");
    t.key(shift(Key::Left));
    assert_eq!(range(&t), 2..3);

    let mut t = start(Editor {
        is_strict: true,
        ..Editor::default()
    });
    t.key(Key::Tab);
    t.write("12");
    t.read(|v| v.range.set(0..1));
    t.settle();
    t.write("x");
    assert_eq!((t.read(|v| v.text.get()), range(&t)), ("12".into(), 0..1));
}
#[test]
fn two_inputs_with_one_range_agree() {
    let mut t = start(Editor {
        text: Value::new("one two".into()),
        twice: true,
        ..Editor::default()
    });
    t.click(Find::key("area"));
    t.key(Key::End);
    assert_eq!(range(&t), 7..7);
    t.click(Find::key("input"));
    t.read(|v| v.range.set(1..2));
    t.settle();
    assert_eq!(t.window().selection(), Some((1, 2)));
    t.click(Find::key("area"));
    t.key(Key::Home);
    t.key(shift(Key::Right));
    assert_eq!(range(&t), 0..1);
    assert!(!t.window().needs_frame());
}
#[test]
fn a_new_range_ends_a_composition() {
    let mut t = Test::new(Editor {
        text: Value::new("ab".into()),
        ..Editor::default()
    });
    t.window.key_pressed(Key::Tab);
    assert!(t.window.composition_changed("ni", 2));
    t.frame();
    t.view.peek(|v| v.range.set(1..2));
    t.frame();
    assert_eq!(t.window.selection(), Some((1, 2)));
    assert!(t.window.text_committed("x"));
    assert_eq!(t.view.peek(|v| v.text.get()), "ax");
}
