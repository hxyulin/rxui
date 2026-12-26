use super::{
    Devtools,
    geometry::{Hit, into_view, locate, scroll_area, wheel_point},
    inspect::{Inspected, Inspection, contains},
    keys,
    protocol::{Command, Failure, MAX_REQUEST, ScrollTo, parse, subtree},
    select::{Selector, Target},
};
use crate::{
    Entity, Key, KeyCode, ListValue, Modifiers, TestUi, Ui, Value, View, Window, WindowOptions,
    trace,
};
use serde_json::{Value as Json, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::Duration,
};

/// Two buttons with one name, inputs, a covered button and a scroll area in another.
struct Form {
    title: Value<String>,
    password: Value<String>,
    saved: Value<u32>,
}
impl Form {
    fn new() -> Self {
        Self {
            title: Value::new("draft".to_owned()),
            password: Value::new("hunter2".to_owned()),
            saved: Value::new(0),
        }
    }
}
impl View for Form {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().width(400.).height(300.).show(|ui| {
            ui.row().show(|ui| {
                for name in ["first", "second"] {
                    ui.button("Save")
                        .key(name)
                        .width(80.)
                        .height(20.)
                        .on_click(|this, _| {
                            this.saved.update(|n| *n += 1);
                        });
                }
                ui.button("Undo")
                    .key(7)
                    .width(80.)
                    .height(20.)
                    .disabled(true);
            });
            for (value, name) in [(&self.title, "Title"), (&self.password, "Password")] {
                let input = ui.text_input(value);
                let input = if name == "Password" {
                    input.password()
                } else {
                    input
                };
                input
                    .key(name)
                    .accessibility_label(name)
                    .width(100.)
                    .height(20.);
            }
            ui.stack().width(100.).height(20.).show(|ui| {
                ui.button("Under")
                    .width(100.)
                    .height(20.)
                    .on_click(|_, _| ());
                ui.button("Over")
                    .width(100.)
                    .height(20.)
                    .on_click(|_, _| ());
            });
            ui.scroll()
                .key("outer")
                .width(200.)
                .height(100.)
                .show(|ui| {
                    ui.scroll().key("inner").width(200.).height(60.).show(|ui| {
                        for i in 0..10 {
                            ui.label(format!("Line {i}")).height(20.);
                        }
                    });
                    ui.column()
                        .key("rest")
                        .width(200.)
                        .height(200.)
                        .show(|_| ());
                });
            ui.text(|this, out| write!(out, "Saved {}", this.saved.get()))
                .key("result");
        });
    }
}
fn form() -> TestUi<Form> {
    trace::turn_on();
    TestUi::new(Form::new(), [400., 300.])
}
fn find<'a>(text: &str, inspection: &'a Inspection) -> Result<&'a Inspected, Failure> {
    Selector::parse(text)?.find(text, inspection)
}
fn code<T>(result: Result<T, Failure>) -> &'static str {
    result.err().expect("it fails").code
}
fn hit(window: &Window) -> impl Fn([f32; 2]) -> Hit + '_ {
    |at| {
        let element = window.tree.hit(at);
        element.map_or(Hit::Nothing, |e| {
            Hit::Element(window.tree.heads[e as usize].birth)
        })
    }
}

#[test]
fn a_request_names_its_command_and_arguments() {
    let request = json!({
        "protocol": 2, "window": 2, "command": "scroll",
        "args": { "element": "list", "to": "bottom" },
    });
    let request = parse(request.to_string().as_bytes()).ok().unwrap();
    assert_eq!(request.window, Some(2));
    let expected = Command::Scroll {
        element: Some("list".into()),
        by: None,
        to: Some(ScrollTo::Bottom),
        seconds: 0.,
        frames: false,
    };
    assert_eq!(request.command, expected);
}

#[test]
fn malformed_requests_are_errors() {
    let nested = format!(
        r#"{{"protocol":2,"command":"tree","args":{{"element":{}"#,
        "[".repeat(MAX_REQUEST - 100)
    );
    for request in [
        &b""[..],
        b"\n",
        b"null",
        b"[]",
        b"\xff\xfe\x00",
        b"{\"protocol\":",
        br#"{"protocol":2}"#,
        br#"{"protocol":2,"command":"unknown"}"#,
        br#"{"protocol":2,"command":"windows","args":3}"#,
        br#"{"protocol":2,"command":"windows","args":{"extra":1}}"#,
        br#"{"protocol":2,"window":-1,"command":"windows"}"#,
        br#"{"protocol":2,"command":"click"}"#,
        br#"{"protocol":2,"command":"why"}"#,
        br#"{"protocol":2,"command":"click","args":{"element":"a","count":200}}"#,
        br#"{"protocol":2,"command":"scroll"}"#,
        br#"{"protocol":2,"command":"scroll","args":{"by":[0,1],"to":"top"}}"#,
        br#"{"protocol":2,"command":"scroll","args":{"by":[1e30,0]}}"#,
        br#"{"protocol":2,"command":"scroll","args":{"by":[1e99,0]}}"#,
        br#"{"protocol":2,"command":"drag","args":{"element":"a"}}"#,
        br#"{"protocol":2,"command":"resize","args":{"width":0,"height":10}}"#,
        br#"{"protocol":2,"command":"wait","args":{"seconds":-1}}"#,
        br#"{"protocol":2,"command":"wait","args":{"seconds":1e300}}"#,
        br#"{"protocol":2,"command":"frames","args":{"seconds":601}}"#,
        br#"{"protocol":2,"command":"updates","args":{"seconds":601}}"#,
        nested.as_bytes(),
    ] {
        let shown = String::from_utf8_lossy(&request[..request.len().min(80)]);
        assert_eq!(code(parse(request)), "invalid-request", "{shown:?}");
    }
    let old = br#"{"protocol":1,"command":"windows"}"#;
    assert_eq!(code(parse(old)), "protocol");
}

#[test]
fn an_element_is_found_by_role_and_name_key_or_id() {
    let mut t = form();
    let inspection = t.window().inspect();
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
    assert!(find("button #7", &inspection).unwrap().is_disabled);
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
    let mut t = form();
    let inspection = t.window().inspect();
    let failure = find(r#"button "Save""#, &inspection).err().unwrap();
    assert_eq!(failure.code, "ambiguous");
    let keys: Vec<_> = failure.matches.iter().map(|e| e.key.as_deref()).collect();
    assert_eq!(keys, [Some("first"), Some("second")]);
    // A wrong case is not guessed either, but shown.
    let failure = find(r#"button "undo""#, &inspection).err().unwrap();
    let mut names = failure.matches.iter().map(|e| e.name.as_deref());
    assert!(names.any(|name| name == Some("Undo")));
}

#[test]
fn a_position_is_a_target_and_a_name_with_a_comma_is_not() {
    let point = Target::parse("12, 3.5").ok();
    assert_eq!(point, Some(Target::Point([12., 3.5])));
    for name in ["Hello, world", "nan,1", "inf,2"] {
        let target = Target::parse(name);
        assert!(matches!(target, Ok(Target::Element(_))), "{name}");
    }
}

#[test]
fn a_pointer_goes_only_where_it_reaches_the_element() {
    let mut t = form();
    let window = t.window();
    let inspection = window.inspect();
    let hit = hit(window);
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
fn a_scroll_moves_the_named_area_and_not_the_one_inside() {
    let mut t = form();
    let window = t.window();
    let inspection = window.inspect();
    let down = [false, true];
    let area = |target| scroll_area(&inspection, target, down);
    let outer = area(Some("#outer")).unwrap();
    let inner = area(Some(r#""Line 1""#)).unwrap();
    assert_eq!(inner.id, find("#inner", &inspection).unwrap().id);
    assert_eq!(code(area(None)), "ambiguous");
    assert_eq!(code(area(Some("#first"))), "not-scrollable");
    let sideways = scroll_area(&inspection, Some("#outer"), [true, false]);
    assert_eq!(code(sideways), "not-scrollable");

    let at = wheel_point(&inspection, &hit(window), outer, down).unwrap();
    assert!(!contains(inner.rect, at) && contains(outer.rect, at));
    let line = find(r#""Line 9""#, &inspection).unwrap();
    assert_eq!(into_view(inner, line), [0., 140.]);
    assert_eq!(into_view(outer, inner), [0.; 2]);
}

#[test]
fn a_part_of_the_tree_holds_the_element_and_what_is_inside() {
    let mut t = form();
    let inspection = t.window().inspect();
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
    assert_eq!(palette.key, Key::Char('p'));
    assert_eq!(palette.code, KeyCode::Char('P'));
    let held = Modifiers {
        shift: true,
        ..keys::PRIMARY
    };
    assert_eq!(palette.modifiers, held);
    // A shortcut types nothing.
    assert_eq!(palette.text, None);
    assert_eq!(enter.key, Key::Enter);
    assert_eq!(plus.text.as_deref(), Some("+"));
    assert_eq!(zoom.key, Key::Char('+'));
    assert!(zoom.modifiers.control);
    assert_eq!(a.text.as_deref(), Some("a"));
    assert_eq!(a.modifiers, Modifiers::default());
    for wrong in ["", "  ", "f99", "hyper+a", "ctrl+", "é+a", "ctrl+entre"] {
        let result = keys::parse(wrong);
        // `ctrl+` is Control with the plus key.
        assert_eq!(result.is_err(), wrong != "ctrl+", "{wrong}");
    }
    assert_eq!(keys::character('é').text.as_deref(), Some("é"));
}

/// A private directory that is removed again.
struct Directory(PathBuf);
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
struct Client(PathBuf);
impl Client {
    fn ask(&self, command: &str, args: Json) -> Result<(Json, Vec<u8>), String> {
        let mut stream = UnixStream::connect(&self.0).unwrap();
        let limit = Some(Duration::from_secs(20));
        stream.set_read_timeout(limit).unwrap();
        let request = json!({ "protocol": 2, "command": command, "args": args });
        stream.write_all(format!("{request}\n").as_bytes()).unwrap();
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let reply: Json = serde_json::from_str(&line).unwrap();
        let ok = reply.get("ok").cloned().ok_or(line)?;
        let bytes = match command {
            "screenshot" => ok["bytes"].as_u64().unwrap(),
            _ => 0,
        };
        let mut pixels = Vec::new();
        reader.take(bytes).read_to_end(&mut pixels).unwrap();
        Ok((ok, pixels))
    }
    fn run(&self, command: &str, args: Json) -> Json {
        let result = self.ask(command, args);
        result.unwrap_or_else(|e| panic!("{command}: {e}")).0
    }
    fn fail(&self, command: &str, args: Json) -> String {
        let line = self.ask(command, args).unwrap_err();
        let reply: Json = serde_json::from_str(&line).unwrap();
        reply["error"]["code"].as_str().unwrap().to_owned()
    }
}
/// Runs `client` in another thread, and the jobs of its connection here.
fn session<V: View>(t: &mut TestUi<V>, name: &str, client: impl FnOnce(&Client) + Send) {
    let path = format!("/tmp/rxui-core-{}-{name}", std::process::id());
    std::fs::create_dir(&path).unwrap();
    let directory = Directory(path.into());
    let mut devtools = Devtools::start(&directory.0, || true).unwrap();
    let socket = devtools.path().to_owned();
    std::thread::scope(|scope| {
        let client = scope.spawn(move || client(&Client(socket)));
        while !client.is_finished() {
            devtools.run(t);
            t.settle();
            std::thread::sleep(Duration::from_micros(200));
        }
        if let Err(panic) = client.join() {
            std::panic::resume_unwind(panic);
        }
    });
}
impl Devtools {
    fn path(&self) -> &Path {
        self._server.path()
    }
}

#[test]
fn a_client_drives_the_window_through_the_socket() {
    let mut t = form();
    session(&mut t, "drive", |c| {
        let windows = c.run("windows", json!({}));
        assert_eq!(windows["protocol"], 2);
        assert_eq!(windows["windows"][0]["size"], json!([400., 300.]));

        let args = json!({ "text": "Ada, née B", "into": "text-input Title", "clear": true });
        assert_eq!(c.run("type", args)["characters"], 10);
        c.run("click", json!({ "element": "#first" }));
        // Presses the button that has the focus.
        c.run("key", json!({ "keys": "space" }));
        c.run("wait", json!({}));
        assert_eq!(
            c.run("inspect", json!({ "element": "#result" }))["name"],
            "Saved 2"
        );

        let args = |values| json!({ "element": "#Title", "values": values });
        assert_eq!(c.run("inspect", args(false)).get("value"), None);
        assert_eq!(c.run("inspect", args(true))["value"], "Ada, née B");
        for command in ["inspect", "why"] {
            let args = json!({ "element": "#Password", "values": true });
            let text = c.run(command, args).to_string();
            assert!(!text.contains("hunter2"), "{text}");
        }
        assert!(
            !c.run("tree", json!({ "values": true, "all": true }))
                .to_string()
                .contains("hunter2")
        );

        let args = json!({ "element": "#outer", "to": "bottom", "seconds": 0.1, "frames": true });
        let scrolled = c.run("scroll", args);
        let scroll = &scrolled["area"]["scroll"];
        assert_eq!(scroll["offset"], scroll["range"]);
        assert!(scrolled["frames"]["count"].as_u64() > Some(3), "{scrolled}");
        let line = json!({ "element": "\"Line 9\"", "to": "element" });
        c.run("scroll", line);
        c.run("inspect", json!({ "element": "\"Line 9\"" }));

        let (shot, pixels) = c.ask("screenshot", json!({})).unwrap();
        assert_eq!(
            (shot["width"].as_u64(), shot["height"].as_u64()),
            (Some(400), Some(300))
        );
        assert_eq!(pixels.len(), 400 * 300 * 4);
        let (shot, _) = c.ask("screenshot", json!({ "element": "#first" })).unwrap();
        assert_eq!(
            (shot["width"].as_u64(), shot["height"].as_u64()),
            (Some(80), Some(20))
        );

        c.run("resize", json!({ "width": 500, "height": 360 }));
        let windows = c.run("windows", json!({}));
        assert_eq!(windows["windows"][0]["size"], json!([500., 360.]));

        assert_eq!(
            c.fail("click", json!({ "element": "button Undo" })),
            "disabled"
        );
        assert_eq!(
            c.fail("click", json!({ "element": "button Save" })),
            "ambiguous"
        );
        assert_eq!(
            c.fail("click", json!({ "element": "nothing" })),
            "not-found"
        );
    });
    assert_eq!(t.read(|form| form.saved.get()), 2);
    t.click(crate::Find::key("first"));
}

/// Something to drag, and one that follows time.
struct Pad(Value<f32>, Value<bool>);
impl View for Pad {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            ui.stack()
                .key("pad")
                .width(200.)
                .height(50.)
                .on_pointer_down(|_, _, cx| cx.capture_pointer())
                .on_pointer_move(|this, event, _| this.0.set(event.position[0]))
                .on_pointer_up(|this, _, _| this.1.set(true));
        });
    }
}
#[test]
fn a_drag_ends_with_a_release() {
    trace::turn_on();
    let mut t = TestUi::new(Pad(Value::new(0.), Value::new(false)), [300., 200.]);
    session(&mut t, "drag", |c| {
        let reply = c.run(
            "drag",
            json!({ "element": "#pad", "by": [150, 0], "seconds": 0 }),
        );
        assert_eq!(
            (&reply["at"], &reply["to"]),
            (&json!([100., 25.]), &json!([250., 25.]))
        );
    });
    assert_eq!(t.read(|pad| (pad.0.get(), pad.1.get())), (250., true));
}

/// Where a line of this file is: `tests.rs:12`.
fn place(line: u32) -> String {
    format!("tests.rs:{line}")
}
struct Meter {
    voltage: Value<f32>,
    limit: Value<f32>,
}
impl View for Meter {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let is_high = self.limit.clone();
        let voltage = self.voltage.clone();
        let is_high = crate::derive(move || voltage.get() > is_high.get());
        ui.text(|this, out| write!(out, "{:.1} V", this.voltage.get()))
            .key("reading");
        ui.label("High")
            .key("warning")
            .opacity(crate::derive(move || if is_high.get() { 1. } else { 0.2 }));
    }
}
#[test]
fn a_change_is_known_with_its_cause() {
    trace::turn_on();
    let meter = Meter {
        voltage: Value::new(3.),
        limit: Value::new(4.),
    };
    let voltage = meter.voltage.clone();
    let mut t = TestUi::new(meter, [300., 200.]);
    let line = line!() + 1;
    voltage.set(5.);
    t.settle();
    session(&mut t, "cause", |c| {
        let updates = c.run("updates", json!({}));
        let last = updates.as_array().unwrap().last().unwrap();
        let causes = last["causes"].to_string();
        assert!(
            causes.contains("voltage.set") && causes.contains(&place(line)),
            "{last}"
        );
        assert_eq!(
            (&last["values"], &last["bindings"]),
            (&json!(1), &json!(2)),
            "{last}"
        );

        let why = c.run("why", json!({ "element": "#reading" }));
        let change = why["changes"][0]["change"].to_string();
        assert!(
            change.contains("voltage.set") && change.contains("text"),
            "{why}"
        );
        // The derived value stands between the two.
        let why = c.run("why", json!({ "element": "#warning" }));
        let change = why["changes"][0]["change"].to_string();
        assert!(
            change.contains("voltage.set") && change.contains("is_high"),
            "{why}"
        );
        let source = why["properties"].to_string();
        assert!(source.contains("derived at"), "{why}");

        let values = c.run("values", json!({ "name": "voltage" }));
        assert_eq!(values.as_array().map(Vec::len), Some(1), "{values}");
        assert_eq!(
            (&values[0]["sets"], &values[0]["followers"]),
            (&json!(1), &json!(2))
        );
    });
}

/// Many rows without a virtual list, a field without a value, and one that is set too often.
struct Mistakes {
    count: u32,
    fast: Value<u32>,
    rows: ListValue<u32>,
}
impl View for Mistakes {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label(format!("{} now", self.count));
        ui.text(|this, out| write!(out, "{}", this.fast.get()));
        ui.button("More").on_click(|this, _| this.count += 1);
        ui.scroll().height(100.).show(|ui| {
            ui.each(&self.rows, |ui| {
                ui.label("Row").height(20.);
            });
        });
    }
}
#[test]
fn problems_tell_what_costs_too_much() {
    trace::turn_on();
    let fast = Value::new(0);
    let view = Mistakes {
        count: 0,
        fast: fast.clone(),
        rows: ListValue::from_iter(0..500),
    };
    let mut t = TestUi::new(view, [300., 200.]);
    for frame in 0..20 {
        for n in 0..100 {
            fast.set(frame * 100 + n);
        }
        t.settle();
    }
    t.click("More");
    let problems = t.window().inspect().problems;
    let kinds: Vec<_> = problems.iter().map(|problem| problem.kind).collect();
    assert!(kinds.contains(&"not-virtual"), "{problems:?}");
    assert!(kinds.contains(&"set-too-often"), "{problems:?}");
    #[cfg(debug_assertions)]
    assert!(kinds.contains(&"warning"), "{problems:?}");
}

/// Shows how often it looked, and marks an element.
struct Looks(Value<u32>);
impl View for Looks {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.text(|this, out| write!(out, "{} looks", this.0.get()));
    }
}
struct LookTool {
    view: Entity<Looks>,
    marked: std::cell::Cell<Option<u32>>,
}
impl super::Tool for LookTool {
    fn toggle(&self, _: crate::WindowId) {
        super::open(WindowOptions::new("Looks").size([200., 100.]), &self.view);
        super::watch(true);
    }
    fn refresh(&self, desk: &mut super::Desk<'_>) {
        let windows = desk.windows();
        assert_eq!(windows.len(), 1, "the tool does not list its own window");
        self.view.read(|view| view.0.update(|n| *n += 1));
        desk.mark(windows[0].id, self.marked.get());
    }
}
#[test]
fn the_inspector_is_not_in_its_own_numbers() {
    let mut t = form();
    let app = t.current();
    let view = super::quietly(|| Entity::new(Looks(Value::new(0))));
    let tool = std::rc::Rc::new(LookTool {
        view: view.clone(),
        marked: std::cell::Cell::default(),
    });
    super::install(tool.clone());
    let sources = || super::sources().iter().map(|s| s.count).sum::<usize>();
    let before = (trace::last_number(), sources());
    t.key(Key::Char('i').with_command().with_shift());
    assert_eq!(t.windows().len(), 2);
    assert_eq!((trace::last_number(), sources()), before);
    let looks = || view.read(|view| view.0.get());
    assert_eq!(looks(), 1);

    t.click(crate::Find::key("first"));
    // The mark needs a frame that nobody else wanted, and it draws above everything.
    let plain = t.frame();
    let number = trace::last_number();
    let id = find("#first", &t.window().inspect()).unwrap().id;
    tool.marked.set(Some(id));
    super::look_again();
    t.settle();
    assert_eq!(trace::last_number(), number);
    let count = |t: &mut TestUi<Form>| {
        let frame = t.window().scene();
        (frame.draws.len(), frame.instances)
    };
    assert_eq!(count(&mut t).0, plain.draws as usize + 1);
    tool.marked.set(None);
    super::look_again();
    t.settle();
    assert_eq!(count(&mut t).0, plain.draws as usize);

    // Without a window of its own, the application ends.
    t.close(app);
    assert!(t.has_quit());
}

#[test]
fn a_frame_after_a_change_does_not_ask_for_the_next_one() {
    /// `build` reads the value itself, which debug builds check in a frame of its own.
    struct Counter {
        count: Value<u32>,
    }
    impl View for Counter {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let _ = self.count.get();
            ui.text(|this, out| write!(out, "{}", this.count.get()));
        }
    }
    trace::turn_on();
    let count = Value::new(0);
    let view = Counter {
        count: count.clone(),
    };
    let mut t = TestUi::new(view, [300., 200.]);
    t.settle();
    let window = t.current();
    let since = trace::last_number() + 1;
    for n in 1..4 {
        count.set(n);
        t.frame();
    }
    let frames = trace::frames_since(window, since).0;
    assert_eq!(frames.len(), 3);
    assert!(frames.iter().all(|frame| !frame.continues));
}

#[test]
fn a_change_has_its_cause_in_each_window_that_shows_it() {
    trace::turn_on();
    let voltage = Value::new(3.);
    let meter = || Meter {
        voltage: voltage.clone(),
        limit: Value::new(4.),
    };
    let mut t = TestUi::new(meter(), [300., 200.]);
    let first = t.current();
    let second = t.open(&Entity::new(meter()), [300., 200.]);
    let line = line!() + 1;
    voltage.set(5.);
    t.settle();
    for window in [first, second] {
        let frames = trace::frames_since(window, 0).0;
        let causes = super::inspect::causes(frames.last().unwrap()).join(", ");
        assert!(causes.contains(&place(line)), "{window:?}: {causes}");
    }
}

#[test]
fn numbers_have_no_digits_from_a_conversion() {
    use super::protocol::shortest;
    assert_eq!(shortest(f64::from(0.8_f32)), "0.8");
    assert_eq!(shortest(0.8), "0.8");
    assert_eq!(shortest(0.123_456_789), "0.123456789");
    assert_eq!(shortest(40.), "40");
}
