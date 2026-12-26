//! Texts with several styles, and their links.
use super::Test;
use crate::{
    Cursor, Entity, Find, Key, ListValue, PointerButton, TestUi, Ui, Value, View, scene::Color,
    theme, tree::Kind,
};

const FOLDER: u32 = 7;
const UNDO: u32 = 3;
#[derive(Default)]
struct Page {
    count: Value<u32>,
    opened: Value<Vec<u32>>,
    clicks: Value<u32>,
    rows: ListValue<u32>,
    off: Value<bool>,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.button("before");
        ui.column()
            .on_click(|this, _| this.clicks.update(|c| *c += 1))
            .bind_disabled(|this| this.off.get())
            .show(|ui| {
                ui.text(|this, out| {
                    out.push("Saved ")?;
                    write!(out.bold(), "{} files", this.count.get())?;
                    out.push(". ")?;
                    out.link(FOLDER).push("Open ")?;
                    out.link(FOLDER).italic().push("it")?;
                    out.push(" or ")?;
                    out.link(UNDO).color(theme::DANGER).push("undo")
                })
                .on_link(|this, link, _| this.opened.update(|o| o.push(link)));
            });
        ui.button("after");
        ui.each(&self.rows, |ui| {
            ui.text(|_, row, out| out.link(1).number(**row as f64, 0))
                .on_link(|this, row, link, _| this.opened.update(|o| o.push(link * 100 + **row)));
        });
    }
}
fn label<V: View>(t: &Test<V>) -> u32 {
    t.kind(Kind::Label)
}
/// The colors of the letters, as runs.
fn runs<V: View>(t: &mut Test<V>) -> Vec<(String, Color)> {
    t.frame();
    let mut runs: Vec<(String, Color)> = Vec::new();
    for shape in t.screen.shown().iter().filter(|s| s.kind == 3) {
        match runs.last_mut() {
            Some(last) if last.1 == shape.color => last.0.push(shape.glyph),
            _ => runs.push((shape.glyph.into(), shape.color)),
        }
    }
    runs
}

#[test]
fn each_part_has_its_color_and_links_have_a_line() {
    let mut t = Test::new(Page::default());
    let shown = runs(&mut t);
    let own = |text: &str, color| (text.to_owned(), color);
    assert!(shown.contains(&own("Openit", theme::FOCUS)), "{shown:?}");
    assert!(shown.contains(&own("undo", theme::DANGER)), "{shown:?}");
    let lines = t.screen.shown().into_iter();
    let lines: Vec<_> = lines.filter(|s| s.kind == 1 && s.rect[3] == 1.).collect();
    // The two parts of one link have a line each.
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert_eq!(lines[2].color, theme::DANGER);
    // Fourteen pixels are seven for each character.
    let widths: Vec<_> = lines.iter().map(|l| l.rect[2]).collect();
    assert_eq!(widths, [35., 14., 28.]);
}
#[test]
fn a_click_opens_a_link_and_does_not_click_what_is_around() {
    let mut t = TestUi::new(Page::default(), [500., 300.]);
    let text = Find::from("Saved 0 files. Open it or undo");
    t.click_link(text.clone(), UNDO);
    assert_eq!(t.window().cursor(), Cursor::Hand);
    t.click_link(text.clone(), FOLDER);
    let (opened, clicks) = t.read(|v| (v.opened.get(), v.clicks.get()));
    assert_eq!((opened, clicks), (vec![UNDO, FOLDER], 0));
    // Beside the links it is a usual text.
    let [x, y, ..] = t.find(text.clone()).rect;
    t.click_at([x + 5., y + 5.]);
    assert_eq!(t.window().cursor(), Cursor::Arrow);
    assert_eq!(
        t.read(|v| (v.opened.with(Vec::len), v.clicks.get())),
        (2, 1)
    );
    assert!(t.focused().is_none());
    t.update(|v, _| v.off.set(true));
    t.click_link(text, UNDO);
    assert_eq!(t.read(|v| v.opened.with(Vec::len)), 2);
}
#[test]
fn a_press_and_a_release_on_different_links_open_none() {
    let mut t = Test::new(Page::default());
    let e = label(&t);
    let middle = |t: &Test<Page>, link| {
        let [x, y, ..] = t.rect(e);
        let [a, b, w, h] = t.window.tree.link_rect(e, link).unwrap();
        [x + a + w / 2., y + b + h / 2.]
    };
    t.window.pointer_moved(middle(&t, UNDO));
    t.window.pointer_pressed(PointerButton::Primary);
    t.window.pointer_moved(middle(&t, FOLDER));
    t.window.pointer_released(PointerButton::Primary);
    assert_eq!(t.view.peek(|v| v.opened.with(Vec::len)), 0);
}
#[test]
fn tab_goes_through_the_links_and_enter_opens_them() {
    let mut t = Test::new(Page::default());
    let e = label(&t);
    let press = |t: &mut Test<Page>, key: Key, back: bool| {
        match back {
            true => t.window.key_pressed(key.with_shift()),
            false => t.window.key_pressed(key),
        };
        t.frame();
        (t.window.focused() == Some(e)).then(|| t.window.tree.link_in(e).unwrap())
    };
    assert_eq!(press(&mut t, Key::Tab, false), None);
    assert_eq!(press(&mut t, Key::Tab, false), Some(FOLDER));
    let rings = |t: &Test<Page>| {
        let shown = t.screen.shown();
        let boxes = shown.iter().filter(|s| s.kind == 1 && s.rect[3] > 15.);
        let rings = boxes.filter(|s| s.color == Color::NONE);
        rings.count()
    };
    // One for both parts of the link.
    assert_eq!(rings(&t), 1);
    press(&mut t, Key::Enter, false);
    assert_eq!(press(&mut t, Key::Tab, false), Some(UNDO));
    assert_eq!(rings(&t), 1);
    // Another text moves no numbers.
    t.view.peek(|v| v.count.set(1000));
    press(&mut t, Key::Enter, false);
    assert_eq!(t.view.peek(|v| v.opened.get()), [FOLDER, UNDO]);
    assert_eq!(press(&mut t, Key::Tab, false), None);
    assert_eq!(t.window.focused(), Some(t.find("after")));
    assert_eq!(rings(&t), 0);
    // From behind, it starts with the last one.
    assert_eq!(press(&mut t, Key::Tab, true), Some(UNDO));
    assert_eq!(press(&mut t, Key::Tab, true), Some(FOLDER));
    assert_eq!(press(&mut t, Key::Tab, true), None);
    assert_eq!(t.window.focused(), Some(t.find("before")));
}
#[test]
fn links_in_rows_get_their_row() {
    let mut t = TestUi::new(
        Page {
            rows: ListValue::from(vec![5, 6]),
            ..Page::default()
        },
        [500., 300.],
    );
    t.click_link("6", 1);
    assert_eq!(t.read(|v| v.opened.get()), [106]);
}

struct Random {
    step: Value<u32>,
    wide: Value<bool>,
    rows: ListValue<u32>,
}
fn write(seed: u32, out: &mut crate::Out) -> std::fmt::Result {
    for part in 0..seed % 5 {
        let bits = seed / 7 + part * 3;
        let mut styled = match bits % 6 {
            0 => {
                out.push("plain ")?;
                continue;
            }
            1 => out.bold(),
            2 => out.link(bits % 3),
            3 => out.color(theme::DANGER),
            4 => out.underline(),
            _ => out.strikethrough().monospace(),
        };
        write!(styled, "part {bits} ")?;
    }
    Ok(())
}
impl View for Random {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .bind_width(|this| if this.wide.get() { 300. } else { 90. })
            .show(|ui| {
                ui.text(|this, out| write(this.step.get(), out)).wrap();
                ui.text(|this, out| write(this.step.get() / 2, out))
                    .width(80.);
                ui.each(&self.rows, |ui| {
                    ui.text(|_, row, out| write(**row, out));
                });
            });
    }
}
#[test]
fn a_changed_text_looks_like_a_new_one() {
    let view = Entity::new(Random {
        step: Value::new(0),
        wide: Value::new(false),
        rows: ListValue::from(vec![1, 2, 3]),
    });
    let mut t = Test::of(&view, [320., 300.]);
    for step in 0..400u32 {
        view.peek(|v| {
            v.step.set(step * 37 % 211);
            if step % 5 == 0 {
                v.wide.update(|w| *w = !*w);
            }
            v.rows.set((step % 3) as usize, step * 13 % 97);
        });
        t.frame();
        t.compare_with_new(&format!("step {step}"));
    }
}
#[test]
fn a_text_without_spans_is_stored_as_before() {
    let mut out = crate::Out::default();
    out.push("a").unwrap();
    out.bold().push("").unwrap();
    assert!(out.words().spans().is_empty());
    out.bold().push("b").unwrap();
    out.bold().push("c").unwrap();
    out.push("d").unwrap();
    let words = out.words();
    assert_eq!(words.as_str(), "abcd");
    let ends: Vec<_> = words
        .spans()
        .iter()
        .map(|s| (s.end(), s.is_bold()))
        .collect();
    assert_eq!(ends, [(1, false), (3, true)]);
}
#[test]
fn a_text_that_did_not_change_is_not_drawn_again() {
    let mut t = Test::new(Page::default());
    t.frame();
    t.view.peek(|v| v.count.update(|c| *c = 0));
    assert_eq!(t.frame().texts, 0);
}

/// A text in one style, from a span and from the element.
struct OneStyle(bool);
impl View for OneStyle {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let is_span = self.0;
        for (width, wraps) in [(200., false), (40., false), (60., true)] {
            let text = ui.text(move |_, out| match is_span {
                true => out.bold().color(theme::DANGER).push("one style, "),
                false => out.push("one style, "),
            });
            let text = text.width(width);
            let text = if wraps { text.wrap() } else { text };
            let text = text.text_align(crate::Align::Center);
            if !is_span {
                text.font_weight(700).color(theme::DANGER);
            }
        }
    }
}
#[test]
fn a_text_in_one_style_looks_like_a_label_with_it() {
    let picture = |is_span| {
        let view = Entity::new(OneStyle(is_span));
        let mut t = TestUi::with_engine(&view, [220., 120.], crate::engine::tests::engine());
        t.picture(2.)
    };
    let [span, label] = [true, false].map(picture);
    assert_eq!(span.size, label.size);
    assert!(span.pixels == label.pixels, "the pictures differ");
}
