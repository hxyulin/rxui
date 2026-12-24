use crate::testing::{FixedMeasure, TestUi};
use crate::*;
use std::{cell::RefCell, rc::Rc};

type Seen = Rc<RefCell<Vec<Option<AnchorBounds>>>>;
/// Shows a line under the anchor, and logs what every evaluation saw.
struct Marker {
    anchor: AnchorHandle,
    seen: Seen,
}
impl View for Marker {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let bounds = self.anchor.bounds(cx);
        self.seen.borrow_mut().push(bounds);
        column().children(bounds.map(|b| {
            let line = column().key("line").absolute().size(b.full.width, 2.);
            line.left(b.full.x).top(b.full.y + b.full.height)
        }))
    }
}
struct Page {
    anchor: AnchorHandle,
    marker: Option<Entity<Marker>>,
    shown: bool,
    inert: bool,
    unrelated: u32,
    clicked: Option<AnchorBounds>,
}
impl View for Page {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let target = button(format!("{}", self.unrelated))
            .key("target")
            .size(60., 30.)
            .inert(self.inert)
            .anchor_handle(self.anchor.clone())
            .on_click(cx.listener(|page, _, cx| page.clicked = page.anchor.bounds(cx)));
        stack()
            .size(200., 100.)
            .children(self.marker.clone())
            .child(
                column()
                    .key("list")
                    .size(200., 100.)
                    .scroll_y()
                    .child(column().size(10., 80.).flex_shrink(0.))
                    .children(self.shown.then_some(target))
                    .child(column().size(10., 300.).flex_shrink(0.)),
            )
    }
}
fn page() -> (TestUi<Page, FixedMeasure>, Seen) {
    page_with(AnchorHandle::new())
}
fn page_with(anchor: AnchorHandle) -> (TestUi<Page, FixedMeasure>, Seen) {
    let seen = Seen::default();
    let page = Page {
        anchor: anchor.clone(),
        marker: None,
        shown: true,
        inert: false,
        unrelated: 0,
        clicked: None,
    };
    let mut test = TestUi::with_measure([200, 100], page, FixedMeasure).unwrap();
    let marker = Marker {
        anchor,
        seen: seen.clone(),
    };
    let marker = test.runtime().update(|cx| cx.new(|_| marker));
    update(&mut test, |page| page.marker = Some(marker));
    (test, seen)
}
fn update(test: &mut TestUi<Page, FixedMeasure>, edit: impl FnOnce(&mut Page)) {
    let entity = test.entity().clone();
    test.runtime()
        .update(|cx| entity.update(cx, |page, _| edit(page)));
    test.settle().unwrap();
}
fn bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds {
    Bounds {
        x,
        y,
        width,
        height,
    }
}
fn last(seen: &Seen) -> Option<AnchorBounds> {
    seen.borrow_mut().drain(..).next_back().expect("evaluated")
}

#[test]
fn a_view_follows_the_bounds_of_an_anchor() {
    let (mut test, seen) = page();
    let found = last(&seen).unwrap();
    assert_eq!(found.full, bounds(0., 80., 60., 30.));
    assert_eq!(found.visible, bounds(0., 80., 60., 20.));
    let line = test.element("line").unwrap().unwrap().bounds;
    assert_eq!(line, bounds(0., 110., 60., 2.));

    // An update that moves nothing does not concern the reader.
    update(&mut test, |page| page.unrelated += 1);
    assert!(seen.borrow().is_empty());

    test.wheel([100., 50.], [0., 30.]).unwrap();
    test.settle().unwrap();
    let found = last(&seen).unwrap();
    assert_eq!(found.full, bounds(0., 50., 60., 30.));
    assert_eq!(found.visible, found.full);

    // A listener reads the same.
    test.click("target").unwrap();
    assert_eq!(test.read(|page| page.clicked), Some(found));
}
#[test]
fn an_anchor_that_does_not_show_has_no_bounds() {
    let (mut test, seen) = page();
    test.wheel([100., 50.], [0., 200.]).unwrap();
    test.settle().unwrap();
    assert_eq!(last(&seen), None);
    test.wheel([100., 50.], [0., -200.]).unwrap();
    test.settle().unwrap();
    assert!(last(&seen).is_some());

    update(&mut test, |page| page.inert = true);
    assert_eq!(last(&seen), None);
    update(&mut test, |page| page.inert = false);
    assert!(last(&seen).is_some());

    update(&mut test, |page| page.shown = false);
    assert_eq!(last(&seen), None);
    assert!(test.element("line").unwrap().is_none());
}
#[test]
fn each_window_sees_its_own_anchor() {
    let anchor = AnchorHandle::new();
    let (mut first, seen_first) = page_with(anchor.clone());
    let (mut second, seen_second) = page_with(anchor);
    seen_first.borrow_mut().clear();
    second.wheel([100., 50.], [0., 30.]).unwrap();
    second.settle().unwrap();
    assert_eq!(last(&seen_second).unwrap().full.y, 50.);
    first.settle().unwrap();
    assert!(seen_first.borrow().is_empty());
    drop(second);
    update(&mut first, |page| page.shown = false);
    assert_eq!(last(&seen_first), None);
}

/// Moves the element it reads.
struct Loop(AnchorHandle);
impl View for Loop {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let y = self.0.bounds(cx).map_or(0., |b| b.full.y + 1.);
        let target = column().size(10., 10.).anchor_handle(self.0.clone());
        column().size(100., 100.).padding(y).child(target)
    }
}
#[test]
fn a_view_that_moves_the_element_it_reads_is_reported() {
    let page = Loop(AnchorHandle::new());
    let mut test = TestUi::with_measure([100, 100], page, FixedMeasure).unwrap();
    assert!(matches!(test.settle(), Err(UiError::UnstableControlLayout)));
}
