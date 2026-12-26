use super::*;
use crate::sample;

fn open(text: &str) -> TestUi<Editor> {
    let mut t = TestUi::new(Editor::new(text.into()), [600., 400.]);
    t.click_at([500., 300.]);
    t
}
fn text(t: &TestUi<Editor>) -> String {
    t.read(|e| e.document.with(|d| d.text.clone()))
}
fn ends(t: &TestUi<Editor>) -> [usize; 2] {
    t.read(|e| e.ends.get())
}

#[test]
fn lines_follow_each_change() {
    let mut document = Document::new("one\ntwo\n\nend".into());
    for (range, new) in [
        (3..4, ""),
        (0..0, "a\nb\n"),
        (2..9, "x\n\ny"),
        (0..0, "\n"),
        (1..3, ""),
        (4..4, "ä\n"),
    ] {
        document.replace(range, new);
        let fresh = Document::new(document.text.clone());
        assert_eq!(document.starts, fresh.starts, "{:?}", document.text);
    }
}
#[test]
fn it_edits_far_below_and_takes_that_back() {
    let mut t = open(&sample(100_000));
    let all = text(&t);
    t.key(Key::End.with_command());
    t.frame();
    assert_eq!(ends(&t), [all.len(); 2]);
    // The last line is visible, and the system knows its caret.
    let caret = t.window().caret_rect().unwrap();
    assert!(caret[1] > 300. && caret[1] + caret[3] <= 400., "{caret:?}");
    t.write("\nlet é = 1;");
    assert!(text(&t).ends_with("\nlet é = 1;"));
    t.compose("ni");
    // Two bytes are not in the document yet.
    let caret = text(&t).len() + 2;
    assert_eq!(t.selected_range(), Some(caret..caret));
    assert_eq!(t.text_in(caret - 4..caret).as_deref(), Some("1;ni"));
    t.commit("你");
    assert!(text(&t).ends_with("1;你"));
    for _ in 0..12 {
        t.key(Key::Char('z').with_command());
    }
    assert_eq!(text(&t), all);
    t.key(Key::Char('z').with_command().with_shift());
    assert_eq!(text(&t), all + "\n");
}
#[test]
fn keys_move_and_select() {
    let mut t = open("let a = 1;\nlong\n");
    t.key(Key::Home.with_command());
    t.key(Key::End);
    t.key(Key::Down.with_shift());
    assert_eq!(ends(&t), [10, 15]);
    t.key(Key::Char('c').with_command());
    assert_eq!(t.clipboard().as_deref(), Some("\nlong"));
    t.key(Key::Right);
    t.key(Key::Char('v').with_command());
    t.settle();
    assert_eq!(text(&t), "let a = 1;\nlong\nlong\n");
    t.key(Key::Char('a').with_command());
    t.write("x");
    t.key(Key::Tab);
    t.key(Key::Enter);
    t.key(Key::Backspace);
    assert_eq!(text(&t), "x    ");
}
#[test]
fn a_drag_below_the_view_scrolls_and_selects() {
    let mut t = open(&sample(1000));
    let window = t.window();
    window.pointer_moved([100., 9.]);
    window.pointer_pressed(PointerButton::Primary);
    window.pointer_moved([110., 440.]);
    t.frame();
    for _ in 0..50 {
        t.advance(Duration::from_millis(16));
        t.frame();
    }
    let [anchor, caret] = ends(&t);
    let line = t.read(|e| e.document.with(|d| d.line_at(caret)));
    assert!(anchor < 60 && line > 40, "{anchor} {line}");
    t.window().pointer_released(PointerButton::Primary);
    t.advance(Duration::from_millis(50));
    let offset = t.read(|e| e.place.offset());
    t.advance(Duration::from_millis(500));
    assert_eq!(t.read(|e| e.place.offset()), offset);
}
#[test]
fn a_screen_reader_gets_the_visible_lines() {
    let t = open("let a = 1;\nb\n");
    let area = t.find(Role::TextArea);
    assert!(area.has_focus && area.name == "Code");
    assert_eq!(t.selected_range(), Some(13..13));
}
#[test]
fn a_finished_letter_loses_the_line_below_it() {
    let mut t = open("let a = 1;");
    t.write("b");
    let plain = t.picture(1.);
    t.key(Key::Backspace);
    t.compose("b");
    let composed = t.picture(1.);
    t.commit("b");
    let after = t.picture(1.);
    assert!(composed.pixels != plain.pixels && after.pixels == plain.pixels);
}
