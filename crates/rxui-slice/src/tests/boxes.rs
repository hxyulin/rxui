//! Gradients, borders on some sides, and shadows of texts.
use super::{Test, logged};
use crate::{
    Entity, Gradient, Shadow, Ui, Value, View,
    scene::{Instance, Paint},
    theme,
};

struct Page {
    step: Value<u32>,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let step = self.step.get();
        let color = |on: bool| if on { theme::ACCENT } else { theme::DANGER };
        ui.label("gradient")
            .width(100.)
            .height(20.)
            .background(Gradient::down(theme::RAISED, theme::SURFACE))
            .hover_background(theme::ROW_HOVER)
            .border((step % 3) as f32)
            .border_color(theme::BORDER);
        let label = ui.label("either").width(100.).height(20.);
        match step % 4 {
            0 => label.background(Gradient::right(color(step > 8), theme::SURFACE)),
            1 => label.background(color(step > 8)),
            2 => label
                .background(Gradient::down(theme::SURFACE, theme::RAISED))
                .background(color(true)),
            _ => label,
        };
        let row = ui
            .label("sides")
            .width(100.)
            .height(20.)
            .border_color(theme::DIVIDER);
        match step % 5 {
            0 => row.border_bottom(1.),
            1 => row.border_top(2.).border_left(1.).border_right(3.),
            2 => row.border_bottom(1.).border(2.),
            3 => row.border(2.).border_bottom(1.),
            _ => row,
        };
        let text = ui.text(|this, out| {
            out.number(f64::from(this.step.get()), 0)?;
            out.underline().push("line")
        });
        match step % 3 {
            0 => text.text_shadow(theme::TEXT_SHADOW),
            1 => text.shadow(theme::POPOVER_SHADOW),
            _ => text,
        };
    }
}
/// The instances of an element.
fn shapes(t: &mut Test<Page>, text: &str) -> Vec<Instance> {
    t.frame();
    let room = t.window.tree.rooms[t.find(text) as usize];
    let all = (room.at..room.at + room.len).map(|at| t.screen_instance(at));
    all.filter(|i| i.space_kind >> 24 != 0).collect()
}
fn kinds(all: &[Instance]) -> Vec<u32> {
    all.iter()
        .map(|i| i.space_kind >> 24)
        .filter(|k| *k != 3)
        .collect()
}
fn page(step: u32) -> Test<Page> {
    Test::new(Page {
        step: Value::new(step),
    })
}

#[test]
fn a_gradient_has_its_border_above_and_ends_under_the_pointer() {
    let mut t = page(1);
    let all = shapes(&mut t, "gradient");
    assert_eq!(kinds(&all), [9, 1]);
    assert_eq!(
        [all[0].color, all[0].border_color],
        [theme::RAISED, theme::SURFACE]
    );
    assert_eq!(
        (all[0].border, all[1].color, all[1].border),
        (0., Paint::NONE, 1.)
    );
    t.window.pointer_moved([50., 10.]);
    let all = shapes(&mut t, "gradient");
    assert_eq!(kinds(&all), [1]);
    assert_eq!(all[0].color, theme::ROW_HOVER);
    // A color that comes later replaces a gradient, and the other way round.
    assert_eq!(kinds(&shapes(&mut page(2), "either")), [1]);
    let all = shapes(&mut page(4), "either");
    assert_eq!((kinds(&all), all[0].border), (vec![9], 1.));
}
#[test]
fn each_side_has_its_border() {
    let rects = |step| {
        let mut t = page(step);
        let [left, top, ..] = t.rect(t.find("sides"));
        let all = shapes(&mut t, "sides")
            .into_iter()
            .filter(|i| i.space_kind >> 24 == 1);
        let rects = all.map(|i| {
            let [x, y, w, h] = i.rect;
            [x - left, y - top, w, h]
        });
        rects.collect::<Vec<_>>()
    };
    assert_eq!(rects(0), [[0., 19., 100., 1.]]);
    // Those at the left and right end below the one at the top.
    assert_eq!(
        rects(1),
        [[0., 2., 1., 18.], [0., 0., 100., 2.], [97., 2., 3., 18.]]
    );
    // The last call counts.
    assert_eq!(rects(2), [[0., 0., 100., 20.]]);
    assert_eq!(rects(3), [[0., 19., 100., 1.]]);
}
#[test]
fn a_border_on_one_side_beside_a_round_corner_is_reported() {
    struct Round;
    impl View for Round {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            // A tab: its line is where the corners are square.
            ui.block()
                .width(9.)
                .height(9.)
                .border_bottom(1.)
                .radii([4., 4., 0., 0.]);
            ui.block()
                .width(40.)
                .height(9.)
                .border_bottom(1.)
                .border_color(theme::BORDER)
                .radius(3.);
        }
    }
    logged();
    let t = Test::new(Round);
    assert_eq!(logged().len(), usize::from(cfg!(debug_assertions)));
    let all = t.screen.shown();
    assert_eq!(all.last().unwrap().rect, [3., 17., 34., 1.]);
}
#[test]
fn shadows_of_a_text_are_below_all_its_letters() {
    let mut t = page(3);
    let all = shapes(&mut t, "3line");
    let shadow = |i: &&Instance| i.color == theme::TEXT_SHADOW.color;
    let count = all.iter().filter(shadow).count();
    // Five letters and the line.
    assert_eq!((count, all.len()), (6, 12));
    assert!(all[..6].iter().all(|i| shadow(&i)) && !all[6..].iter().any(|i| shadow(&i)));
    // A shadow of the box replaces it.
    let all = shapes(&mut page(4), "4line");
    assert_eq!((kinds(&all), all.len()), (vec![2, 1], 7));
}
#[test]
fn a_changed_box_looks_like_a_new_one() {
    let view = Entity::new(Page {
        step: Value::new(0),
    });
    let mut t = Test::of(&view, [300., 200.]);
    for step in 0..200u32 {
        view.peek(|v| v.step.set(step * 37 % 61));
        t.window.rebuild();
        t.frame();
        t.compare_with_new(&format!("step {step}"));
    }
}
#[test]
fn a_shadow_needs_no_letter() {
    struct Empty;
    impl View for Empty {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.label("")
                .text_shadow(Shadow::new(Paint::rgba(0, 0, 0, 255)));
        }
    }
    assert_eq!(Test::new(Empty).screen.shown(), []);
}
