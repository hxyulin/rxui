use super::*;
use crate::{
    Bounds, FixedMeasure, IntoElement, Modifiers, PointerInput, TestUi, ViewContext, button,
    column, label, row, text_input,
};
use std::time::Duration;

/// Two buttons in a clipping toolbar that is 100 wide, an input, a container and a
/// drag surface under the right edge, where the panel opens.
#[derive(Default)]
struct App {
    saved: u32,
    moves: u32,
    presses: u32,
    name: String,
}
impl View for App {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column()
            .key("root")
            .size(800., 400.)
            .child(
                row()
                    .key("toolbar")
                    .size(100., 40.)
                    .clip()
                    .child(
                        button("Save")
                            .key("save")
                            .size(60., 20.)
                            .flex_shrink(0.)
                            .margin(4.)
                            .padding_x(6.)
                            .padding_y(2.)
                            .on_click(cx.listener(|this, _, _| this.saved += 1)),
                    )
                    .child(button("Undo").size(60., 20.).flex_shrink(0.).disabled(true)),
            )
            .child(
                text_input(self.name.clone())
                    .key("name")
                    .width(100.)
                    .on_change(cx.listener(|this, e: &crate::TextChangeEvent, _| {
                        this.name = e.value.clone();
                    })),
            )
            .child(
                cx.container_width(|width| width < 200., |_, _, _| label("inside"))
                    .key("box"),
            )
            .child(
                column()
                    .key("surface")
                    .fill_width()
                    .height(100.)
                    .on_pointer_down(cx.listener(|this, e: &PointerInput, _| {
                        this.presses += 1;
                        e.capture_pointer();
                    }))
                    .on_pointer_move(cx.listener(|this, _: &PointerInput, _| this.moves += 1)),
            )
    }
}
type Test = TestUi<App, FixedMeasure>;
fn app() -> Test {
    let mut test = TestUi::with_measure([800, 400], App::default(), FixedMeasure).unwrap();
    test.parts().1.enable_inspector();
    test.prepare().unwrap();
    test
}
fn opened() -> Test {
    let mut test = app();
    press(&mut test, default_shortcut());
    test.prepare().unwrap();
    test
}
fn default_shortcut() -> Shortcut {
    Shortcut::primary("i").shift()
}
fn press<T: View>(test: &mut TestUi<T, FixedMeasure>, shortcut: Shortcut) -> crate::InputResult {
    let KeyChord { key, modifiers } = shortcut.chords()[0].clone();
    test.key(KeyEvent {
        key,
        physical_key: crate::PhysicalKey::KeyI,
        pressed: true,
        repeat: false,
        modifiers,
    })
    .unwrap()
}
fn inspector<T: View>(test: &TestUi<T, FixedMeasure>) -> Option<&Inspector> {
    test.ui().inspector.open.as_deref()
}
/// Reads the panel after preparing.
fn shown<T: View, R>(test: &mut TestUi<T, FixedMeasure>, f: impl FnOnce(&Panel) -> R) -> R {
    test.settle().unwrap();
    let open = test.parts().1.inspector.open.as_mut().unwrap();
    let panel = open.panel.clone();
    open.runtime.update(|cx| f(&panel.read(cx)))
}
fn panel_texts(test: &mut Test) -> Vec<String> {
    test.settle().unwrap();
    let elements = inspector(test).unwrap().ui.elements();
    elements.filter_map(|e| e.text.map(str::to_owned)).collect()
}
fn has(texts: &[String], expected: &[&str]) {
    for text in expected {
        assert!(texts.iter().any(|t| t == text), "{text} in {texts:?}");
    }
}
fn change(test: &mut Test, change: impl FnOnce(&mut Controls)) {
    let open = test.parts().1.inspector.open.as_mut().unwrap();
    open.set_controls(change);
}
fn keyboard(test: &mut Test) {
    let open = test.parts().1.inspector.open.as_mut().unwrap();
    open.set_keyboard(true);
}
fn controls(test: &Test) -> Controls {
    inspector(test).unwrap().controls.get()
}
fn id(test: &mut Test, key: &str) -> Option<ElementId> {
    test.element(key).unwrap().map(|e| e.id)
}
fn plain(key: KeyboardKey) -> Shortcut {
    Shortcut::new(key, Modifiers::default())
}
fn center(b: Bounds) -> [f32; 2] {
    [b.x + b.width / 2., b.y + b.height / 2.]
}
fn at(test: &mut Test, key: &str) -> [f32; 2] {
    center(test.element(key).unwrap().unwrap().bounds)
}
fn panel_at(test: &mut Test, key: &str) -> [f32; 2] {
    test.settle().unwrap();
    let ui = &inspector(test).unwrap().ui;
    let mut elements = ui.elements();
    center(
        elements
            .find(|e| e.key == Some(&key.into()))
            .unwrap()
            .bounds,
    )
}
/// The middle of the first text in the panel that reads so.
fn text_at(test: &mut Test, text: &str) -> [f32; 2] {
    test.settle().unwrap();
    let mut elements = inspector(test).unwrap().ui.elements();
    center(elements.find(|e| e.text == Some(text)).unwrap().bounds)
}
fn click<T: View>(test: &mut TestUi<T, FixedMeasure>, position: [f32; 2]) {
    let (button, modifiers) = (PointerButton::Primary, Modifiers::default());
    test.pointer(PointerEvent::Moved(position)).unwrap();
    for event in [
        PointerEvent::Down {
            position,
            button,
            modifiers,
        },
        PointerEvent::Up {
            position,
            button,
            modifiers,
        },
    ] {
        test.pointer(event).unwrap();
    }
}
fn pick(test: &mut Test, position: [f32; 2]) {
    let button = panel_at(test, "pick");
    click(test, button);
    click(test, position);
}

/// Everything about the content that the inspector must not change.
fn observable(test: &Test) -> (Vec<(ElementId, Bounds)>, Vec<ElementId>, String, UiStats) {
    let ui = test.ui();
    let elements = ui.elements().map(|e| (e.id, e.bounds)).collect();
    let semantics = ui.semantics().map(|n| n.id).collect();
    let focus = format!("{:?} {:?}", ui.focused_element(), ui.semantic_focus());
    (elements, semantics, focus, ui.stats())
}

#[test]
fn the_shortcut_opens_an_inspector_that_leaves_the_content_alone() {
    let mut test = app();
    test.click("name").unwrap();
    test.settle().unwrap();
    let before = observable(&test);
    let result = press(&mut test, default_shortcut());
    assert!(result.changed && result.default_prevented);
    test.settle().unwrap();
    assert!(inspector(&test).is_some());
    let button = panel_at(&mut test, "left");
    click(&mut test, button);
    test.settle().unwrap();
    assert_eq!(before, observable(&test));

    // Typing still reaches the focused input.
    test.text_input(TextInputEvent::Insert("a".into())).unwrap();
    assert_eq!(test.read(|app| app.name.clone()), "a");

    press(&mut test, default_shortcut());
    test.settle().unwrap();
    assert!(inspector(&test).is_none());
}

#[test]
fn it_needs_to_be_enabled() {
    let mut test = TestUi::with_measure([800, 400], App::default(), FixedMeasure).unwrap();
    assert!(!press(&mut test, default_shortcut()).default_prevented);
    let (runtime, ui, _) = test.parts();
    let status = ui.dispatch_command::<ToggleInspector>(runtime).unwrap();
    assert_eq!(status, crate::CommandStatus::Unhandled);
    ui.enable_inspector();
    let status = ui.dispatch_command::<ToggleInspector>(runtime).unwrap();
    assert_eq!(status, crate::CommandStatus::Handled);
    test.prepare().unwrap();
    assert!(inspector(&test).is_some());
}

struct Import;
impl crate::Command for Import {}
struct Importer(u32);
impl View for Importer {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let import = cx.command(Import, |this: &mut Self, _, _| this.0 += 1);
        column().on_command(import)
    }
}
#[test]
fn the_keymap_can_move_it_or_take_its_default_keys() {
    let keymap = crate::Keymap::new();
    let other = Shortcut::new(KeyboardKey::Function(12), Modifiers::default());
    let mut test = TestUi::with_measure([800, 400], Importer(0), FixedMeasure).unwrap();
    test.parts().1.enable_inspector();
    test.prepare().unwrap();
    let mut open_after = |keymap: crate::Keymap, shortcut: Shortcut| {
        test.runtime().update(|cx| cx.set_keymap(keymap));
        let before = inspector(&test).is_some();
        press(&mut test, shortcut);
        test.settle().unwrap();
        (before != inspector(&test).is_some(), test.read(|t| t.0))
    };
    let moved = keymap.clone().bind::<ToggleInspector>(other.clone());
    assert_eq!(open_after(moved.clone(), default_shortcut()), (false, 0));
    assert_eq!(open_after(moved, other.clone()), (true, 0));
    let taken = keymap.clone().bind::<Import>(default_shortcut());
    assert_eq!(open_after(taken.clone(), default_shortcut()), (false, 1));
    let both = taken.bind::<ToggleInspector>(other.clone());
    assert_eq!(open_after(both.clone(), other), (true, 1));
    assert_eq!(open_after(both, default_shortcut()), (false, 2));
    assert_eq!(open_after(keymap, default_shortcut()), (true, 2));
}

#[test]
fn the_close_button_closes_it() {
    let mut test = opened();
    let button = panel_at(&mut test, "close");
    click(&mut test, button);
    assert!(inspector(&test).is_none());
    assert!(!test.ui().is_animating());
}

#[test]
fn picking_selects_an_element_without_activating_it() {
    let mut test = opened();
    let save = at(&mut test, "save");
    pick(&mut test, save);
    assert_eq!(test.read(|app| app.saved), 0);
    let selected = shown(&mut test, |panel| panel.shown.selected);
    assert_eq!(selected, test.element("save").unwrap().map(|e| e.id));
    let texts = panel_texts(&mut test);
    // The outer size, the content inside the edges, the position and the tree.
    has(
        &texts,
        &["Button #save", "60 × 20", "4, 4", "#toolbar", "#root"],
    );
    let inside = test.element("save").unwrap().unwrap().bounds;
    assert_eq!([inside.width, inside.height], [60., 20.]);
    // Later clicks belong to the application again.
    click(&mut test, save);
    assert_eq!(test.read(|app| app.saved), 1);
}

#[test]
fn picking_previews_the_element_under_the_pointer_and_escape_ends_it() {
    let mut test = opened();
    let button = panel_at(&mut test, "pick");
    click(&mut test, button);
    let name = at(&mut test, "name");
    test.pointer(PointerEvent::Moved(name)).unwrap();
    let expected = test.element("name").unwrap().map(|e| e.id);
    let highlighted = |panel: &Panel| panel.shown.highlighted;
    assert_eq!(shown(&mut test, highlighted), expected);
    assert_eq!(test.ui().cursor(), crate::Cursor::Crosshair);
    // The panel makes room, so that what it covered can be picked too.
    assert!(!panel_texts(&mut test).contains(&"Pick element".into()));
    let surface = at(&mut test, "surface")[1];
    test.pointer(PointerEvent::Moved([700., surface])).unwrap();
    let expected = id(&mut test, "surface");
    assert_eq!(shown(&mut test, highlighted), expected);
    press(&mut test, plain(KeyboardKey::Escape));
    assert_eq!(shown(&mut test, highlighted), None);
    assert_eq!(controls(&test).selected, None);
    has(&panel_texts(&mut test), &["Pick element"]);
}

#[test]
fn it_shows_what_an_inspection_holds() {
    let mut test = opened();
    test.click("name").unwrap();
    let point = [90., 10.];
    test.pointer(PointerEvent::Moved(point)).unwrap();
    for update in [false, true] {
        if update {
            let app = test.entity().clone();
            test.runtime()
                .update(|cx| app.update(cx, |app, _| app.saved += 1));
        }
        let shown = shown(&mut test, |panel| panel.inspection.clone());
        assert_eq!(shown, test.inspect(Some(point)).unwrap());
    }
    let texts = panel_texts(&mut test);
    // The panel, and the tag on the canvas.
    let hidden = "right 28 px hidden";
    assert_eq!(texts.iter().filter(|text| *text == hidden).count(), 2);
    has(&texts, &["Problems 1", "TextInput", "#name", "\"Undo\""]);
    let problem = text_at(&mut test, "\"Undo\"");
    click(&mut test, problem);
    let texts = panel_texts(&mut test);
    has(&texts, &["28 of 60 px width is hidden", "Disabled"]);
    // The element that cuts it off is one press away.
    let parent = text_at(&mut test, "Row #toolbar");
    click(&mut test, parent);
    assert_eq!(controls(&test).selected, id(&mut test, "toolbar"));
    assert_eq!(controls(&test).tab, Some(Tab::Problems));
    change(&mut test, |controls| controls.tab = Some(Tab::Frames));
    has(
        &panel_texts(&mut test),
        &[
            "Containers and parts",
            "Container in App",
            "#box",
            "built 2×",
        ],
    );
}

#[test]
fn a_row_under_the_pointer_highlights_its_element() {
    let mut test = opened();
    let row = text_at(&mut test, "\"Undo\"");
    test.pointer(PointerEvent::Moved(row)).unwrap();
    let undo = test.ui().clipped_controls()[0].id;
    assert_eq!(
        shown(&mut test, |panel| panel.shown.highlighted),
        Some(undo)
    );
    assert_eq!(controls(&test).selected, None);
    test.pointer(PointerEvent::Moved([5., 300.])).unwrap();
    assert_eq!(shown(&mut test, |panel| panel.shown.highlighted), None);
}

#[test]
fn the_panel_has_the_keyboard_only_when_the_user_gives_it() {
    let mut test = opened();
    test.click("name").unwrap();
    let focus = test.ui().focused_element();
    let down = plain(KeyboardKey::ArrowDown);
    press(&mut test, down.clone());
    assert_eq!(controls(&test).selected, None);

    let row = text_at(&mut test, "\"Undo\"");
    click(&mut test, row);
    assert!(controls(&test).keyboard);
    // Composed text does not go past the panel either.
    assert!(!test.ui().accepts_ime());
    change(&mut test, |controls| controls.tab = Some(Tab::Elements));
    test.settle().unwrap();
    let result = press(&mut test, plain(KeyboardKey::Home));
    assert!(result.default_prevented);
    test.settle().unwrap();
    assert_eq!(controls(&test).selected, id(&mut test, "root"));
    press(&mut test, down.clone());
    test.settle().unwrap();
    assert_eq!(controls(&test).selected, id(&mut test, "toolbar"));
    // Letters do not type into the application, its focus stays where it was.
    let letter = plain(KeyboardKey::Character("a".into()));
    assert!(press(&mut test, letter.clone()).default_prevented);
    assert_eq!(test.ui().focused_element(), focus);
    // Shortcuts are still for the application.
    assert!(!press(&mut test, Shortcut::primary("s")).default_prevented);

    press(&mut test, plain(KeyboardKey::Escape));
    assert!(!controls(&test).keyboard);
    assert!(test.ui().accepts_ime());
    assert!(!press(&mut test, letter).default_prevented);
    let f6 = plain(KeyboardKey::Function(6));
    for keyboard in [true, false, true] {
        press(&mut test, f6.clone());
        assert_eq!(controls(&test).keyboard, keyboard);
    }
    // A press in the content takes it back.
    test.click("name").unwrap();
    assert!(!controls(&test).keyboard);
}

#[test]
fn the_tree_folds_and_follows_the_selection() {
    let mut test = opened();
    change(&mut test, |controls| controls.tab = Some(Tab::Elements));
    let toolbar = id(&mut test, "toolbar");
    let save = id(&mut test, "save");
    change(&mut test, |controls| controls.selected = toolbar);
    keyboard(&mut test);
    let listed = |test: &mut Test| {
        let texts = panel_texts(test);
        texts.iter().any(|text| text == "#save")
    };
    assert!(listed(&mut test));
    press(&mut test, plain(KeyboardKey::ArrowLeft));
    assert!(!listed(&mut test));
    // Picking an element in a folded branch unfolds it.
    let position = at(&mut test, "save");
    pick(&mut test, position);
    // The panel also names the element under the pointer.
    test.pointer(PointerEvent::Moved([5., 390.])).unwrap();
    assert!(listed(&mut test));
    assert_eq!(controls(&test).selected, save);
    // Folding a parent selects the parent instead of hiding the selection.
    keyboard(&mut test);
    for expected in [toolbar, toolbar] {
        press(&mut test, plain(KeyboardKey::ArrowLeft));
        test.settle().unwrap();
        assert_eq!(controls(&test).selected, expected);
    }
    assert!(!listed(&mut test));
}

#[test]
fn it_moves_and_resizes_without_touching_the_content() {
    let mut test = opened();
    let before = observable(&test);
    let area = |test: &mut Test| {
        test.settle().unwrap();
        inspector(test).unwrap().area
    };
    assert_eq!(area(&mut test).x, 480.);
    let (button, modifiers) = (PointerButton::Primary, Modifiers::default());
    test.pointer(PointerEvent::Moved([482., 200.])).unwrap();
    test.pointer(PointerEvent::Down {
        position: [482., 200.],
        button,
        modifiers,
    })
    .unwrap();
    test.pointer(PointerEvent::Moved([400., 200.])).unwrap();
    test.pointer(PointerEvent::Released([400., 200.])).unwrap();
    assert_eq!(area(&mut test).width, 400.);
    let button = panel_at(&mut test, "bottom");
    click(&mut test, button);
    let bottom = area(&mut test);
    assert_eq!((bottom.x, bottom.width), (0., 800.));
    let button = panel_at(&mut test, "left");
    click(&mut test, button);
    let left = area(&mut test);
    assert_eq!((left.x, left.width), (0., 400.));
    assert_eq!(before.0, observable(&test).0);
    assert_eq!(before.2, observable(&test).2);
    // It opens where it was.
    for _ in 0..2 {
        press(&mut test, default_shortcut());
        test.settle().unwrap();
    }
    assert_eq!(area(&mut test), left);
}

/// A button that is too wide for its row, in a page that scrolls under a header.
struct Scrolled;
impl View for Scrolled {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let wide = button("Wide").key("wide").width(150.).height(20.);
        column()
            .size(100., 400.)
            .child(column().height(100.).flex_shrink(0.))
            .child(
                column()
                    .key("page")
                    .scroll_y()
                    .height(300.)
                    .child(wide.flex_shrink(0.))
                    .child(column().height(900.).flex_shrink(0.)),
            )
    }
}
#[test]
fn a_problem_that_is_scrolled_away_has_no_tag() {
    let mut test = TestUi::with_measure([800, 400], Scrolled, FixedMeasure).unwrap();
    test.parts().1.enable_inspector();
    test.prepare().unwrap();
    press(&mut test, default_shortcut());
    let tags = |test: &mut TestUi<Scrolled, FixedMeasure>| -> Vec<Bounds> {
        test.settle().unwrap();
        let ui = &inspector(test).unwrap().ui;
        let hidden = ui
            .elements()
            .filter(|e| e.text == Some("right 50 px hidden"));
        let content = hidden.map(|e| e.bounds).filter(|b| b.x < 480.);
        content.collect()
    };
    let [tag] = tags(&mut test)[..] else {
        panic!("one tag");
    };
    assert_eq!((tag.x, tag.y + tag.height), (0., 99.));
    // The button is now where the header is, and still a problem.
    test.wheel([50., 200.], [0., 60.]).unwrap();
    assert_eq!(tags(&mut test), []);
    assert_eq!(shown(&mut test, |panel| panel.problems().len()), 1);
}

/// The tree, with a selected row that is far down and in view.
fn far_down() -> TestUi<Many, FixedMeasure> {
    let mut test = TestUi::with_measure([800, 400], Many, FixedMeasure).unwrap();
    test.parts().1.enable_inspector();
    test.prepare().unwrap();
    press(&mut test, default_shortcut());
    let middle = shown(&mut test, |panel| panel.inspection.elements[5_000].id);
    let open = test.parts().1.inspector.open.as_mut().unwrap();
    open.set_controls(|controls| controls.pick(Some(middle)));
    test.settle().unwrap();
    test
}
fn list_offset(test: &TestUi<Many, FixedMeasure>) -> f32 {
    let ui = &inspector(test).unwrap().ui;
    let row = ui.elements().find(|e| e.text == Some("#4999 \"row\""));
    let list = ui.elements().find(|e| e.key == Some(&"Elements".into()));
    let (row, list) = (row.map(|e| e.bounds), list.unwrap().bounds);
    let row = row.expect("a selected row that is mounted");
    assert!(row.y >= list.y && row.y + row.height <= list.y + list.height);
    row.y
}
#[test]
fn the_selected_row_stays_in_view_when_the_panel_moves() {
    let mut test = far_down();
    list_offset(&test);
    for dock in ["bottom", "right", "left", "bottom", "left", "right"] {
        test.settle().unwrap();
        let ui = &inspector(&test).unwrap().ui;
        let button = ui.elements().find(|e| e.key == Some(&dock.into()));
        let position = center(button.unwrap().bounds);
        click(&mut test, position);
        test.settle().unwrap();
        list_offset(&test);
    }
}

struct Many;
impl View for Many {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column().children((0..10_000).map(|index| label("row").key(index)))
    }
}
#[test]
fn a_large_tree_lays_out_only_the_rows_in_view() {
    let mut test = TestUi::with_measure([800, 400], Many, FixedMeasure).unwrap();
    test.parts().1.enable_inspector();
    test.prepare().unwrap();
    press(&mut test, default_shortcut());
    let last = shown(&mut test, |panel| {
        panel.inspection.elements.last().unwrap().id
    });
    // Selecting the last row unfolds its parent and scrolls to it.
    let open = test.parts().1.inspector.open.as_mut().unwrap();
    open.set_controls(|controls| controls.pick(Some(last)));
    test.settle().unwrap();
    let ui = &inspector(&test).unwrap().ui;
    assert!(ui.elements().count() < 600, "{}", ui.elements().count());
    assert!(ui.elements().any(|e| e.text == Some("#9999 \"row\"")));
}

/// A scroll area that is as large as its content, with a button under the window.
struct Stuck;
impl View for Stuck {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column()
            .size(100., 100.)
            .child(column().height(390.).flex_shrink(0.))
            .child(button("Low").height(20.).flex_shrink(0.))
            .child(
                column()
                    .key("list")
                    .scroll_y()
                    .flex_shrink(0.)
                    .height(500.)
                    .child(column().height(500.).flex_shrink(0.)),
            )
    }
}
#[test]
fn problems_that_cause_others_come_first() {
    let mut test = TestUi::with_measure([800, 400], Stuck, FixedMeasure).unwrap();
    test.parts().1.enable_inspector();
    test.prepare().unwrap();
    press(&mut test, default_shortcut());
    let problems = shown(&mut test, |panel| panel.problems());
    assert_eq!(problems.first(), Some(&crate::LayoutProblem::CannotScroll));
    assert!(problems.len() > 1, "{problems:?}");
}

#[test]
fn the_panel_takes_its_input_but_not_a_drag_of_the_content() {
    let mut test = opened();
    // The surface reaches under the panel, which is 300 wide.
    let y = at(&mut test, "surface")[1];
    click(&mut test, [700., y]);
    let wheel = test.wheel([700., y], [0., 10.]).unwrap();
    assert!(!wheel.default_prevented);
    assert_eq!(test.read(|app| (app.presses, app.moves)), (0, 0));

    let (button, modifiers) = (PointerButton::Primary, Modifiers::default());
    let down = |position| PointerEvent::Down {
        position,
        button,
        modifiers,
    };
    test.pointer(down([100., y])).unwrap();
    test.pointer(PointerEvent::Moved([700., y])).unwrap();
    assert_eq!(test.read(|app| (app.presses, app.moves)), (1, 1));
    test.pointer(PointerEvent::Released([700., y])).unwrap();
    test.pointer(PointerEvent::Moved([710., y])).unwrap();
    assert_eq!(test.read(|app| (app.presses, app.moves)), (1, 1));
    assert_eq!(test.ui().captured_pointer(), None);
}

#[test]
fn a_press_from_before_it_opened_still_ends_in_the_content() {
    let mut test = app();
    let y = at(&mut test, "surface")[1];
    test.pointer(PointerEvent::Pressed([700., y])).unwrap();
    press(&mut test, default_shortcut());
    test.prepare().unwrap();
    assert!(inspector(&test).is_some());
    test.pointer(PointerEvent::Released([700., y])).unwrap();
    assert_eq!(test.ui().captured_pointer(), None);
}

#[test]
fn a_frame_is_recorded_once_and_followed_by_one_that_shows_it() {
    let mut test = app();
    /// Prepares and stands in for the painter. Returns the recorded frames and
    /// whether the inspector asks for another one.
    fn frame(test: &mut Test) -> (usize, bool) {
        test.prepare().unwrap();
        let recorded = test.ui().inspect(None).frames.len();
        let recorder = test.ui().inspector.recorder.as_ref().unwrap();
        recorder.painted.set(Some(Instant::now()));
        (recorded, test.ui().is_animating())
    }
    frame(&mut test);
    press(&mut test, default_shortcut());
    // Only the graph needs a frame that shows the times of the one before.
    test.settle().unwrap();
    change(&mut test, |controls| controls.tab = Some(Tab::Frames));
    // Opening the inspector is not a frame of the application.
    assert_eq!(frame(&mut test), (1, false));
    let app = test.entity().clone();
    let update = |test: &mut Test| {
        test.runtime()
            .update(|cx| app.update(cx, |app, _| app.saved += 1))
    };
    update(&mut test);
    assert_eq!(frame(&mut test), (1, true));
    assert!(test.runtime().animation_frame_requested());
    assert_eq!(frame(&mut test), (2, false));
    assert!(!test.runtime().animation_frame_requested());
    // The root and its container.
    let last = shown(&mut test, |panel| *panel.inspection.frames.last().unwrap());
    assert_eq!(last.evaluations, 2);
    assert!(last.evaluation > Duration::ZERO);
    assert!(last.preparation > Duration::ZERO);
    // Input to the panel causes frames that are not recorded.
    let button = panel_at(&mut test, "left");
    click(&mut test, button);
    assert_eq!(frame(&mut test), (2, false));
    assert_eq!(frame(&mut test).0, 2);
    // Neither are those that only show another element under the pointer.
    for x in [10., 70., 130., 10.] {
        test.pointer(PointerEvent::Moved([x, 14.])).unwrap();
        assert_eq!(frame(&mut test).0, 2);
    }
    for _ in 0..2 * inspection::INSPECTED_FRAMES {
        update(&mut test);
        frame(&mut test);
    }
    assert_eq!(frame(&mut test), (inspection::INSPECTED_FRAMES, false));
    // The frame under the pointer stands still while others follow.
    let graph = panel_at(&mut test, "graph");
    test.pointer(PointerEvent::Moved(graph)).unwrap();
    test.settle().unwrap();
    let held = panel_texts(&mut test);
    assert!(held.iter().any(|t| t.ends_with("frames before the last")));
    let times = |texts: &[String]| -> Vec<String> {
        let times = texts.iter().filter(|text| text.ends_with(" ms"));
        times.cloned().collect()
    };
    update(&mut test);
    frame(&mut test);
    assert_eq!(times(&held), times(&panel_texts(&mut test)));
}

#[cfg(feature = "rendering")]
#[test]
#[ignore = "requires a native GPU; run with --features rendering,devtools -- --ignored"]
fn it_paints_over_the_content_and_leaves_nothing_behind() {
    let graphics = pollster::block_on(rxui_draw::GraphicsContext::headless()).unwrap();
    let mut test = TestUi::new(&graphics, [800, 400], App::default()).unwrap();
    test.painter_mut()
        .register_font(*include_bytes!("../tests/fonts/SourceSans3-Regular.otf"))
        .unwrap();
    test.parts().1.enable_inspector();
    let closed = test.render().unwrap();
    let toggle = |test: &mut TestUi<App>| {
        let (runtime, ui, _) = test.parts();
        ui.dispatch_command::<ToggleInspector>(runtime).unwrap();
    };
    toggle(&mut test);
    let open = test.render().unwrap();
    let pixel = |pixels: &[u8], x: usize, y: usize| pixels[(y * 800 + x) * 4..][..4].to_vec();
    // The panel is opaque, the content beside it unchanged.
    assert_eq!(pixel(&open, 790, 390)[3], 255);
    assert_ne!(pixel(&closed, 790, 390), pixel(&open, 790, 390));
    assert_eq!(pixel(&closed, 30, 14), pixel(&open, 30, 14));
    // The bar where the toolbar cuts a button off, and a tint over its hidden part.
    assert_eq!(pixel(&open, 98, 10)[0], 255);
    assert_ne!(pixel(&open, 115, 10), pixel(&closed, 115, 10));

    let app = test.entity().clone();
    test.runtime()
        .update(|cx| app.update(cx, |app, _| app.saved += 1));
    test.render().unwrap();
    test.render().unwrap();
    let frame = *test.ui().inspect(None).frames.last().unwrap();
    for time in [frame.evaluation, frame.preparation, frame.painting] {
        assert!(time > Duration::ZERO);
    }

    toggle(&mut test);
    assert_eq!(test.render().unwrap(), closed);
    assert!(test.ui().inspector.take_closed().is_none());
}
