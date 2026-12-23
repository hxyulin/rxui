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
    let panel = open.ui.entity().clone();
    open.runtime.update(|cx| f(&panel.read(cx)))
}
fn panel_texts(test: &mut Test) -> Vec<String> {
    test.settle().unwrap();
    let elements = inspector(test).unwrap().ui.elements();
    elements.filter_map(|e| e.text.map(str::to_owned)).collect()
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
fn click(test: &mut Test, position: [f32; 2]) {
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
    let button = panel_at(&mut test, "side");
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
    for text in [
        "Button #save",
        "60 × 20",
        "4, 4",
        "2 6 2 6",
        "4",
        "Row #toolbar",
        "Column #root",
    ] {
        assert!(texts.iter().any(|t| t == text), "{text} in {texts:?}");
    }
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
    let selected = |panel: &Panel| panel.shown.selected;
    assert_eq!(shown(&mut test, selected), expected);
    assert_eq!(test.ui().cursor(), crate::Cursor::Crosshair);
    press(
        &mut test,
        Shortcut::new(KeyboardKey::Escape, Modifiers::default()),
    );
    assert_eq!(shown(&mut test, selected), None);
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
    for text in [
        "TextInput #name",
        "Button \"Undo\"",
        "disabled",
        "Cut off (1)",
        "28 × 0",
        "Containers (1)",
        "Container in App #box",
        "800 × 20, built 2×",
    ] {
        assert!(texts.iter().any(|t| t == text), "{text} in {texts:?}");
    }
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
    let button = panel_at(&mut test, "side");
    click(&mut test, button);
    assert_eq!(frame(&mut test), (2, false));
    assert_eq!(frame(&mut test).0, 2);
    for _ in 0..2 * inspection::INSPECTED_FRAMES {
        update(&mut test);
        frame(&mut test);
    }
    assert_eq!(frame(&mut test), (inspection::INSPECTED_FRAMES, false));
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
    // The outline of the button that the toolbar cuts off.
    assert_eq!(pixel(&open, 110, 0)[0], 255);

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
