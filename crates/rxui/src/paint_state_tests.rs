use crate::testing::{FixedMeasure, TestUi};
use crate::*;
use std::{cell::Cell, rc::Rc};

struct Page {
    title: &'static str,
    hidden: u32,
    chart: Chart,
    image: Option<Image>,
}
/// Paints shared samples, which only `total` tells apart.
#[derive(Clone)]
struct Chart {
    samples: Rc<Cell<u32>>,
    total: u32,
    constant: bool,
}
impl PartialEq for Chart {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.samples, &other.samples)
    }
}
impl CustomElement for Chart {
    type State = ();
    fn paint_eq(&self, previous: &Self) -> bool {
        self.constant && self.total == previous.total
    }
}
impl View for Page {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column()
            .width(200.)
            .height(100.)
            .scroll_y()
            .key("page")
            .child(label(self.title))
            .child(
                button("Go")
                    .key("go")
                    .on_click(cx.listener(|page, _, _| page.hidden += 1)),
            )
            .child(text_input("text").key("input").accessibility_label("Name"))
            .child(custom(self.chart.clone()).width(20.).height(300.))
            .children(
                self.image
                    .clone()
                    .map(|image| crate::image(image).width(8.).height(8.)),
            )
    }
}
fn page() -> TestUi<Page, FixedMeasure> {
    let page = Page {
        title: "One",
        hidden: 0,
        chart: Chart {
            samples: Rc::default(),
            total: 0,
            constant: true,
        },
        image: None,
    };
    let mut test = TestUi::with_measure([200, 100], page, FixedMeasure).unwrap();
    test.settle().unwrap();
    test
}
/// Whether `act` changes what the page paints.
fn repaints(
    test: &mut TestUi<Page, FixedMeasure>,
    act: impl FnOnce(&mut TestUi<Page, FixedMeasure>),
) -> bool {
    test.settle().unwrap();
    let before = test.parts().1.paint_revision();
    assert_eq!(
        test.parts().1.paint_revision(),
        before,
        "reading is not a change"
    );
    act(test);
    test.settle().unwrap();
    test.parts().1.paint_revision() != before
}
fn update(test: &mut TestUi<Page, FixedMeasure>, edit: impl FnOnce(&mut Page)) -> bool {
    repaints(test, |test| {
        let entity = test.entity().clone();
        (test.runtime()).update(|cx| entity.update(cx, |page, _| edit(page)));
    })
}

#[test]
fn an_evaluation_repaints_only_if_the_description_differs() {
    let mut test = page();
    let evaluations = test.ui().stats().component_evaluations;
    assert!(!update(&mut test, |page| page.hidden += 1));
    assert!(test.ui().stats().component_evaluations > evaluations);
    assert!(update(&mut test, |page| page.title = "Two"));
}
#[test]
fn a_custom_element_decides_whether_it_paints_the_same() {
    let mut test = page();
    assert!(!update(&mut test, |page| page.chart.samples.set(1)));
    assert!(update(&mut test, |page| page.chart.total = 1));
    update(&mut test, |page| page.chart.constant = false);
    assert!(update(&mut test, |_| {}));
}
#[test]
fn input_repaints_what_it_changes() {
    let mut test = page();
    let go = test.element("go").unwrap().unwrap().bounds;
    let over = [go.x + 2., go.y + 2.];
    let moved = |at| {
        move |test: &mut TestUi<_, _>| {
            test.pointer(PointerEvent::Moved(at)).unwrap();
        }
    };
    assert!(repaints(&mut test, moved(over)));
    assert!(!repaints(&mut test, moved([over[0] + 1., over[1]])));
    assert!(repaints(&mut test, |test| {
        test.wheel(over, [0., 20.]).unwrap();
    }));
    assert!(repaints(&mut test, |test| {
        test.wheel(over, [0., -20.]).unwrap();
    }));
    assert!(repaints(&mut test, |test| {
        test.click("input").unwrap();
    }));
    let caret = |on| {
        move |test: &mut TestUi<_, _>| {
            test.parts().1.set_caret_visible(on);
        }
    };
    assert!(repaints(&mut test, caret(false)));
    assert!(!repaints(&mut test, caret(false)));
    assert!(repaints(&mut test, |test| {
        test.text_input(TextInputEvent::SelectAll).unwrap();
    }));
}
#[test]
fn a_theme_and_a_size_repaint() {
    let mut test = page();
    assert!(repaints(&mut test, |test| {
        test.parts().1.set_theme(Theme::high_contrast()).unwrap();
    }));
    assert!(!repaints(&mut test, |test| test.resize([200, 100])));
}
#[test]
fn pixels_of_an_image_are_constant() {
    let mut test = page();
    let image = Image::from_rgba8(1, 1, vec![255; 4]).unwrap();
    assert!(update(&mut test, |page| page.image = Some(image)));
    assert!(!update(&mut test, |_| {}));
}
