//! Undo and redo of inputs.
use super::{keys::shift, layout::Random};
use crate::{
    Entity, Key, KeyEvent, Modifiers, TestUi, Ui, Value, View, edit::OwnClipboard,
    history::EditKind,
};

struct Field {
    text: Value<String>,
    /// Refuses digits, and writes capitals as small letters.
    is_strict: bool,
    /// Commands that no input used.
    left: Value<u32>,
}
impl Field {
    fn new(text: &str) -> Self {
        Self {
            text: Value::new(text.to_owned()),
            is_strict: false,
            left: Value::new(0),
        }
    }
}
impl View for Field {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .on_key(|this, event, _| {
                if event.key == Key::Char('z') {
                    this.left.update(|n| *n += 1);
                }
            })
            .show(|ui| {
                let input = ui.text_input(&self.text);
                if self.is_strict {
                    input.on_propose(|this, value, _| {
                        if !value.contains(char::is_numeric) {
                            this.text.set(value.to_lowercase());
                        }
                    });
                }
                ui.button("other");
            });
    }
}
fn undo() -> KeyEvent {
    Key::Char('z').with_command()
}
fn redo() -> KeyEvent {
    let mut event = undo();
    event.modifiers.shift = true;
    event
}
fn field(view: Field) -> TestUi<Field> {
    let mut t = TestUi::new(view, [400., 300.]);
    t.key(Key::Tab);
    t
}
fn text(t: &TestUi<Field>) -> String {
    t.read(|this| this.text.get())
}

#[test]
fn typed_letters_are_one_step() {
    let mut t = field(Field::new(""));
    for c in "two words".chars() {
        t.window().text_committed(&c.to_string());
    }
    t.key(Key::Backspace);
    t.key(Key::Backspace);
    // A visit to another place starts a new step.
    t.key(Key::Left);
    t.key(Key::Right);
    t.key(Key::Backspace);
    for expected in ["two wor", "two words", "two ", "two", ""] {
        t.key(undo());
        assert_eq!(text(&t), expected);
    }
    for expected in ["two", "two ", "two words", "two wor", "two wo"] {
        t.key(redo());
        assert_eq!(text(&t), expected);
    }
    assert!(!t.window().key_pressed(redo()));
    if !cfg!(target_os = "macos") {
        t.key(undo());
        t.key(Key::Char('y').with_command());
        assert_eq!(text(&t), "two wo");
    }
}
#[test]
fn without_a_step_the_key_goes_on() {
    let mut t = field(Field::new("a"));
    t.key(undo());
    t.write("b");
    t.key(undo());
    assert_eq!(t.read(|this| this.left.get()), 1);
    t.key(undo());
    t.click("other");
    t.key(undo());
    assert_eq!(
        t.read(|this| (this.left.get(), this.text.get())),
        (3, "a".into())
    );
}
#[test]
fn another_text_of_the_application_ends_the_steps() {
    let mut t = field(Field::new(""));
    t.write("abc");
    t.update(|this, _| this.text.set("other".into()));
    assert!(!t.window().key_pressed(undo()));
    t.write("d");
    t.key(undo());
    assert_eq!(text(&t), "other");
}
#[test]
fn an_application_that_changes_edits_keeps_the_steps_right() {
    let mut view = Field::new("");
    view.is_strict = true;
    let mut t = field(view);
    for new in ["A", "b", "1", "C", " ", "D"] {
        t.window().text_committed(new);
    }
    assert_eq!(text(&t), "abc d");
    for expected in ["abc ", "abc", ""] {
        t.key(undo());
        assert_eq!(text(&t), expected);
    }
    t.key(redo());
    assert_eq!(text(&t), "abc");
}

/// The simplest undo: copies of the whole text.
#[derive(Clone, Debug, PartialEq)]
struct State {
    text: String,
    anchor: usize,
    caret: usize,
}
#[test]
fn random_steps_agree_with_copies_of_the_text() {
    let letters = [
        "a",
        "b",
        "é",
        "👩‍🚀",
        "你",
        "ש",
        "ل",
        " ",
        "two w",
        "\u{5d0}\u{5d1} x",
    ];
    for seed in 0..300 {
        let r = &mut Random(seed * 31 + 7);
        let value = Value::new(String::from("start ש"));
        let mut view = Field::new("");
        view.text = value.clone();
        let mut t = TestUi::of(&Entity::new(view), [400., 300.]);
        crate::embed::set_clipboard(OwnClipboard::default());
        t.key(Key::Tab);
        let (mut undos, mut redos) = (Vec::<State>::new(), Vec::<State>::new());
        let mut last: Option<(EditKind, State)> = None;
        for step in 0..60 {
            let now = |t: &mut TestUi<Field>| {
                let (anchor, caret) = t.window().selection().unwrap();
                State {
                    text: value.get(),
                    anchor,
                    caret,
                }
            };
            let before = now(&mut t);
            let kind = match r.below(10) {
                0..4 => {
                    let new = letters[r.below(letters.len() as u32) as usize];
                    t.window().text_committed(new);
                    match !new.contains(' ') {
                        true => EditKind::Typing,
                        false => EditKind::Separate,
                    }
                }
                4 => {
                    t.window().key_pressed(Key::Backspace);
                    match before.anchor == before.caret {
                        true => EditKind::Backspace,
                        false => EditKind::Separate,
                    }
                }
                5 => {
                    t.window().key_pressed(Key::Delete);
                    match before.anchor == before.caret {
                        true => EditKind::Delete,
                        false => EditKind::Separate,
                    }
                }
                6 => {
                    let key = [Key::Left, Key::Right, Key::Home][r.below(3) as usize];
                    let is_held = r.below(2) == 0;
                    t.window()
                        .key_pressed(if is_held { shift(key) } else { key.into() });
                    last = None;
                    continue;
                }
                n => {
                    let is_redo = n == 7;
                    let (from, to) = match is_redo {
                        true => (&mut redos, &mut undos),
                        false => (&mut undos, &mut redos),
                    };
                    let event = if is_redo { redo() } else { undo() };
                    let did = t.window().key_pressed(event);
                    let expected = from.pop();
                    assert_eq!(did, expected.is_some(), "seed {seed}, step {step}");
                    if let Some(expected) = expected {
                        to.push(before);
                        assert_eq!(now(&mut t), expected, "seed {seed}, step {step}");
                        last = None;
                    }
                    continue;
                }
            };
            let after = now(&mut t);
            if after.text == before.text {
                continue;
            }
            redos.clear();
            let joins = kind != EditKind::Separate && last == Some((kind, before.clone()));
            if !joins {
                undos.push(before);
            }
            last = (kind != EditKind::Separate).then_some((kind, after));
        }
    }
}
#[test]
fn modifiers_of_other_commands_do_nothing() {
    let mut t = field(Field::new("a"));
    let event = KeyEvent {
        modifiers: Modifiers {
            alt: true,
            ..Modifiers::default()
        },
        ..Key::Char('z').into()
    };
    t.window().key_pressed(event);
    assert_eq!(text(&t), "a");
}
/// Two inputs with one value, and a program that writes it.
#[test]
fn undo_never_writes_over_the_work_of_another_input() {
    struct Twins(Value<String>);
    impl View for Twins {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.text_input(&self.0).key(1);
            ui.text_input(&self.0).key(2);
        }
    }
    let value = Value::new(String::new());
    let mut t = TestUi::new(Twins(value.clone()), [400., 300.]);
    let mut other = TestUi::new(Twins(value.clone()), [400., 300.]);
    t.click(crate::Find::key(1));
    t.write("first");
    t.click(crate::Find::key(2));
    t.write(" second");
    t.click(crate::Find::key(1));
    assert!(!t.window().key_pressed(undo()));
    assert_eq!(value.get(), "first second");
    // The key comes before a frame has shown what the program or another window wrote.
    t.write("!");
    other.click(crate::Find::key(1));
    other.window().text_committed("?");
    let expected = value.get();
    assert!(!t.window().key_pressed(undo()));
    assert!(!t.window().key_pressed(redo()));
    assert_eq!(value.get(), expected);
}
#[test]
fn cut_deletes_only_what_the_clipboard_took() {
    struct Full(bool);
    impl crate::edit::Clipboard for Full {
        fn read(&mut self) -> Option<String> {
            None
        }
        fn write(&mut self, _: &str) -> bool {
            self.0
        }
    }
    let mut t = field(Field::new("important"));
    for is_accepted in [false, true] {
        crate::embed::set_clipboard(Full(is_accepted));
        t.key(Key::Char('a').with_command());
        t.key(Key::Char('x').with_command());
        assert_eq!(text(&t), if is_accepted { "" } else { "important" });
    }
}

#[test]
fn a_late_cut_needs_success_and_the_original_selection() {
    use std::{cell::RefCell, io, rc::Rc};
    type Done = Box<dyn FnOnce(io::Result<()>)>;
    #[derive(Clone, Default)]
    struct Late(Rc<RefCell<Vec<Done>>>);
    impl crate::edit::Clipboard for Late {
        fn read(&mut self) -> Option<String> {
            None
        }
        fn write(&mut self, _: &str) -> bool {
            panic!("cut needs confirmation")
        }
        fn write_with_result(&mut self, text: &str, done: Done) {
            assert_eq!(text, "α+β");
            self.0.borrow_mut().push(done);
        }
    }
    let mut t = field(Field::new("α+β"));
    let late = Late::default();
    crate::embed::set_clipboard(late.clone());
    let cut = |t: &mut TestUi<Field>| {
        t.key(Key::Char('a').with_command());
        t.key(Key::Char('x').with_command());
        assert_eq!(text(t), "α+β");
        late.0.borrow_mut().pop().unwrap()
    };
    cut(&mut t)(Err(io::Error::other("refused")));
    t.settle();
    assert_eq!(text(&t), "α+β");
    let done = cut(&mut t);
    t.key(Key::Left);
    t.key(Key::Char('a').with_command());
    done(Ok(()));
    t.settle();
    assert_eq!(text(&t), "α+β");
    let first = cut(&mut t);
    let second = cut(&mut t);
    first(Ok(()));
    t.settle();
    assert_eq!(text(&t), "α+β");
    second(Ok(()));
    assert!(t.window().needs_frame());
    t.settle();
    assert_eq!(text(&t), "");
    t.key(undo());
    assert_eq!(text(&t), "α+β");
    let done = cut(&mut t);
    t.read(|f| f.text.set("new".into()));
    done(Ok(()));
    t.settle();
    assert_eq!(text(&t), "new");
}
