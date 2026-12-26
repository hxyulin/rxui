//! Icons in the layout, on the screen and for assistive technology.
use super::Test;
use crate::{Density, Entity, Icon, ListValue, Role, TestUi, Ui, Value, View, theme, tree::Kind};

struct Page {
    icon: Value<Option<Icon>>,
    rows: ListValue<bool>,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.icon(Icon::SEARCH);
        ui.icon(Icon::STAR).size(30.).color(theme::WARNING);
        ui.icon(Icon::INFO).accessibility_label("About");
        ui.button("save").leading_icon(Icon::SAVE);
        ui.button("more").trailing_icon(&self.icon);
        ui.label("both")
            .leading_icon(Icon::FILE)
            .trailing_icon(Icon::X);
        ui.icon_button(Icon::X, "Close");
        ui.label("this wraps")
            .leading_icon(Icon::CHECK)
            .wrap()
            .width(64.);
        ui.each(&self.rows, |ui| {
            ui.icon(None).bind_icon(|_, open| match **open {
                true => Icon::CHEVRON_DOWN,
                false => Icon::CHEVRON_RIGHT,
            });
        });
    }
}
fn page() -> Entity<Page> {
    Entity::new(Page {
        icon: Value::new(None),
        rows: ListValue::from([true, false]),
    })
}
/// Left, top, width and height of an icon on the screen.
fn place(t: &Test<Page>, icon: Icon) -> [f32; 4] {
    let glyph = char::from_u32(0xe000 + Icon::code(Some(icon))).unwrap();
    let shown = t.screen.shown();
    let mut all = shown.iter().filter(|s| s.glyph == glyph);
    all.next_back().expect("the icon is visible").rect
}

#[test]
fn input_icons_stay_in_place_when_the_text_changes_and_scrolls() {
    struct Search {
        text: Value<String>,
        icon: Value<Option<Icon>>,
    }
    impl View for Search {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.text_input(&self.text)
                .width(140.)
                .leading_icon(&self.icon)
                .trailing_icon(Icon::STAR)
                .placeholder("Find");
        }
    }
    let mut t = Test::new(Search {
        text: Value::default(),
        icon: Value::new(Some(Icon::SEARCH)),
    });
    let first = |t: &Test<Search>| {
        t.screen
            .shown()
            .into_iter()
            .find(|s| s.glyph == 'F')
            .unwrap()
            .rect[0]
    };
    let icons = |t: &Test<Search>| {
        [Icon::SEARCH, Icon::STAR].map(|icon| {
            let glyph = char::from_u32(0xe000 + Icon::code(Some(icon))).unwrap();
            t.screen
                .shown()
                .into_iter()
                .find(|s| s.glyph == glyph)
                .unwrap()
                .rect
        })
    };
    let bounds = icons(&t);
    assert_eq!(first(&t), bounds[0][0] + 16. + 6.);
    t.view.peek(|v| v.text.set("Find".to_owned()));
    t.frame();
    let left = first(&t);
    t.view.peek(|v| v.icon.set(None));
    t.frame();
    assert_eq!(first(&t), left - 22.);
    t.compare_with_new("the icon disappeared");
    t.view.peek(|v| v.icon.set(Some(Icon::SEARCH)));
    t.click("Find");
    t.window
        .text_committed("a long entry that scrolls beyond the field");
    t.frame();
    assert_eq!(bounds, icons(&t));
    let caret = t
        .screen
        .shown()
        .into_iter()
        .find(|s| s.color == theme::CARET)
        .unwrap();
    assert!(caret.rect[0] > left && caret.rect[0] < bounds[1][0]);
}

#[test]
fn icons_are_beside_the_middle_of_the_first_line() {
    let mut t = Test::of(&page(), [400., 600.]);
    let save = t.rect(t.find("save"));
    // Balanced in the tests: 14 points, half as wide, with 12 at each side.
    assert_eq!(save[2], 12. + 16. + 6. + 28. + 12.);
    let icon = place(&t, Icon::SAVE);
    assert_eq!(icon, [save[0] + 12., save[1] + 6., 16., 16.]);
    let more = t.rect(t.find("more"));
    assert_eq!(more[2], 52.);
    t.view.peek(|p| p.icon.set(Some(Icon::CHEVRON_DOWN)));
    t.frame();
    t.compare_with_new("an icon came");
    let more = t.rect(t.find("more"));
    assert_eq!(more[2], 74.);

    let both = t.rect(t.find("both"));
    assert_eq!(both[2..], [16. + 6. + 28. + 6. + 16., 20.]);
    assert_eq!(place(&t, Icon::FILE), [both[0], both[1] + 2., 16., 16.]);
    let close = t.rect(t.kind(Kind::Button));
    assert_eq!(close[3], 28.);
    // Six letters fit beside the icon.
    assert_eq!(t.rect(t.find("this wraps"))[3], 40.);
    assert_eq!(place(&t, Icon::STAR)[2..], [30., 30.]);
}
#[test]
fn icons_follow_the_density_and_their_rows() {
    let mut t = Test::of(&page(), [400., 600.]);
    let x = place(&t, Icon::CHEVRON_RIGHT);
    assert!(x[1] > place(&t, Icon::CHEVRON_DOWN)[1]);
    t.view.update(|_, cx| cx.set_density(Density::Compact));
    t.frame();
    assert_eq!(place(&t, Icon::SEARCH)[2..], [14., 14.]);
    t.compare_with_new("compact");
}
#[test]
fn only_named_icons_are_for_screen_readers() {
    let t = TestUi::of(&page(), [400., 600.]);
    assert_eq!(t.unnamed(), []);
    assert!(t.has((Role::Image, "About")));
    assert!(t.has((Role::Button, "Close")));
}
