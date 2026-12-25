//! Controls that an application could write, used as a person does.
use super::{
    Test,
    controls::{Filtered, combobox, stepper},
    dashboard::{Dashboard, wave},
    keys::{focused, shift},
};
use crate::{ElementRef, Key, ListValue, PointerButton, Row, Ui, Value, View, scene::Paint};

struct Form {
    fonts: ListValue<String>,
    font: Value<String>,
    other: Value<String>,
    /// Which of both values the combobox shows.
    second: Value<bool>,
}
impl View for Form {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.part(|this, ui| {
            let value = match this.second.get() {
                true => &this.other,
                false => &this.font,
            };
            let written = value.clone();
            let choose = ui.handler(move |_, font: String, _| written.set(font));
            combobox(ui, "font", &this.fonts, value, choose);
        });
        ui.button("after");
    }
}
fn form(count: usize) -> Test<Form> {
    let names = ["Mono", "Sans", "Serif", "Sans Bold"];
    let more = (0..count).map(|i| format!("Font {i}"));
    let t = Test::new(Form {
        fonts: ListValue::new(names.into_iter().map(str::to_owned).chain(more)),
        font: Value::new("Mono".into()),
        other: Value::new("Serif".into()),
        second: Value::new(false),
    });
    assert_eq!(t.screen.text(), "Mono after");
    t
}
/// The places and texts of the rows that have the color of the lit one.
fn lit_rows<V: View>(t: &Test<V>) -> Vec<([f32; 4], String)> {
    let shown = t.screen.shown();
    let color = Paint::rgba(52, 78, 128, 255);
    let rows = shown.iter().enumerate().filter(|(_, s)| s.color == color);
    rows.map(|(i, b)| {
        let [_, top, _, height] = b.rect;
        // The text of a row comes directly after its box.
        let inside = |s: &&super::Shown| (top..top + height).contains(&s.rect[1]);
        let text = shown[i + 1..].iter().take_while(inside);
        (b.rect, text.map(|s| s.glyph).collect())
    })
    .collect()
}
fn lit<V: View>(t: &Test<V>) -> Vec<String> {
    lit_rows(t).into_iter().map(|row| row.1).collect()
}

#[test]
fn a_combobox_filters_and_chooses_with_keys() {
    let mut t = form(0);
    t.window.key_pressed(Key::Tab);
    assert_eq!(t.text(), "Mono after");
    // It opens with all rows, whatever its value is.
    assert!(t.window.key_pressed(Key::Down));
    assert_eq!(t.text(), "Mono after Mono Sans Serif Sans Bold");
    // Only letters that are typed filter.
    t.window.key_pressed(shift(Key::Home));
    t.window.text_committed("x");
    assert_eq!(t.text(), "x after");
    t.window.key_pressed(Key::Backspace);
    t.window.text_committed("a");
    assert_eq!(t.text(), "a after Sans Sans Bold");
    assert_eq!(lit(&t), ["Sans"]);
    t.window.key_pressed(Key::Down);
    let frame = t.frame();
    // Only the colors of the rows change.
    assert_eq!((frame.parts, frame.laid_out, frame.texts), (0, 0, 0));
    assert_eq!(lit(&t), ["SansBold"]);
    t.window.key_pressed(Key::Enter);
    assert_eq!(t.text(), "Sans Bold after");
    assert_eq!(t.view.peek(|v| v.font.get()), "Sans Bold");
    t.compare_with_new_text();
}
impl<V: View> Test<V> {
    /// Compares the text, because a new window has no focus.
    fn compare_with_new_text(&self) {
        let new = Test::of(&self.view, self.window.tree.scene.size);
        assert_eq!(self.screen.text(), new.screen.text());
    }
}
#[test]
fn a_combobox_gives_up_with_escape_and_when_the_focus_leaves() {
    let mut t = form(0);
    t.window.key_pressed(Key::Tab);
    t.window.text_committed("x");
    assert_eq!(t.text(), "Monox after");
    assert!(t.window.key_pressed(Key::Escape));
    assert_eq!(t.text(), "Mono after", "the value did not change");
    t.window.key_pressed(Key::Down);
    t.frame();
    t.window.key_pressed(Key::Tab);
    assert_eq!(t.text(), "Mono after");
    assert_eq!(focused(&t), Some("after"));
}
#[test]
fn a_combobox_scrolls_to_the_lit_row_and_takes_a_click() {
    let mut t = form(5000);
    t.window.key_pressed(Key::Tab);
    t.window.key_pressed(Key::Down);
    t.frame();
    for _ in 0..30 {
        t.window.key_pressed(Key::Down);
    }
    t.frame();
    let (rect, text) = lit_rows(&t).remove(0);
    assert_eq!(text, "Font25");
    // The row above it.
    t.window.pointer_moved([rect[0] + 5., rect[1] - 5.]);
    t.window.pointer_pressed(PointerButton::Primary);
    t.window.pointer_released(PointerButton::Primary);
    assert_eq!(t.text(), "Font 24 after");
    // The focus stayed in the input.
    assert_eq!(focused(&t), Some("Font 24"));
}
#[test]
fn a_combobox_follows_the_part_around_it() {
    let mut t = form(0);
    let second = t.view.peek(|v| v.second.clone());
    second.set(true);
    assert_eq!(t.text(), "Serif after");
    t.window.key_pressed(Key::Tab);
    t.window.key_pressed(Key::Down);
    t.frame();
    // The open list survives, and its rows write the other value now.
    second.set(false);
    assert_eq!(t.text(), "Mono after Mono Sans Serif Sans Bold");
    t.click("Sans");
    assert_eq!(t.text(), "Sans after");
    let values = t.view.peek(|v| (v.font.get(), v.other.get()));
    assert_eq!(values, ("Sans".into(), "Serif".into()));
}

#[test]
fn a_selection_survives_the_filter() {
    let mut t = Test::new(Filtered::new(10_000));
    let (rows, filter) = t.view.peek(|v| (v.rows.clone(), v.filter.clone()));
    let selection = t.view.peek(|v| v.selection.clone());
    let row = rows.get(3).unwrap();
    t.click("channel 00003");
    t.frame();
    assert_eq!(lit(&t), ["channel00003"]);
    t.window.key_pressed(Key::Tab);
    for (typed, count) in [("9", 3439), ("9", 280), ("9", 19), ("9", 1)] {
        t.window.text_committed(typed);
        let text = t.text();
        assert!(text.contains(&format!("{count} rows")), "{typed}: {text}");
        assert!(lit(&t).is_empty());
        t.compare_with_new_text();
    }
    assert_eq!(selection.get(), Some(Row::id(&row)));
    // Rows may come and go while the filter hides the selected one.
    rows.insert(0, "channel 9999x".into());
    assert!(t.text().contains("2 rows"));
    filter.set("0000".into());
    t.frame();
    assert_eq!(lit(&t), ["channel00003"]);
    t.compare_with_new_text();
}

struct Notes {
    text: Value<String>,
    input: ElementRef,
}
impl View for Notes {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.text_input(&self.text).reference(&self.input);
        ui.button("write")
            .on_click(|this, cx| cx.focus(&this.input));
        ui.scroll().fill_width().height(100.).show(|ui| {
            for i in 0..20 {
                ui.label(format!("line{i}"));
            }
        });
    }
}
#[test]
fn one_view_in_two_windows_has_two_focuses_and_offsets() {
    let mut a = Test::new(Notes {
        text: Value::default(),
        input: ElementRef::new(),
    });
    let mut b = Test::of(&a.view, [300., 200.]);
    // The view has one reference, and the focus goes to the window of the click.
    b.click("write");
    a.frame();
    b.frame();
    assert_eq!((focused(&a), focused(&b)), (None, Some("")));
    a.window.key_pressed(Key::Tab);
    a.window.key_pressed(Key::Tab);
    assert_eq!((focused(&a), focused(&b)), (Some("write"), Some("")));
    b.window.text_committed("both");
    b.window.pointer_moved([50., 100.]);
    b.window.wheel([0., 60.]);
    assert!(a.text().starts_with("both write line0"));
    assert!(
        b.text().starts_with("both write line3"),
        "{}",
        b.screen.text()
    );
}

struct Steppers {
    volume: Value<i32>,
    told: Value<i32>,
    more: Value<bool>,
}
impl View for Steppers {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.part(|this, ui| {
            // The application decides about this one, and never goes above two.
            let changed = ui.handler(|this, new: i32, _| this.volume.set(new.min(2)));
            stepper(ui, "volume", Some(&this.volume), changed);
            for key in ["left", "right"] {
                let changed = ui.handler(|this, new, _| this.told.set(new));
                stepper(ui, key, None, changed);
            }
            if this.more.get() {
                ui.label("more");
            }
        });
    }
}
#[test]
fn a_control_can_have_its_own_value_or_one_of_the_application() {
    let mut t = Test::new(Steppers {
        volume: Value::new(1),
        told: Value::new(0),
        more: Value::new(false),
    });
    let plus = |t: &mut Test<Steppers>, index: usize| {
        let of = |e: &u32| t.window.tree.texts[*e as usize].as_str() == "+";
        let e = t.elements().into_iter().filter(of).nth(index).unwrap();
        let [x, y, ..] = t.rect(e);
        t.window.pointer_moved([x + 2., y + 2.]);
        t.window.pointer_pressed(PointerButton::Primary);
        t.window.pointer_released(PointerButton::Primary);
        t.text()
    };
    assert_eq!(plus(&mut t, 0), "- + 2 - + 0 - + 0");
    assert_eq!(plus(&mut t, 0), "- + 2 - + 0 - + 0");
    assert_eq!(plus(&mut t, 2), "- + 2 - + 0 - + 1");
    let (volume, told, more) = t
        .view
        .peek(|v| (v.volume.clone(), v.told.clone(), v.more.clone()));
    assert_eq!(told.get(), 1);
    // Its own number survives another run of the part, and the application can set the other.
    more.set(true);
    volume.set(-5);
    assert_eq!(t.text(), "- + -5 - + 0 - + 1 more");
}

#[test]
fn a_dashboard_needs_few_draws() {
    let mut t = Test::of(&crate::Entity::new(Dashboard::new(200)), [1280., 900.]);
    let (number, line, tab, services) = t.view.peek(|v| {
        let number = v.cards[2].number.clone();
        (number, v.line.clone(), v.tab.clone(), v.services.clone())
    });
    let selection = t.view.peek(|v| v.selection.clone());
    number.set(99.9);
    let frame = t.frame();
    assert_eq!((frame.bindings, frame.parts, frame.laid_out), (1, 0, 0));
    assert_eq!(frame.draws, 1);
    let mut most = 0;
    for i in 0..300 {
        number.set(10f64.powi(i % 9));
        line.set(wave(96, i as usize));
        let row = services.get(i as usize * 7 % 200).unwrap();
        row.state.set(i as usize % 3);
        row.load.set(10f64.powi(i % 5));
        if i % 10 == 0 {
            tab.set((i / 10) as usize % 4);
        }
        if i % 25 == 0 {
            selection.select(Some(Row::id(&row)));
            t.window.pointer_moved([600., 700. + i as f32 / 4.]);
            t.window.wheel([0., 100.]);
        }
        most = most.max(t.frame().draws);
    }
    assert!(most <= 24, "{most} draws");
    // Only the pointer and the offset differ from a new window.
    tab.set(1);
    t.window.pointer_left();
    t.frame();
    t.compare_with_new("dashboard");
}
