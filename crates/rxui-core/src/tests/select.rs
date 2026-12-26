//! Text of labels that the user selects.
use super::*;
use crate::{
    Ellipsis, Key, ListValue, Modifiers, PointerButton, Role, TestUi, Ui, Value, engine::Engine,
    scene::Kind as Shape, text::TextEngine,
};
use std::time::Duration;

#[derive(Default)]
struct Page {
    address: Value<String>,
    shown: Value<bool>,
    lines: ListValue<String>,
    clicks: u32,
    copies: u32,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .on_shortcut(Key::Char('l').with_command(), |this, _| this.copies += 1)
            .show(|ui| {
                ui.label("title").height(20.);
                ui.column().selectable().gap(4.).show(|ui| {
                    ui.row().gap(20.).show(|ui| {
                        ui.label("name");
                        ui.label(&self.address);
                    });
                    ui.button("press").on_click(|this, _| this.clicks += 1);
                    ui.when(
                        |this| this.shown.get(),
                        |_, ui| {
                            ui.label("in the middle");
                        },
                    );
                    ui.label("a long text that does not fit").width(50.);
                    ui.each(&self.lines, |ui| {
                        ui.row().on_click(|this, _, _| this.clicks += 1).show(|ui| {
                            ui.text(|_, row, out| write!(out, "{}", **row));
                        });
                    });
                    ui.text_input(&self.address).height(20.);
                });
            });
    }
}
fn page() -> TestUi<Page> {
    let page = Page {
        address: Value::new("12 main road".into()),
        lines: ListValue::from(["first line".to_owned(), "second line".to_owned()]),
        ..Page::default()
    };
    TestUi::new(page, [400., 300.])
}
/// Selects from one place to another, without the release.
fn select<V: View>(t: &mut TestUi<V>, from: [f32; 2], to: [f32; 2]) {
    t.window().pointer_moved(from);
    t.window().pointer_pressed(PointerButton::Primary);
    t.settle();
    t.window().pointer_moved(to);
    t.settle();
}
fn selected<V: View, E: TextEngine>(t: &mut TestUi<V, E>) -> String {
    t.window().selected_text().unwrap_or_default()
}
/// The left edge of a text, and some letters to the right in the middle of its height.
fn letter<V: View>(t: &TestUi<V>, text: &str, letter: usize) -> [f32; 2] {
    let found = t.find((Role::Label, text));
    let width = found.rect[2] / text.chars().count() as f32;
    [
        found.rect[0] + width * letter as f32 + 0.1,
        found.rect[1] + found.rect[3] / 2.,
    ]
}

#[test]
fn a_drag_selects_across_labels() {
    let mut t = page();
    let (from, to) = (letter(&t, "name", 2), letter(&t, "second line", 6));
    select(&mut t, from, to);
    let all = "me\t12 main road\na long text that does not fit\nfirst line\nsecond";
    assert_eq!(selected(&mut t), all);
    // The other way around, the same is selected.
    t.window().pointer_released(PointerButton::Primary);
    select(&mut t, to, from);
    assert_eq!(selected(&mut t), all);
    t.window().pointer_released(PointerButton::Primary);
    t.settle();
    // The button is not a part of it, and the drag was no click.
    assert_eq!(t.read(|p| p.clicks), 0);
    assert!(t.key(Key::Char('c').with_command()));
    assert_eq!(t.clipboard().unwrap(), all);
    assert!(!t.window().needs_frame());
}
#[test]
fn a_press_elsewhere_ends_the_selection() {
    let mut t = page();
    let (from, to) = (letter(&t, "name", 0), letter(&t, "name", 4));
    select(&mut t, from, to);
    assert_eq!(selected(&mut t), "name");
    t.window().pointer_released(PointerButton::Primary);
    // The second button leaves it, because its menu can copy.
    t.window().pointer_pressed(PointerButton::Secondary);
    t.window().pointer_released(PointerButton::Secondary);
    assert_eq!(selected(&mut t), "name");
    t.click("title");
    assert_eq!(selected(&mut t), "");
    assert!(!t.key(Key::Char('c').with_command()));
    assert!(!t.key(Key::Char('a').with_command()));

    select(&mut t, from, to);
    t.window().pointer_released(PointerButton::Primary);
    t.click("press");
    assert_eq!(t.read(|p| p.clicks), 1);
    assert_eq!(selected(&mut t), "");
    // A press in a clickable row without a movement is a click.
    t.click("first line");
    assert_eq!(t.read(|p| p.clicks), 2);
}
#[test]
fn clicks_select_words_and_shift_goes_on() {
    let mut t = page();
    let place = letter(&t, "12 main road", 4);
    t.double_click((Role::Label, "12 main road"));
    assert_eq!(selected(&mut t), "main");
    // The next press selects all of the text.
    t.advance(Duration::from_millis(100));
    let at = t.find((Role::Label, "12 main road")).center();
    select(&mut t, at, at);
    assert_eq!(selected(&mut t), "12 main road");
    t.window().pointer_released(PointerButton::Primary);

    t.click_at(place);
    t.window().set_modifiers(Modifiers {
        shift: true,
        ..Modifiers::default()
    });
    let end = letter(&t, "first line", 5);
    t.click_at(end);
    let expected = "ain road\na long text that does not fit\nfirst";
    assert_eq!(selected(&mut t), expected);
}
#[test]
fn all_is_selected_by_a_key() {
    let mut t = page();
    t.click("name");
    assert_eq!(selected(&mut t), "");
    assert!(t.key(Key::Char('a').with_command()));
    let all = "name\t12 main road\na long text that does not fit\nfirst line\nsecond line";
    assert_eq!(selected(&mut t), all);
    // What comes in between belongs to it.
    t.read(|p| p.shown.set(true));
    t.settle();
    assert!(selected(&mut t).contains("road\nin the middle\na long"));
}
#[test]
fn a_changed_end_ends_the_selection() {
    let mut t = page();
    let (from, to) = (letter(&t, "name", 1), letter(&t, "first line", 5));
    select(&mut t, from, to);
    t.window().pointer_released(PointerButton::Primary);
    // A label in between can change.
    t.read(|p| p.address.set("elsewhere".into()));
    t.settle();
    assert!(selected(&mut t).starts_with("ame\telsewhere\n"));
    t.read(|p| p.lines.remove_at(0));
    t.settle();
    assert_eq!(selected(&mut t), "");
    assert!(t.window().tree.selected.is_empty());
}
#[test]
fn an_input_keeps_its_keys() {
    let mut t = page();
    t.double_click("name");
    assert_eq!(selected(&mut t), "name");
    t.click(Role::TextInput);
    assert_eq!(selected(&mut t), "");
    t.key(Key::Char('a').with_command());
    t.key(Key::Char('c').with_command());
    assert_eq!(t.clipboard().unwrap(), "12 main road");
}
#[test]
fn a_selection_has_a_bar_for_each_line_and_direction() {
    struct Mixed;
    impl View for Mixed {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().padding(10.).show(|ui| {
                ui.label("ab \u{633}\u{644}\u{627}\u{645} cd").selectable();
                ui.label("one two three four five six")
                    .width(80.)
                    .wrap()
                    .text_align(crate::Align::Center)
                    .selectable();
            });
        }
    }
    let view = Entity::new(Mixed);
    let mut t = TestUi::with_engine(&view, [300., 200.], crate::engine::tests::engine());
    let bars = |t: &mut TestUi<Mixed, Engine>| {
        let mut text = crate::engine::tests::engine();
        t.window().invalidate_scene();
        t.window().frame(&mut text);
        let frame = t.window().scene();
        let mut bars: Vec<[f32; 4]> = Vec::new();
        for i in frame.data {
            if i.space_kind == crate::scene::Instance::pack(0, Shape::Box)
                && i.color == crate::theme::SELECTION
            {
                bars.push(i.rect);
            }
        }
        bars
    };
    let first = t.find(crate::Find::containing("ab"));
    let [x, y, w, h] = first.rect;
    let middle = y + h / 2.;
    // From the start to the middle of the Arabic word, which goes from right to left.
    t.window().pointer_moved([x + 0.1, middle]);
    t.window().pointer_pressed(PointerButton::Primary);
    t.settle();
    t.window().pointer_moved([x + w / 2., middle]);
    t.settle();
    let two = bars(&mut t);
    assert_eq!(two.len(), 2, "{two:?}");
    assert!(two[0][0] + two[0][2] < two[1][0] || two[1][0] + two[1][2] < two[0][0]);
    t.window().pointer_released(PointerButton::Primary);

    let second = t.find(crate::Find::containing("one"));
    let [x, y, w, h] = second.rect;
    t.window().pointer_moved([x + 1., y + 2.]);
    t.window().pointer_pressed(PointerButton::Primary);
    t.window().pointer_moved([x + w, y + h - 1.]);
    t.settle();
    let lines = bars(&mut t);
    assert!(lines.len() > 1, "{lines:?}");
    for pair in lines.windows(2) {
        assert!(pair[0][1] < pair[1][1]);
        // The centers are the same, up to the space at the end of a line.
        let centers = [0, 1].map(|i| pair[i][0] + pair[i][2] / 2.);
        assert!((centers[0] - centers[1]).abs() < 6., "{lines:?}");
    }
    assert_eq!(selected(&mut t), "one two three four five six");
}

#[test]
fn a_text_has_a_largest_number_of_lines() {
    struct Notes(Value<String>);
    impl View for Notes {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().width(70.).selectable().show(|ui| {
                ui.label(&self.0).fill_width().max_lines(2);
                ui.label("/home/me/notes.txt")
                    .fill_width()
                    .ellipsis(Ellipsis::Middle);
                ui.label("/home/me/notes.txt")
                    .fill_width()
                    .ellipsis(Ellipsis::Start);
                ui.label("after");
            });
        }
    }
    let text = Value::new("one two three four five".to_owned());
    let mut t = TestUi::new(Notes(text.clone()), [400., 300.]);
    assert_eq!(t.find("one two three four five").rect, [0., 0., 70., 40.]);
    assert_eq!(t.find("after").rect[1], 80.);
    // The selection has all of the text, also what does not show.
    select(&mut t, [0.1, 5.], [0.1, 90.]);
    assert_eq!(
        selected(&mut t),
        "one two three four five\n/home/me/notes.txt\n/home/me/notes.txt"
    );
    t.window().pointer_released(PointerButton::Primary);
    text.set("one".into());
    t.settle();
    assert_eq!(t.find("after").rect[1], 60.);
}
