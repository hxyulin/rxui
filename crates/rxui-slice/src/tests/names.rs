//! What handles, lists and colors promise.
use crate::{
    Canvas, Color, Derived, DerivedList, ListValue, MultiSelection, Role, Row, Selection, Stroke,
    TestUi, Ui, Value, View,
};

#[test]
fn handles_are_equal_if_they_are_the_same() {
    let (a, b) = (Value::new(1), Value::new(1));
    assert!(a == a.clone() && a != b);
    let twice: Derived<i32> = a.derive(|a| a * 2);
    assert!(twice == twice.clone() && twice != a.derive(|a| a * 2));
    let (list, other) = (ListValue::from([1]), ListValue::from([1]));
    assert!(list == list.clone() && list != other);
    // So a struct with handles can be compared, for `ui.switch` and `ui.dialog`.
    #[derive(Clone, PartialEq)]
    struct Draft(Value<i32>, ListValue<i32>);
    assert!(Draft(a.clone(), list.clone()) == Draft(a, list.clone()));
    assert!(Draft(b.clone(), list) != Draft(b, other));
}

struct Names(ListValue<String>, Selection);
impl View for Names {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.list(&self.0, 20., |ui| {
            _ = ui.text(|_, name, out| out.push(name))
        })
        .selection(&self.1);
    }
}
#[test]
fn an_undone_removal_brings_back_the_same_row() {
    let names = ListValue::from(["a", "b", "c"].map(String::from));
    let mut t = TestUi::new(Names(names.clone(), Selection::new()), [200., 200.]);
    t.click("b");
    let row = names.get(1).unwrap();
    let id = Row::id(&row);
    let gone = names.take(id).unwrap();
    assert!(names.take(id).is_none() && names.position(id).is_none());
    // A new row cannot get the place of one that somebody still has.
    names.push("d".into());
    t.settle();
    assert!(!t.has("b"));
    assert_eq!(names.insert_row(1, gone), id);
    t.settle();
    let texts = |list: &ListValue<String>| {
        list.with(|rows| {
            rows.iter()
                .map(|r| (**r).clone())
                .collect::<Vec<_>>()
                .join("")
        })
    };
    assert_eq!(
        (texts(&names), names.position(id)),
        ("abcd".into(), Some(1))
    );
    assert!(t.has("b"));
    // A second one gets another ID.
    let copy = names.find(id).unwrap();
    let new = names.insert_row(0, copy);
    assert!(new != id && names.len() == 5);
}
#[test]
fn a_list_is_filled_changed_and_emptied() {
    let list: ListValue<i32> = (0..4).collect();
    list.extend([4, 5]);
    list.retain(|n| n % 2 == 0);
    let id = Row::id(&list.get(1).unwrap());
    assert_eq!(list.update(id, |n| std::mem::replace(n, 20)), Some(2));
    let sum = list.derive(|rows| rows.iter().map(|r| **r).sum::<i32>());
    assert_eq!((sum.get(), list.len()), (24, 3));
    let large: DerivedList<i32> = list.derive_list(|rows| rows.retain(|n| **n > 3));
    assert_eq!((large.len(), large.position(id)), (2, Some(0)));
    list.clear();
    assert!(list.is_empty() && large.is_empty() && ListValue::<i32>::new().is_empty());
    assert_eq!(list.update(id, |n| *n), None);
}
#[test]
fn a_vector_becomes_a_list_by_a_key() {
    let all = Value::new(vec![(1, "a"), (2, "b")]);
    let list = all.derive_list_by(|item| item.0);
    let second = Row::id(&list.get(1).unwrap());
    all.set(vec![(2, "c"), (1, "a")]);
    assert_eq!(list.position(second), Some(0));
    assert_eq!(list.find(second).unwrap().1, "c");
}
#[test]
fn selections_can_be_derived() {
    let list = ListValue::from(["a", "b"]);
    let (one, many) = (Selection::new(), MultiSelection::new());
    let (has_one, count) = (
        one.derive(|row| row.is_some()),
        many.derive(|rows| rows.len()),
    );
    assert_eq!((has_one.get(), count.get()), (false, 0));
    one.select(&list.get(1).unwrap());
    list.with(|rows| rows.iter().for_each(|row| many.toggle(row)));
    assert_eq!((has_one.get(), count.get()), (true, 2));
}

#[test]
fn colors_are_written_in_three_ways() {
    let orange = Color::hex(0xff8800);
    assert_eq!(orange, Color::rgb(255, 136, 0));
    assert_eq!(orange, Color::rgba(255, 136, 0, 255));
    assert_eq!(orange.with_alpha(0.), Color::rgba(255, 136, 0, 0));
    assert_eq!(orange.with_alpha(1.), orange);
}
#[test]
fn a_color_of_the_theme_can_have_a_share_of_its_alpha() {
    use crate::{Theme, theme};
    let theme = Theme::light().with_own_colors([Color::rgba(10, 20, 30, 128)]);
    let own = theme.color(theme::own_color(0));
    let half = theme.color(theme::own_color(0).with_alpha(0.5));
    assert_eq!(own[..3], half[..3]);
    assert!((half[3] - own[3] / 2.).abs() < 0.01, "{own:?} {half:?}");
    let accent = theme::ACCENT.with_alpha(0.3).with_alpha(1.);
    assert_eq!(accent, theme::ACCENT);
}
#[test]
fn an_outline_leaves_its_middle_free() {
    struct Shapes;
    impl View for Shapes {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c: &mut Canvas| {
                let red = Color::rgb(255, 0, 0);
                c.rect([10., 10., 40., 40.], 0., Stroke::new(4., red));
                c.polygon(
                    &[[60., 10.], [90., 10.], [90., 50.], [60., 50.]],
                    Stroke::new(4., red),
                );
                c.fill_rect([110., 10., 40., 40.], 0., red);
            })
            .fill_width()
            .fill_height()
            .accessibility_role(Role::Image);
        }
    }
    let picture = TestUi::new(Shapes, [160., 60.]).picture(1.);
    let is_red = |x: u32, y: u32| picture.pixel([x, y])[0] > 200 && picture.pixel([x, y])[1] < 60;
    assert!(is_red(11, 30) && is_red(30, 11) && !is_red(30, 30));
    assert!(is_red(60, 30) && !is_red(75, 30) && is_red(130, 30));
}
