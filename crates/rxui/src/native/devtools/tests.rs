use super::{
    actions::FrameRequests,
    geometry::{Hit, into_view, locate, scroll_area, wheel_point},
    keys,
    protocol::{Command, Element, Failure, Frames, MAX_REQUEST, parse, subtree},
    select::{Selector, Target},
};
use crate::{
    ClickEvent, FixedMeasure, FrameTimes, Inspection, IntoElement, TestUi, TextChangeEvent, View,
    ViewContext, button, column, label, row, stack, text_input,
};
use rxui_host::winit::{
    keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey},
    window::WindowId,
};
use serde_json::json;
use std::time::{Duration, Instant};

/// Two buttons with one name, inputs, a covered button and a scroll area in another.
struct App;
impl View for App {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let click = || cx.listener(|_, _: &ClickEvent, _| {});
        let change = || cx.listener(|_, _: &TextChangeEvent, _| {});
        let input = |value: &str, name: &'static str| {
            text_input(value)
                .key(name)
                .size(100., 20.)
                .accessibility_label(name)
                .on_change(change())
        };
        column()
            .size(400., 300.)
            .child(
                row()
                    .child(button("Save").key("first").size(80., 20.).on_click(click()))
                    .child(
                        button("Save")
                            .key("second")
                            .size(80., 20.)
                            .on_click(click()),
                    )
                    .child(button("Undo").key(7).size(80., 20.).disabled(true)),
            )
            .child(input("draft", "Title"))
            .child(input("hunter2", "Password").password(true))
            .child(
                stack()
                    .size(100., 20.)
                    .child(button("Under").size(100., 20.).on_click(click()))
                    .child(button("Over").size(100., 20.).on_click(click())),
            )
            .child(
                column().key("outer").size(200., 100.).scroll_y().children([
                    column()
                        .key("inner")
                        .size(200., 60.)
                        .scroll_y()
                        .children((0..10).map(|i| label(format!("Line {i}")).height(20.))),
                    column().key("rest").size(200., 200.),
                ]),
            )
    }
}
fn app() -> TestUi<App, FixedMeasure> {
    TestUi::with_measure([400, 300], App, FixedMeasure).unwrap()
}
fn find<'a>(
    text: &str,
    inspection: &'a Inspection,
) -> Result<&'a crate::InspectedElement, Failure> {
    Selector::parse(text)?.find(text, inspection)
}
fn code<T>(result: Result<T, Failure>) -> &'static str {
    result.err().expect("it fails").code
}

#[test]
fn a_request_names_its_command_and_arguments() {
    let request = json!({
        "protocol": 1, "window": 2, "command": "scroll",
        "args": { "element": "list", "to": "bottom" },
    });
    let request = parse(request.to_string().as_bytes()).ok().unwrap();
    assert_eq!(request.window, Some(2));
    assert_eq!(
        request.command,
        Command::Scroll {
            element: Some("list".into()),
            by: None,
            to: Some(super::protocol::ScrollTo::Bottom),
            seconds: 0.,
            frames: false,
        }
    );
}

#[test]
fn malformed_requests_are_errors() {
    let nested = format!(
        r#"{{"protocol":1,"command":"tree","args":{{"element":{}"#,
        "[".repeat(MAX_REQUEST - 100)
    );
    for request in [
        &b""[..],
        b"\n",
        b"null",
        b"[]",
        b"\xff\xfe\x00",
        b"{\"protocol\":",
        br#"{"protocol":1}"#,
        br#"{"protocol":1,"command":"unknown"}"#,
        br#"{"protocol":1,"command":"windows","args":3}"#,
        br#"{"protocol":1,"command":"windows","args":{"extra":1}}"#,
        br#"{"protocol":1,"window":-1,"command":"windows"}"#,
        br#"{"protocol":1,"command":"click"}"#,
        br#"{"protocol":1,"command":"click","args":{"element":"a","count":200}}"#,
        br#"{"protocol":1,"command":"scroll"}"#,
        br#"{"protocol":1,"command":"scroll","args":{"by":[0,1],"to":"top"}}"#,
        br#"{"protocol":1,"command":"scroll","args":{"by":[1e30,0]}}"#,
        br#"{"protocol":1,"command":"scroll","args":{"by":[1e99,0]}}"#,
        br#"{"protocol":1,"command":"drag","args":{"element":"a"}}"#,
        br#"{"protocol":1,"command":"resize","args":{"width":0,"height":10}}"#,
        br#"{"protocol":1,"command":"wait","args":{"seconds":-1}}"#,
        br#"{"protocol":1,"command":"wait","args":{"seconds":1e300}}"#,
        br#"{"protocol":1,"command":"frames","args":{"seconds":601}}"#,
        nested.as_bytes(),
    ] {
        assert_eq!(
            code(parse(request)),
            "invalid-request",
            "{:?}",
            String::from_utf8_lossy(&request[..request.len().min(80)])
        );
    }
    let newer = br#"{"protocol":2,"command":"windows"}"#;
    assert_eq!(code(parse(newer)), "protocol");
}

#[test]
fn an_element_is_found_by_role_and_name_key_or_id() {
    let mut test = app();
    let inspection = test.inspect(None).unwrap();
    let title = find("text-input Title", &inspection).unwrap();
    for same in [
        r#"text-input "Title""#,
        r#"TextInput "Title""#,
        r#""Title""#,
        "Title",
        "#Title",
        r##"#"Title""##,
        "text-input #Title",
        &super::protocol::id(title.id),
    ] {
        assert_eq!(find(same, &inspection).unwrap().id, title.id, "{same}");
    }
    assert!(find("button #7", &inspection).unwrap().disabled);
    for (text, expected) in [
        ("e999999", "not-found"),
        ("slider", "not-found"),
        (r#"button "save""#, "not-found"),
        ("", "invalid-request"),
        (r#"button "Save"#, "invalid-request"),
        (r#"button "Save" now"#, "invalid-request"),
        (r#"""#, "invalid-request"),
    ] {
        assert_eq!(code(find(text, &inspection)), expected, "{text}");
    }
}

#[test]
fn several_matches_fail_and_are_listed() {
    let mut test = app();
    let inspection = test.inspect(None).unwrap();
    let failure = find(r#"button "Save""#, &inspection).err().unwrap();
    assert_eq!(failure.code, "ambiguous");
    let keys: Vec<_> = failure.matches.iter().map(|e| e.key.as_deref()).collect();
    assert_eq!(keys, [Some("first"), Some("second")]);
    // A wrong case is not guessed either, but shown.
    let failure = find(r#"button "undo""#, &inspection).err().unwrap();
    assert!(
        failure
            .matches
            .iter()
            .any(|e| e.name.as_deref() == Some("Undo"))
    );
}

#[test]
fn a_position_is_a_target_and_a_name_with_a_comma_is_not() {
    assert_eq!(
        Target::parse("12, 3.5").ok(),
        Some(Target::Point([12., 3.5]))
    );
    for name in ["Hello, world", "nan,1", "inf,2"] {
        assert!(
            matches!(Target::parse(name), Ok(Target::Element(_))),
            "{name}"
        );
    }
}

#[test]
fn values_need_a_request_and_passwords_never_show() {
    let mut test = app();
    let inspection = test.inspect(None).unwrap();
    let ui = test.ui();
    let listed = |key: &str, values| {
        let element = find(key, &inspection).unwrap();
        let mut listed = Element::new(element, None);
        let node = ui.semantic_node(element.id).unwrap();
        listed.describe(element.kind, &node, ui.input_value(element.id), values);
        listed
    };
    assert_eq!(listed("#Title", false).value, None);
    assert_eq!(listed("#Title", true).value.as_deref(), Some("draft"));
    for values in [false, true] {
        let text = serde_json::to_string(&listed("#Password", values)).unwrap();
        assert!(!text.contains("hunter2"), "{text}");
        assert!(!text.contains("value"), "{text}");
    }
}

#[test]
fn a_pointer_goes_only_where_it_reaches_the_element() {
    let mut test = app();
    let inspection = test.inspect(None).unwrap();
    let ui = test.ui();
    let hit = |at| ui.pointer_target(at).map_or(Hit::Nothing, Hit::Element);
    let locate = |target| locate(&inspection, &hit, target);
    let spot = locate("#first").unwrap();
    assert_eq!(spot.at, [40., 10.]);
    assert_eq!(spot.receives, spot.element);
    assert_eq!(code(locate("button Under")), "covered");
    assert_eq!(code(locate("button Undo")), "disabled");
    assert_eq!(code(locate(r#""Line 9""#)), "out-of-view");
    assert_eq!(code(locate("400,10")), "out-of-view");
    assert!(locate("399,299").unwrap().receives.is_none());
}

#[test]
fn the_inspector_covers_elements_but_not_positions() {
    let mut test = app();
    let inspection = test.inspect(None).unwrap();
    // A panel over all but the left 30 of the window.
    let hit = |at: [f32; 2]| match test.ui().pointer_target(at) {
        _ if at[0] >= 30. => Hit::Inspector,
        Some(id) => Hit::Element(id),
        None => Hit::Nothing,
    };
    let locate = |target| locate(&inspection, &hit, target);
    assert!(locate("#first").unwrap().at[0] < 30.);
    let covered = locate("#second").unwrap_err();
    assert_eq!(covered.code, "covered");
    assert!(covered.message.contains("inspector"), "{}", covered.message);
    let spot = locate("100,10").unwrap();
    assert!(spot.inspector && spot.receives.is_none());
    let outer = find("#outer", &inspection).unwrap();
    let at = wheel_point(&inspection, &hit, outer, [false, true]).unwrap();
    assert!(at[0] < 30.);
}

#[test]
fn a_scroll_moves_the_named_area_and_not_the_one_inside() {
    let mut test = app();
    let inspection = test.inspect(None).unwrap();
    let ui = test.ui();
    let hit = |at| ui.pointer_target(at).map_or(Hit::Nothing, Hit::Element);
    let down = [false, true];
    let area = |target| scroll_area(&inspection, target, down);
    let outer = area(Some("#outer")).unwrap();
    let inner = area(Some(r#""Line 1""#)).unwrap();
    assert_eq!(inner.id, find("#inner", &inspection).unwrap().id);
    assert_eq!(code(area(None)), "ambiguous");
    assert_eq!(code(area(Some("#first"))), "not-scrollable");
    assert_eq!(
        code(scroll_area(&inspection, Some("#outer"), [true, false])),
        "not-scrollable"
    );

    let at = wheel_point(&inspection, &hit, outer, down).unwrap();
    assert!(!inner.bounds.contains(at) && outer.bounds.contains(at));
    let line = find(r#""Line 9""#, &inspection).unwrap();
    assert_eq!(into_view(inner, line), [0., 140.]);
    assert_eq!(into_view(outer, inner), [0.; 2]);
}

#[test]
fn a_part_of_the_tree_holds_the_element_and_what_is_inside() {
    let mut test = app();
    let inspection = test.inspect(None).unwrap();
    let inner = find("#inner", &inspection).unwrap().id;
    let part = subtree(&inspection, Some(inner));
    assert_eq!((part[0].id, part.len()), (inner, 11));
    assert_eq!(subtree(&inspection, None).len(), inspection.elements.len());
}

#[test]
fn keys_have_names_modifiers_and_text() {
    let keys = keys::parse("primary+shift+p enter + ctrl++ a").unwrap();
    let [palette, enter, plus, zoom, a] = &keys[..] else {
        panic!("{keys:?}")
    };
    assert_eq!(palette.key, Key::Character("P".into()));
    assert_eq!(palette.physical, PhysicalKey::Code(KeyCode::KeyP));
    assert_eq!(palette.modifiers, keys::PRIMARY | ModifiersState::SHIFT);
    // A shortcut types nothing.
    assert_eq!(palette.text, None);
    assert_eq!(enter.key, Key::Named(NamedKey::Enter));
    assert_eq!(plus.text.as_deref(), Some("+"));
    assert_eq!(zoom.key, Key::Character("+".into()));
    assert!(zoom.modifiers.control_key());
    assert_eq!(
        (a.text.as_deref(), a.modifiers.is_empty()),
        (Some("a"), true)
    );
    for wrong in ["", "  ", "f99", "hyper+a", "ctrl+", "é+a", "ctrl+entre"] {
        let result = keys::parse(wrong);
        // `ctrl+` is Control with the plus key.
        assert_eq!(result.is_err(), wrong != "ctrl+", "{wrong}");
    }
    assert_eq!(keys::character('é').text.as_deref(), Some("é"));
}

#[test]
fn frames_are_summed_up() {
    let frame = |layout, dropped| FrameTimes {
        layout: Duration::from_millis(layout),
        evaluations: 1,
        dropped,
        ..FrameTimes::default()
    };
    let frames: Vec<_> = (1..=20)
        .map(|time| frame(time, u32::from(time == 20)))
        .collect();
    let tick = Duration::from_millis(8);
    let summary = Frames::new(&frames, tick, Some(Duration::from_secs(2)), false);
    assert_eq!((summary.count, summary.dropped), (20, 1));
    assert_eq!((summary.mean.layout, summary.mean.views), (10.5, 1));
    assert_eq!((summary.p95_total, summary.slowest.total), (19., 20.));
    assert!(summary.frames.is_empty());
    let none = Frames::new(&[], tick, None, true);
    assert_eq!((none.count, none.p95_total, none.mean.total), (0, 0., 0.));
}

#[test]
fn a_view_that_keeps_asking_for_frames_is_endless() {
    let mut test = app();
    test.inspect(None).unwrap();
    let mount = test.ui().mount_ids().next().unwrap();
    let window = WindowId::dummy();
    let start = Instant::now();
    let after = |seconds| start + Duration::from_secs(seconds);
    let mut requests = FrameRequests::default();
    requests.observe(window, &[(mount, "App")], start);
    requests.observe(window, &[(mount, "App")], after(1));
    assert!(!requests.endless(mount, after(1)));
    assert!(requests.endless(mount, after(2)));
    // One frame without the request starts over.
    requests.observe(window, &[], after(3));
    requests.observe(window, &[(mount, "App")], after(4));
    assert!(!requests.endless(mount, after(5)));
}
