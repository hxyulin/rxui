use crate::*;
use std::{cell::Cell, rc::Rc};

struct Measure;
impl TextMeasure for Measure {
    fn measure(&mut self, _: ElementId, request: TextRequest<'_>) -> Result<[f32; 2], UiError> {
        Ok([request.text.len() as f32 * 8., 20.])
    }
}
fn prepare<T: View>(runtime: &mut Runtime, ui: &mut Ui<T>, size: [f32; 2]) {
    ui.prepare(runtime, size, &mut Measure).unwrap();
}
fn find<'a, T: View>(ui: &'a Ui<T>, key: &str) -> Option<ElementInfo<'a>> {
    ui.elements().find(|e| e.key == Some(&Key::from(key)))
}
fn width<T: View>(ui: &Ui<T>, key: &str) -> f32 {
    find(ui, key)
        .unwrap_or_else(|| panic!("no element {key}"))
        .bounds
        .width
}

struct HalfWindow(Rc<Cell<usize>>);
impl View for HalfWindow {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        self.0.set(self.0.get() + 1);
        let [width, height] = cx.window_size();
        column().key("half").size(width / 2., height / 2.)
    }
}
struct Parent {
    evaluations: Rc<Cell<usize>>,
    child: Entity<HalfWindow>,
}
impl View for Parent {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        self.evaluations.set(self.evaluations.get() + 1);
        column().child(self.child.clone())
    }
}
#[test]
fn only_views_that_read_the_window_size_follow_it() {
    let (reader, parent) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let mut runtime = Runtime::new();
    let child = runtime.update(|cx| cx.new(|_| HalfWindow(reader.clone())));
    let root = runtime.update(|cx| {
        cx.new(|_| Parent {
            evaluations: parent.clone(),
            child: child.clone(),
        })
    });
    let mut ui = Ui::new(&mut runtime, root).unwrap();
    for (size, evaluations) in [
        ([800., 600.], 1),
        ([800., 600.], 1),
        ([500., 600.], 2),
        ([500., 300.], 3),
        ([500., 300.], 3),
    ] {
        prepare(&mut runtime, &mut ui, size);
        let half = find(&ui, "half").unwrap().bounds;
        assert_eq!([half.width, half.height], size.map(|v| v / 2.));
        assert_eq!((reader.get(), parent.get()), (evaluations, 1));
    }
    // Another placement of the same entity sees its own size, also as a root view.
    let mut second = Ui::new(&mut runtime, child).unwrap();
    prepare(&mut runtime, &mut second, [200., 100.]);
    prepare(&mut runtime, &mut second, [300., 100.]);
    assert_eq!(width(&second, "half"), 150.);
    prepare(&mut runtime, &mut ui, [500., 300.]);
    assert_eq!(width(&ui, "half"), 250.);
}

#[cfg(feature = "rendering")]
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn test_ui_reports_its_size_as_the_window_size() {
    let graphics = pollster::block_on(crate::drawing::GraphicsContext::headless()).unwrap();
    let mut test = TestUi::new(&graphics, [200, 80], HalfWindow(Rc::default())).unwrap();
    assert_eq!(test.element("half").unwrap().unwrap().bounds.width, 100.);
    test.resize([300, 80]);
    assert_eq!(test.element("half").unwrap().unwrap().bounds.width, 150.);
}
