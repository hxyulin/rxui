//! Typed text for an element that keeps its text itself.
#[cfg(feature = "accessibility")]
use super::{
    Test,
    access::{Reader, id},
};
use crate::{
    Canvas, Command, Cx, Key, KeyEvent, Movable, PointerButton, PointerEvent, Role, TestUi,
    TextContext, TextEvent, TextStyle, Ui, Value, View, WindowId, theme,
};
#[cfg(feature = "accessibility")]
use accesskit::{Action, ActionData, ActionRequest, TextPosition, TextSelection, TreeId};
use std::{cell::Cell, ops::Range, rc::Rc};

/// A small editor. A character is 5 wide, and a line 13 high.
#[derive(Default)]
struct Editor {
    text: Value<String>,
    /// Anchor and caret.
    ends: Value<[usize; 2]>,
    composed: Value<(String, Range<usize>)>,
    is_off: Value<bool>,
    seen: Value<Vec<String>>,
    asked: Rc<Cell<u32>>,
    other: Value<String>,
    offscreen: bool,
    virtualized: bool,
    blink: Value<bool>,
    snapshots: Rc<Cell<u32>>,
}
impl Editor {
    fn new(text: &str, ends: [usize; 2]) -> Self {
        Self {
            text: Value::new(text.to_owned()),
            ends: Value::new(ends),
            ..Self::default()
        }
    }
    fn draw(&self, c: &mut Canvas<'_>) {
        if self.blink.get() {
            c.fill_rect([1., 1., 1., 10.], 0., theme::TEXT);
        }
        let (text, composed) = (self.text.get(), self.composed.get());
        let mut start = 0;
        for (n, line) in text.split('\n').enumerate() {
            let end = start + line.len();
            if self.virtualized && n != 1 {
                start = end + 1;
                continue;
            }
            let style = TextStyle::new(10., theme::TEXT);
            let laid = c.lay_out(style, |out| {
                let (new, range) = &composed;
                if new.is_empty() || !(start..=end).contains(&range.start) {
                    return out.push(line);
                }
                out.push(&text[start..range.start])?;
                out.underline().push(new)?;
                out.push(&text[range.end..end])
            });
            let top = (n as f32 - f32::from(self.offscreen)) * 13.;
            if self.offscreen && n != 1 {
                c.offscreen_line([0., top], &laid, start);
            } else {
                c.document_line([0., top], &laid, start);
            }
            start = end + 1;
        }
    }
    fn edit(&mut self, event: &TextEvent, _: &mut Cx<'_, Self>) {
        self.seen.update(|all| all.push(format!("{event:?}")));
        match event.clone() {
            TextEvent::Insert { text, range } => {
                self.composed.set_default();
                let caret = range.start + text.len();
                self.text.update(|all| all.replace_range(range, &text));
                self.ends.set([caret; 2]);
            }
            TextEvent::Compose { text, range, .. } => self.composed.set((text, range)),
            TextEvent::Select { anchor, caret } => self.ends.set([anchor, caret]),
        }
    }
    fn context(&self, context: &mut TextContext) {
        self.asked.set(self.asked.get() + 1);
        let (text, [anchor, caret]) = (self.text.get(), self.ends.get());
        let start = text[..caret].rfind('\n').map_or(0, |at| at + 1);
        let end = text[caret..].find('\n').map_or(text.len(), |at| caret + at);
        context.text(start, &text[start..end]).select(anchor, caret);
    }
    fn press(&mut self, event: &PointerEvent, _: &mut Cx<'_, Self>) {
        let at = event.text.unwrap();
        self.ends.set([at, at]);
    }
    fn key(&mut self, event: &KeyEvent, cx: &mut Cx<'_, Self>) {
        self.seen.update(|all| all.push(event.to_string()));
        if self.is_off.get() {
            cx.prevent_default();
        }
    }
}
trait Reset {
    fn set_default(&self);
}
impl Reset for Value<(String, Range<usize>)> {
    fn set_default(&self) {
        self.set((String::new(), 0..0));
    }
}
impl View for Editor {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let canvas = ui.canvas(Self::draw).on_text(Self::edit);
        let canvas = if self.virtualized {
            canvas.accessibility_document(|this| {
                this.snapshots.set(this.snapshots.get() + 1);
                this.text.get()
            })
        } else {
            canvas
        };
        canvas
            .text_context(Self::context)
            .accepts_text(|this| !this.is_off.get())
            .on_pointer_down(Self::press)
            .on_key(Self::key)
            .accessibility_label("Code")
            .width(200.)
            .height(100.);
        ui.text_input(&self.other).width(100.);
    }
}
fn open(text: &str, ends: [usize; 2]) -> TestUi<Editor> {
    let mut t = TestUi::new(Editor::new(text, ends), [300., 200.]);
    t.key(Key::Tab);
    assert!(t.find(Role::TextArea).has_focus);
    seen(&t);
    t
}
fn seen(t: &TestUi<Editor>) -> Vec<String> {
    t.read(|e| {
        let seen = e.seen.get();
        e.seen.set(Vec::new());
        seen
    })
}
fn text(t: &TestUi<Editor>) -> String {
    t.read(|e| e.text.get())
}

#[test]
fn letters_come_after_their_keys_and_replace_the_selection() {
    let mut t = open("one\ntwo", [4, 7]);
    t.write("aB");
    assert_eq!(text(&t), "one\naB");
    let seen = seen(&t);
    assert_eq!(seen[1], r#"Insert { text: "a", range: 4..7 }"#);
    assert_eq!(seen[3], r#"Insert { text: "B", range: 5..5 }"#);
    assert_eq!(seen.len(), 4, "{seen:?}");
}
#[test]
fn a_composition_hides_the_selection_until_its_result() {
    let mut t = open("one two", [4, 7]);
    t.compose("ni");
    assert_eq!(text(&t), "one two");
    assert_eq!(t.selected_range(), Some(6..6));
    assert_eq!(t.text_in(0..6).as_deref(), Some("one ni"));
    // The letters of the line and what is composed are 5 wide.
    assert_eq!(t.text_rect(4..6), Some([20., 0., 10., 13.]));
    seen(&t);
    // Its keys are not for the editor.
    assert!(t.key(Key::Enter) && t.key(Key::Left));
    assert_eq!(seen(&t), [""; 0]);
    t.compose("你");
    t.commit("你好");
    assert_eq!(text(&t), "one 你好");
    assert_eq!(t.selected_range(), Some(10..10));
    let events = seen(&t);
    assert_eq!(events[1], r#"Insert { text: "你好", range: 4..7 }"#);
    // An empty text ends it, and only once.
    t.compose("x");
    t.compose("");
    t.compose("");
    assert_eq!(seen(&t).len(), 2);
    assert_eq!(text(&t), "one 你好");
}
#[test]
fn the_system_replaces_and_deletes_around_the_caret() {
    let mut t = open("cafe\nbar", [4, 4]);
    t.replace_text(3..4, "é");
    assert_eq!(text(&t), "café\nbar");
    t.replace_text(0..2, "");
    assert_eq!(text(&t), "fé\nbar");
    // Positions after an unfinished text are those that the system sees.
    t.compose("ab");
    assert_eq!(t.text_in(0..5).as_deref(), Some("abfé"));
    t.replace_text(2..3, "g");
    assert_eq!(text(&t), "gé\nbar");
}
#[test]
fn places_count_the_unfinished_text_and_pointers_do_not() {
    let mut t = open("one\ntwo\n", [1, 1]);
    t.compose("abc");
    assert_eq!(t.text_position([200., 5.]), Some(6));
    // The next line starts later for the system.
    assert_eq!(t.text_position([0., 20.]), Some(7));
    assert_eq!(t.text_rect(7..8), Some([0., 13., 5., 13.]));
    assert_eq!(t.text_position([5., 500.]), Some(11));
    // A press accepts the text, and then finds the position in the document.
    t.click_at([25., 5.]);
    assert_eq!(text(&t), "oabcne\ntwo\n");
    assert_eq!(t.read(|e| e.ends.get()), [5, 5]);
    // The empty last line is a place too.
    t.click_at([25., 30.]);
    assert_eq!(t.read(|e| e.ends.get()), [11, 11]);
}
#[test]
fn the_focus_ends_a_composition() {
    let mut t = open("", [0, 0]);
    t.compose("ab");
    seen(&t);
    t.key(Key::Tab);
    assert!(t.find(Role::TextArea).has_focus, "the input method has Tab");
    t.click(Role::TextInput);
    assert_eq!(
        seen(&t).last().unwrap(),
        r#"Compose { text: "", selection: 0..0, range: 0..0 }"#
    );
    t.compose("cd");
    t.commit("d");
    assert_eq!(t.read(|e| e.other.get()), "d");
    assert_eq!((text(&t).as_str(), seen(&t).len()), ("", 0));
    t.click_at([5., 5.]);
    t.write("e");
    assert_eq!(
        (text(&t).as_str(), t.read(|e| e.other.get()).as_str()),
        ("e", "d")
    );
}
#[test]
fn a_mode_without_text_gets_only_keys() {
    let mut t = open("ab", [1, 1]);
    t.update(|e, _| e.is_off.set(true));
    assert!(t.window().caret_rect().is_none() && !t.window().text_committed("x"));
    assert!(t.key(Key::Char('j')));
    assert_eq!(seen(&t), ["J"]);
    assert_eq!(t.selected_range(), None);
    // The mode can change while something is composed.
    t.update(|e, _| e.is_off.set(false));
    t.compose("n");
    t.update(|e, _| e.is_off.set(true));
    assert!(t.window().composition_changed("", 0));
    assert!(seen(&t).last().unwrap().contains(r#"text: """#));
}
#[test]
#[cfg(feature = "native")]
fn an_input_method_stays_while_the_caret_has_no_line() {
    let mut t = open("ab", [2, 2]);
    let before = t.window().caret_rect();
    assert_eq!(before, Some([10., 0., 0., 13.]));
    // The lines are those of the last frame, and do not reach the caret.
    assert!(t.window().text_committed("cd"));
    assert_eq!(t.window().caret_rect(), None);
    assert!(t.window().takes_composition());
    assert_eq!(Some(t.window().caret_place(before)), before);
    assert_eq!(t.window().caret_place(None)[..2], [0., 0.]);
    t.frame();
    assert_eq!(t.window().caret_place(before), [20., 0., 0., 13.]);
}
#[test]
fn nothing_asks_while_nothing_changes() {
    let mut t = open("ab", [1, 1]);
    t.settle();
    t.read(|e| e.asked.set(0));
    for _ in 0..10 {
        t.frame();
    }
    assert_eq!(t.read(|e| e.asked.get()), 0);
    // A panic in the view is no reason to stop.
    t.write("c");
    assert!(t.read(|e| e.asked.get()) > 0);
}
#[test]
fn commands_reach_an_editor() {
    struct Page(Command, Value<u32>);
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, _| {})
                .on_text(|_, _, _| panic!("no text comes"))
                .on_command(&self.0, |this, _| this.1.update(|n| *n += 1));
        }
    }
    let undo = Command::new("Undo").with_shortcut(Key::Char('z').with_command());
    let mut t = TestUi::new(Page(undo, Value::new(0)), [300., 200.]);
    t.key(Key::Tab);
    assert!(t.key(Key::Char('z').with_command()));
    assert_eq!(t.read(|p| p.1.get()), 1);
}
#[test]
fn a_movable_editor_ends_what_it_composes_in_the_new_window() {
    struct Desk(Movable, Value<bool>);
    impl View for Desk {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.when(
                |this| this.1.get(),
                |this, ui| {
                    ui.movable(&this.0);
                },
            );
            ui.button("Take").on_click(|this, _| this.1.set(true));
        }
    }
    let editor = crate::Entity::new(Editor::new("", [0, 0]));
    let note = Movable::new(&editor);
    let mut t = TestUi::new(Desk(note.clone(), Value::new(true)), [300., 300.]);
    let first: WindowId = t.current();
    let second = t.open(
        &crate::Entity::new(Desk(note, Value::new(false))),
        [300., 300.],
    );
    // Both elements of the movable are at its left top.
    t.click_at([150., 50.]);
    t.compose("half");
    t.switch_to(second);
    t.click("Take");
    assert!(t.find(Role::TextArea).has_focus);
    // The host does this, because the input method belongs to the other window.
    t.compose("");
    assert_eq!(editor.read(|e| e.composed.get().0), "");
    t.write("x");
    assert_eq!(editor.read(|e| e.text.get()), "x");
    t.switch_to(first);
    assert!(t.window().caret_rect().is_none());
}
#[test]
#[cfg(feature = "accessibility")]
fn a_screen_reader_reads_the_drawn_lines_and_selects() {
    let mut t = Test::new(Editor::new("one\ntwo\n", [5, 6]));
    t.window.key_pressed(Key::Tab);
    t.frame();
    t.start();
    let area = |r: &Reader| {
        let node = r.tree.state().focus().unwrap();
        (
            node.document_range().text(),
            id(node),
            node.data().children().to_vec(),
        )
    };
    let (value, target, runs) = area(t.reader());
    assert_eq!(value, "one\ntwo\n");
    let node = t.reader().tree.state().focus().unwrap();
    assert!(node.supports_text_ranges() && node.has_text_selection());
    let selection = node.text_selection().unwrap();
    assert_eq!(selection.text(), "w");
    assert_eq!(runs.len(), 3);
    let end = |node, character_index| TextPosition {
        node,
        character_index,
    };
    let selection = TextSelection {
        anchor: end(runs[0], 1),
        focus: end(runs[2], 0),
    };
    let request = ActionRequest {
        action: Action::SetTextSelection,
        target_node: target,
        target_tree: TreeId::ROOT,
        data: Some(ActionData::SetTextSelection(selection)),
    };
    assert!(t.window.accessibility_action(&request));
    t.frame();
    assert_eq!(t.view.peek(|e| e.ends.get()), [1, 8]);
    t.compare_access("selected");
    t.window.text_committed("x");
    t.frame();
    assert_eq!(area(t.reader()).0, "ox");
    // The text is another one by now.
    assert!(!t.window.accessibility_action(&request));
    t.window.composition_changed("yz", 1);
    t.frame();
    assert_eq!(area(t.reader()).0, "oxyz");
    t.compare_access("composing");
}
#[test]
fn built_in_inputs_answer_the_same_questions() {
    let mut t = open("", [0, 0]);
    t.click(Role::TextInput);
    t.write("cafe");
    assert_eq!(t.selected_range(), Some(4..4));
    t.replace_text(3..4, "é");
    assert_eq!(t.read(|e| e.other.get()), "café");
    t.window().compose_shown(Some(3..5), "e", 1..1);
    assert_eq!(t.text_in(0..4).as_deref(), Some("cafe"));
    t.commit("ê");
    assert_eq!(t.read(|e| e.other.get()), "cafê");
    let rect = t.find(Role::TextInput).rect;
    assert_eq!(t.text_position([rect[0] + 7., rect[1] + 5.]), Some(0));
    t.window().pointer_moved([0.; 2]);
    t.window().pointer_pressed(PointerButton::Secondary);
}

#[test]
#[cfg(feature = "accessibility")]
fn a_screen_reader_selects_across_offscreen_lines() {
    let mut editor = Editor::new("one\ntwo\nthree", [1, 11]);
    editor.offscreen = true;
    check_offscreen_selection(editor);
}

#[cfg(feature = "accessibility")]
fn check_offscreen_selection(editor: Editor) {
    let mut t = Test::new(editor);
    t.window.key_pressed(Key::Tab);
    t.frame();
    t.start();
    let node = t.reader().tree.state().focus().unwrap();
    assert_eq!(node.document_range().text(), "one\ntwo\nthree");
    assert_eq!(node.text_selection().unwrap().text(), "ne\ntwo\nthr");
    let runs = node.data().children();
    let selection = TextSelection {
        anchor: TextPosition {
            node: runs[0],
            character_index: 0,
        },
        focus: TextPosition {
            node: runs[2],
            character_index: 2,
        },
    };
    let request = ActionRequest {
        action: Action::SetTextSelection,
        target_node: id(node),
        target_tree: TreeId::ROOT,
        data: Some(ActionData::SetTextSelection(selection)),
    };
    assert!(t.window.accessibility_action(&request));
    t.frame();
    assert_eq!(t.view.peek(|e| e.ends.get()), [0, 10]);
}

#[test]
#[cfg(feature = "accessibility")]
fn a_screen_reader_selects_across_unshaped_lines() {
    let mut editor = Editor::new("one\ntwo\nthree", [1, 11]);
    editor.virtualized = true;
    check_offscreen_selection(editor);
}

#[test]
#[cfg(feature = "accessibility")]
fn a_blink_skips_the_snapshot_and_a_prefix_edit_keeps_unchanged_paragraphs() {
    let mut editor = Editor::new("one\ntwo\nthree\nfour", [0, 0]);
    editor.virtualized = true;
    let snapshots = editor.snapshots.clone();
    let blink = editor.blink.clone();
    let mut t = Test::new(editor);
    t.window.key_pressed(Key::Tab);
    t.frame();
    t.start();
    let before = snapshots.get();
    let runs = |r: &Reader| r.tree.state().focus().unwrap().data().children().to_vec();
    let old = runs(t.reader());
    blink.set(true);
    t.frame();
    assert!(before > 0);
    assert_eq!(snapshots.get(), before);
    t.window.text_committed("A");
    t.frame();
    let new = runs(t.reader());
    assert_ne!(new[0], old[0]);
    assert_eq!(new[1..], old[1..]);
    let node = t.reader().tree.state().focus().unwrap();
    assert_eq!(node.document_range().text(), "Aone\ntwo\nthree\nfour");
    let pos = TextPosition {
        node: old[3],
        character_index: 1,
    };
    let request = ActionRequest {
        action: Action::SetTextSelection,
        target_node: id(node),
        target_tree: TreeId::ROOT,
        data: Some(ActionData::SetTextSelection(TextSelection {
            anchor: pos,
            focus: pos,
        })),
    };
    assert!(t.window.accessibility_action(&request));
    t.frame();
    assert_eq!(t.view.peek(|e| e.ends.get()), [16, 16]);
    t.compare_access("offscreen selection after prefix edit");
}
