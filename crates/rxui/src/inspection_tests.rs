use super::*;
use crate::{
    FixedMeasure, IntoElement, TestUi, TextChangeEvent, ViewContext, button, column, label, row,
    text_input,
};

/// A clipping toolbar that is 100 wide, an input and a container.
struct App {
    updates: u32,
}
impl View for App {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column()
            .key("root")
            .size(400., 200.)
            .child(
                row()
                    .key("toolbar")
                    .size(100., 40.)
                    .clip()
                    .child(
                        button("Save")
                            .key("save")
                            .size(60., 20.)
                            .margin(4.)
                            .padding_x(6.)
                            .padding_y(2.),
                    )
                    .child(button("Undo").key("undo").size(60., 20.).disabled(true)),
            )
            .child(
                text_input("private")
                    .key("name")
                    .accessibility_label("Name")
                    .on_change(cx.listener(|_, _: &TextChangeEvent, _| {})),
            )
            .child(
                cx.container_width(|w| w, |this, _, _| label(this.updates.to_string()))
                    .key("box"),
            )
            .child(
                column()
                    .key("list")
                    .height(50.)
                    .scroll_y()
                    .children((0..10).map(|i| label("row").key(i))),
            )
    }
}
fn app() -> TestUi<App, FixedMeasure> {
    TestUi::with_measure([400, 200], App { updates: 0 }, FixedMeasure).unwrap()
}
fn by_key<'a>(inspection: &'a Inspection, key: &str) -> &'a InspectedElement {
    let key = Some(Key::from(key));
    let mut elements = inspection.elements.iter();
    elements.find(|element| element.key == key).unwrap()
}

#[test]
fn an_inspection_describes_the_tree_without_the_inspector() {
    fn is_plain_data<T: Clone + Send + Sync + 'static>(_: &T) {}
    let mut test = app();
    test.click("name").unwrap();
    test.wheel([50., 100.], [0., 10.]).unwrap();
    let inspection = test.inspect(Some([90., 10.])).unwrap();
    is_plain_data(&inspection);

    assert_eq!(inspection.viewport, [400., 200.]);
    let find = |key| by_key(&inspection, key);
    let save = find("save");
    assert_eq!(
        (save.kind, save.role),
        (ElementType::Button, Some(SemanticRole::Button))
    );
    assert_eq!((save.name.as_deref(), save.disabled), (Some("Save"), false));
    let b = save.bounds;
    assert_eq!([b.x, b.y, b.width, b.height], [4., 4., 60., 20.]);
    assert_eq!(save.visible_bounds, Some(b));
    assert_eq!((save.padding, save.margin), ([2., 6., 2., 6.], [4.; 4]));
    assert_eq!(save.parent, Some(find("toolbar").id));

    let undo = find("undo");
    assert_eq!(undo.visible_bounds.unwrap().width, 32.);
    assert_eq!(
        inspection.problems,
        [(undo.id, LayoutProblem::CutOff([28., 0.]))]
    );
    // A disabled control still covers what is below it.
    assert_eq!(inspection.pointer_target, Some(undo.id));
    assert!(undo.disabled);

    let name = find("name");
    assert_eq!(inspection.focus, Some(name.id));
    assert_eq!(name.name.as_deref(), Some("Name"));
    assert!(!format!("{inspection:?}").contains("private"));

    let list = find("list");
    assert_eq!(
        (list.scroll_offset, list.scroll_range[1] > 100.),
        ([0., 10.], true)
    );
    let container = find("box");
    assert!(container.view.unwrap().ends_with("::App"));
    assert_eq!(container.container_builds, Some(1));

    // Parents come first.
    for (index, element) in inspection.elements.iter().enumerate() {
        let before = &inspection.elements[..index];
        let parent = |parent| before.iter().any(|e| e.id == parent);
        assert!(element.parent.is_none_or(parent));
    }

    let app = test.entity().clone();
    test.runtime()
        .update(|cx| app.update(cx, |app, _| app.updates += 1));
    let updated = test.inspect(None).unwrap();
    assert_eq!(by_key(&updated, "box").container_builds, Some(2));
    assert_eq!(updated.pointer_target, None);
}

#[test]
fn frames_are_recorded_while_the_inspector_is_enabled_but_closed() {
    let mut test = app();
    test.prepare().unwrap();
    assert_eq!(test.ui().inspect(None).frames, []);
    test.parts().1.enable_inspector();
    let app = test.entity().clone();
    test.runtime()
        .update(|cx| app.update(cx, |app, _| app.updates += 1));
    test.prepare().unwrap();
    // Not painted yet.
    assert_eq!(test.ui().inspect(None).frames, []);
    let recorder = test.ui().inspector.recorder.as_ref().unwrap();
    recorder.painted.set(Some(Instant::now()));
    let frames = test.ui().inspect(None).frames;
    assert_eq!((frames.len(), frames[0].evaluations), (1, 2));
    // Closed, it asks for no frame of its own.
    assert!(!test.ui().is_animating());
    test.prepare().unwrap();
    assert_eq!(test.ui().inspect(None).frames, frames);
}

/// Scroll areas and containers with and without the mistakes that hide content.
struct Mistakes;
impl View for Mistakes {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let rows = || column().children((0..30).map(|i| label("row").key(i)));
        let list = |key: &'static str| column().key(key).scroll_y();
        row()
            .size(800., 400.)
            // Told not to shrink, so it grows to its content, past the window.
            .child(
                column()
                    .fill_height()
                    .child(list("rigid").flex_shrink(0.).child(rows())),
            )
            // Inside a column that grows to its content.
            .child(
                column()
                    .fill_height()
                    .child(column().child(list("in-grown").child(rows()))),
            )
            // Taller than its parent, but inside the window.
            .child(
                column()
                    .height(40.)
                    .child(list("fixed").height(100.).child(label("row"))),
            )
            .child(
                column()
                    .fill_height()
                    .child(list("fits").child(rows()))
                    .child(list("short").child(label("row"))),
            )
            // Another scroll area reaches the rest.
            .child(column().fill_height().scroll_y().child(list("nested").flex_shrink(0.).child(rows())))
            .child(
                column()
                    .align_self(taffy::AlignSelf::START)
                    .width(100.)
                    .child(cx.container_size(|s| s, |_, _, _| column()).key("flat"))
                    .child(cx.container_width(|w| w, |_, _, _| column()).key("empty"))
                    .child(cx.container_width(|w| w, |_, _, _| label("x")).key("shown")),
            )
            .child(row().child(cx.container_width(|w| w, |_, _, _| label("x")).key("thin")))
    }
}
#[test]
fn it_reports_stuck_scroll_areas_and_collapsed_containers() {
    let mut test = TestUi::with_measure([800, 400], Mistakes, FixedMeasure).unwrap();
    let inspection = test.inspect(None).unwrap();
    let found: Vec<_> = inspection
        .problems
        .iter()
        .map(|(id, problem)| {
            (
                inspection.element(*id).unwrap().key.clone().unwrap(),
                *problem,
            )
        })
        .collect();
    let expected = [
        ("rigid", LayoutProblem::CannotScroll),
        ("in-grown", LayoutProblem::CannotScroll),
        ("fixed", LayoutProblem::CannotScroll),
        ("flat", LayoutProblem::NoHeight),
        ("thin", LayoutProblem::NoWidth),
    ];
    assert_eq!(
        found,
        expected.map(|(key, problem)| (Key::from(key), problem))
    );
}

#[test]
fn dropped_frames_count_missed_display_intervals() {
    let ms = Duration::from_millis;
    for (busy, gap, expected) in [
        (3, None, 0),
        (25, None, 2),
        (3, Some(10), 0),
        (3, Some(14), 0),
        (3, Some(31), 2),
        (25, Some(28), 2),
        // The window was hidden.
        (3, Some(5_000), 0),
    ] {
        let gap = gap.map(ms);
        assert_eq!(dropped(ms(busy), gap, ms(10)), expected, "{busy} {gap:?}");
    }
}

#[cfg(all(feature = "native", unix))]
#[test]
fn recorded_frames_are_counted_on_when_old_ones_are_dropped() {
    let mut recorder = Recorder::new([0; 4], 0);
    recorder.kept = 3;
    let paint = |recorder: &mut Recorder, layout| {
        recorder.worked = true;
        recorder.add(Phase::Layout, Duration::from_millis(layout));
        recorder.painted.set(Some(Instant::now()));
    };
    let layouts = |frames: Vec<FrameTimes>| -> Vec<_> {
        frames.iter().map(|f| f.layout.as_millis()).collect()
    };
    for layout in 1..=5 {
        recorder.begin();
        paint(&mut recorder, layout);
    }
    // Three finished ones and the last, which nothing has closed yet.
    let (frames, next) = recorder.frames_since(0);
    assert_eq!((layouts(frames), next), (vec![2, 3, 4, 5], 5));
    assert!(recorder.frames_since(next).0.is_empty());
    assert!(recorder.frames_since(u64::MAX).0.is_empty());
    recorder.begin();
    paint(&mut recorder, 6);
    let (frames, next) = recorder.frames_since(next);
    assert_eq!((layouts(frames), next), (vec![6], 6));
}
#[cfg(all(feature = "native", unix))]
#[test]
fn a_paused_recorder_ignores_a_screenshot() {
    let mut test = app();
    test.parts().1.record_frames(10);
    test.ui().pause_recording(true);
    assert!(test.ui().inspector.clock().is_none());
    test.ui().inspector.painted();
    assert!(test.ui().frames_since(0).0.is_empty());
    test.ui().pause_recording(false);
    assert!(test.ui().inspector.clock().is_some());
}
