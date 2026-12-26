//! The looks of buttons and inputs.
use super::Test;
use crate::{Key, PointerButton, Ui, View, scene::Color, theme, tree::Kind};

struct Page;
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.button("usual");
        ui.button("primary").primary();
        ui.button("quiet").quiet();
        ui.button("danger").danger();
        // What the application sets wins.
        ui.button("own").primary().background(theme::SUCCESS);
        ui.text_input_with(|_, out| out.push("input"));
    }
}
/// The fill of the element with this text.
fn fill(t: &mut Test<Page>, text: &str) -> Color {
    let [x, y, ..] = t.rect(t.find(text));
    t.frame();
    let shown = t.screen.shown();
    let found = shown.iter().find(|s| s.kind == 1 && s.rect[..2] == [x, y]);
    found.map_or(Color::NONE, |s| s.color)
}

#[test]
fn each_kind_reacts_to_the_pointer_with_its_colors() {
    let mut t = Test::new(Page);
    for (text, colors) in [
        (
            "usual",
            [theme::CONTROL, theme::CONTROL_HOVER, theme::CONTROL_PRESSED],
        ),
        (
            "primary",
            [theme::ACCENT, theme::ACCENT_HOVER, theme::ACCENT_PRESSED],
        ),
        (
            "quiet",
            [Color::NONE, theme::ROW_HOVER, theme::CONTROL_PRESSED],
        ),
        (
            "danger",
            [
                theme::CONTROL,
                theme::DANGER_SUBTLE.with_alpha(0.55),
                theme::DANGER_SUBTLE,
            ],
        ),
        (
            "own",
            [theme::SUCCESS, theme::ACCENT_HOVER, theme::ACCENT_PRESSED],
        ),
    ] {
        let [x, y, w, h] = t.rect(t.find(text));
        assert_eq!(h, 28.);
        assert_eq!(fill(&mut t, text), colors[0], "{text}");
        t.window.pointer_moved([x + w / 2., y + h / 2.]);
        assert_eq!(fill(&mut t, text), colors[1], "{text}");
        t.window.pointer_pressed(PointerButton::Primary);
        assert_eq!(fill(&mut t, text), colors[2], "{text}");
        t.window.pointer_released(PointerButton::Primary);
        t.window.pointer_moved([399., 299.]);
    }
}
#[test]
fn the_keyboard_focus_has_the_color_of_the_theme() {
    let mut t = Test::new(Page);
    t.window.key_pressed(Key::Tab);
    t.frame();
    let e = t.find("usual");
    let room = t.window.tree.rooms[e as usize];
    let shape = t.screen_instance(room.at);
    assert_eq!((shape.border_color, shape.border), (theme::FOCUS, 2.));
    assert_eq!(t.rect(t.kind(Kind::Input))[3], 28.);
}
