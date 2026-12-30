//! Tests of [`dock`].
use super::testing::Log;
use crate::controls::*;
use crate::{
    Command, Cx, Entity, Find, Icon, Key, KeyEvent, MenuItem, Modifiers, PointerButton, Role, Side,
    TestUi, Ui, Value, View, WindowId, theme,
};

const HALF: SplitPosition = SplitPosition::Fraction(0.5);

struct Note(&'static str, Value<String>);
impl View for Note {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            ui.label(format!("the {}", self.0));
            ui.text_input(&self.1).placeholder(self.0).width(60.);
        });
    }
}
fn note(name: &'static str) -> Entity<Note> {
    Entity::new(Note(name, Value::default()))
}
struct Desk {
    state: DockState,
    log: Log,
    /// Only writes down what the user wants to close.
    asks: bool,
}
impl View for Desk {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let empty = ui.content(|_, ui| {
            ui.label("nothing is open");
        });
        let mut dock = dock(&self.state)
            .empty(empty)
            .on_commit(ui, |this, layout, _| {
                this.log.add(layout.panels().concat());
            });
        if self.asks {
            dock = dock.on_close(ui, |this, name, _| {
                this.log.add(format!("?{name}"));
            });
        }
        ui.add(dock);
    }
}
/// `a` and `b` beside `c` above `d`, in a window of 601 by 401.
fn state() -> DockState {
    let state = DockState::new(DockNode::row(
        HALF,
        DockNode::tabs(["a", "b"]),
        DockNode::column(HALF, DockNode::tabs(["c"]), DockNode::tabs(["d"])),
    ));
    for name in ["a", "b", "c", "d"] {
        state.add(
            name,
            DockPanel::new(format!("Panel {}", name.to_uppercase()), &note(name)),
        );
    }
    state
}
fn desk(state: &DockState) -> (TestUi<Desk>, Log) {
    let log = Log::default();
    let desk = Desk {
        state: state.clone(),
        log: log.clone(),
        asks: false,
    };
    (TestUi::new(desk, [601., 401.]), log)
}
/// The tab of `A` has the title "Panel A".
fn title(name: &str) -> String {
    match name.len() {
        1 => format!("Panel {name}"),
        _ => name.to_owned(),
    }
}
fn tab(name: &str) -> Find {
    Find::from((Role::Tab, &*title(name)))
}
fn main(state: &DockState) -> String {
    state.layout().main.to_string()
}
fn with(key: Key, set: impl Fn(&mut Modifiers)) -> KeyEvent {
    let mut event = KeyEvent::from(key);
    set(&mut event.modifiers);
    event
}
/// Drags a tab to a point of a window.
fn drag(t: &mut TestUi<Desk>, name: &str, to: (WindowId, [f32; 2])) -> bool {
    t.grab(tab(name));
    t.drag_to(to);
    t.release()
}

#[test]
fn inline_content_retains_the_editor_across_page_switches_and_releases_the_owner() {
    struct Workspace {
        visible: Value<bool>,
        text: Value<String>,
        saves: u32,
    }
    impl View for Workspace {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let state = ui.keep("workspace", || {
                let state = DockState::new(DockNode::tabs(["edit"]));
                let body = ui.content(|this, ui| {
                    ui.column().show(|ui| {
                        ui.text_input(&this.text).accessibility_label("Note");
                        ui.button("Save").on_click(|this, cx| {
                            this.saves += 1;
                            cx.notify();
                        });
                        ui.label(format!("Saved {}", this.saves));
                    });
                });
                state.add("edit", DockPanel::new("Editor", &Entity::new(body)));
                state
            });
            ui.when(
                |this| this.visible.get(),
                move |_, ui| {
                    ui.add(dock(&state)).fill();
                },
            );
        }
    }
    let visible = Value::new(true);
    let root = Entity::new(Workspace {
        visible: visible.clone(),
        text: Value::default(),
        saves: 0,
    });
    let weak = root.downgrade();
    let mut t = TestUi::of(&root, [500., 300.]);
    t.click((Role::TextInput, "Note"));
    t.commit("ping!");
    t.key(Key::Left);
    t.key(with(Key::Left, |m| m.shift = true));
    assert_eq!(t.selected_range(), Some(3..4));
    visible.set(false);
    t.settle();
    assert!(!t.has(Role::TextInput));
    visible.set(true);
    t.settle();
    assert_eq!(t.selected_range(), Some(3..4));
    t.commit("X");
    assert_eq!(t.read(|view| view.text.get()), "pinX!");
    t.key(Key::Char('z').with_command());
    assert_eq!(t.read(|view| view.text.get()), "ping!");
    t.click("Save");
    t.find("Saved 1");
    assert!(t.warnings().is_empty(), "{:?}", t.warnings());
    drop(t);
    drop(root);
    assert!(weak.upgrade().is_none());
}

#[test]
fn a_tab_goes_where_the_user_drops_it() {
    let state = state();
    let (mut t, log) = desk(&state);
    let here = t.current();
    t.click(tab("B"));
    assert!(t.has("the b") && !t.has("the a"));
    assert_eq!(log.take(), "abcd");
    // On the right half of the other tab, and on the left half of it.
    let [x, y, w, _] = t.find(tab("B")).rect;
    assert!(drag(&mut t, "A", (here, [x + w - 4., y + 9.])));
    assert_eq!(
        main(&state),
        r#"(row 0.5 (tabs "b" *"a") (column 0.5 (tabs "c") (tabs "d")))"#
    );
    let [x, y, ..] = t.find(tab("B")).rect;
    assert!(drag(&mut t, "A", (here, [x + 4., y + 9.])));
    assert_eq!(state.layout().panels().concat(), "abcd");
    // Behind the last tab of other tabs, and to each side.
    assert!(drag(&mut t, "A", (here, [560., 9.])));
    assert_eq!(state.layout().panels().concat(), "bcad");
    for (to, layout) in [
        (
            [320., 100.],
            r#"(row 0.5 (tabs "b") (column 0.5 (row 0.5 (tabs "a") (tabs "c")) (tabs "d")))"#,
        ),
        (
            [590., 100.],
            r#"(row 0.5 (tabs "b") (column 0.5 (row 0.5 (tabs "c") (tabs "a")) (tabs "d")))"#,
        ),
        (
            [450., 395.],
            r#"(row 0.5 (tabs "b") (column 0.5 (tabs "c") (column 0.5 (tabs "d") (tabs "a"))))"#,
        ),
        (
            [150., 40.],
            r#"(row 0.5 (column 0.5 (tabs "a") (tabs "b")) (column 0.5 (tabs "c") (tabs "d")))"#,
        ),
        (
            [150., 320.],
            r#"(row 0.5 (tabs "b" *"a") (column 0.5 (tabs "c") (tabs "d")))"#,
        ),
    ] {
        assert!(drag(&mut t, "A", (here, to)), "{to:?}");
        assert_eq!(main(&state), layout, "{to:?}");
    }
    assert!(t.has("the a"));
    // The only panel of its tabs has no other place there, and its own tabs are no new place.
    log.take();
    assert!(!drag(&mut t, "C", (here, [320., 100.])));
    assert!(!drag(&mut t, "A", (here, [150., 200.])));
    assert_eq!(log.take(), "");
    assert_eq!(t.unnamed(), []);
}
#[test]
fn a_preview_shows_the_new_place_and_escape_ends_the_drag() {
    let state = state();
    let (mut t, log) = desk(&state);
    let here = t.current();
    let before = state.layout();
    let shown = |t: &mut TestUi<Desk>| {
        let all = t.find_all(Find::default());
        let room = all.iter().find(|e| e.background == theme::ACCENT_SUBTLE);
        let room = room.map(|e| e.rect);
        let picture = t.picture(1.);
        let accent = [crate::Theme::dark(), crate::Theme::light()].map(|theme| {
            let color = theme.color(theme::ACCENT);
            color.map(|part| (part * 255.).round() as u8)
        });
        // The CPU can round a color by one step.
        let is_near = |a: &[u8; 4], b: &[u8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) < 2);
        let is_line = |x: &u32| {
            accent
                .iter()
                .any(|color| is_near(color, &picture.pixel([*x, 14])))
        };
        let line = (300..600).find(is_line).filter(|_| room.is_none());
        (room, line)
    };
    t.grab(tab("A"));
    assert_eq!(shown(&mut t).0, None);
    t.drag_to((here, [590., 100.]));
    // The first pane takes 150 pixels and the divider takes one of the 300.
    assert_eq!(shown(&mut t), (Some([452., 0., 149., 200.]), None));
    t.drag_to((here, [450., 120.]));
    assert_eq!(shown(&mut t), (Some([301., 0., 300., 200.]), None));
    // Between tabs, a line shows it.
    let [x, y, w, _] = t.find(tab("C")).rect;
    t.drag_to((here, [x + 3., y + 9.]));
    assert_eq!(shown(&mut t), (None, Some(x.round() as u32)));
    t.drag_to((here, [x + w + 40., y + 9.]));
    assert_eq!(shown(&mut t).1, Some((x + w).round() as u32 - 2));
    t.key(Key::Escape);
    assert_eq!(shown(&mut t), (None, None));
    assert!(!t.release());
    assert_eq!(state.layout(), before);
    assert_eq!((log.take(), t.windows().len()), (String::new(), 1));
}
#[test]
fn a_panel_gets_a_window_and_comes_home() {
    let state = state();
    let (mut t, log) = desk(&state);
    let before = state.layout().main;
    let here = t.current();
    t.click("a");
    t.write("kept");
    t.grab(tab("A"));
    t.drag_outside();
    assert!(!t.release());
    assert_eq!(log.take(), "bcda");
    assert_eq!(t.windows().len(), 2);
    assert_eq!(
        main(&state),
        r#"(row 0.5 (tabs "b") (column 0.5 (tabs "c") (tabs "d")))"#
    );
    let window = t.windows()[1];
    t.switch_to(window);
    assert_eq!(t.requested().title, "Panel A");
    assert!(t.has("kept"));
    // As large as it was.
    assert_eq!(state.layout().windows[0].size, [300., 401.]);
    // Another panel comes to it, and beside it.
    t.switch_to(here);
    assert!(drag(&mut t, "D", (window, [150., 390.])));
    assert_eq!(
        state.layout().windows[0].node.to_string(),
        r#"(column 0.5 (tabs "a") (tabs "d"))"#
    );
    // The window ends with its last panel, and both have their old places.
    t.switch_to(window);
    assert!(drag(&mut t, "A", (here, [10., 9.])));
    t.switch_to(window);
    assert_eq!(t.requested().title, "Panel D");
    log.take();
    assert!(t.request_close());
    assert_eq!(log.take(), "abcd");
    assert_eq!(state.layout().main, before);
    assert_eq!((t.windows(), state.layout().windows), (vec![here], vec![]));
    assert!(t.has("kept"));
}
#[test]
fn the_layout_stays_when_the_application_ends() {
    let state = state();
    state.move_panel("b", DockTarget::Window);
    let (mut t, log) = desk(&state);
    assert_eq!(t.windows().len(), 2);
    let before = state.layout();
    // The windows of the panels do not keep the application running.
    assert!(t.request_close());
    assert!(t.has_quit());
    drop(t);
    assert_eq!((state.layout(), log.take()), (before, String::new()));
    // The same state in a new window opens them again.
    let (t, _) = desk(&state);
    assert_eq!(t.windows().len(), 2);
}
#[test]
fn a_stored_window_opens_at_its_place() {
    let text = r#"(tabs "a" *"b") (window 320 240 -30 45.5 (tabs "c"))
        (window 200 100 (tabs "gone")) (closed "d")"#;
    let layout: DockLayout = text.parse().unwrap();
    assert_eq!(layout.to_string().parse(), Ok(layout.clone()));
    let state = state();
    state.set_layout(&layout);
    let (mut t, _) = desk(&state);
    // A window without a panel that exists does not open.
    assert_eq!(t.windows().len(), 2);
    let now = state.layout();
    let window = &now.windows[0];
    assert_eq!(
        (window.size, window.position),
        ([320., 240.], Some([-30., 45.5]))
    );
    // An unknown panel keeps its place, for the case that it comes back.
    assert_eq!(now.windows[1].node, DockNode::tabs(["gone"]));
    state.add("gone", DockPanel::new("Back", &note("e")));
    t.settle();
    assert_eq!(t.windows().len(), 3);
    // `d` is closed, and has its place in the default layout.
    assert!(!state.is_open("d") && !t.has(tab("D")));
    assert!(state.open("d"));
    t.settle();
    assert!(t.has(tab("D")) && t.has("the d"));
}
#[test]
fn the_new_window_is_where_the_pointer_was() {
    let text = r#"(tabs "a") (window 320 240 100 50 (tabs "b" "c"))"#;
    let state = state();
    state.set_layout(&text.parse().unwrap());
    let (mut t, _) = desk(&state);
    t.switch_to(t.windows()[1]);
    t.grab(tab("C"));
    let from = t.find(tab("C")).center();
    t.drag_outside();
    t.release();
    let position = state.layout().windows[1].position.unwrap();
    // The grab moves the pointer by 5, and it holds the window a little inside.
    assert_eq!(
        position,
        [100. + from[0] + 5. - 40., 50. + from[1] + 5. - 12.]
    );
}
#[test]
fn a_text_that_is_no_layout_is_refused() {
    for text in [
        "",
        "(",
        "tabs",
        "(tabs",
        r#"(tabs "a"#,
        r#"(tabs a)"#,
        "(row 0.5 (tabs))",
        "(row x (tabs) (tabs))",
        "(row NaN (tabs) (tabs))",
        "(row infpx (tabs) (tabs))",
        "(tabs) (window 1 (tabs))",
        "(tabs) (window 1 2 3 (tabs))",
        "(tabs) (other)",
        "(tabs) x",
        "(tabs))",
    ] {
        let error = text.parse::<DockLayout>().unwrap_err();
        assert!(error.to_string().starts_with("no layout"), "{text}");
    }
    // Too deep, which would need much of the stack.
    let deep = format!(
        "{}(tabs){}",
        "(row 1 (tabs) ".repeat(9999),
        ")".repeat(9999)
    );
    assert!(deep.parse::<DockLayout>().is_err());
    let odd = DockLayout::from(DockNode::tabs([r#"a "b" \ (c)"#, "", "ü*"]));
    assert_eq!(odd.to_string().parse(), Ok(odd));
}
#[test]
fn a_strange_layout_does_no_harm() {
    let state = state();
    let twice = DockNode::row(
        SplitPosition::Pixels(f32::NAN),
        DockNode::tabs(["a", "a", "b"]),
        DockNode::column(
            SplitPosition::Fraction(-3.),
            DockNode::tabs(["b", "a"]),
            DockNode::Tabs {
                panels: vec!["c".into()],
                selected: 7,
            },
        ),
    );
    state.set_layout(&twice.into());
    assert_eq!(
        main(&state).replace("0.5", ""),
        r#"(row  (tabs "a" "b") (column  (tabs "c") (tabs "d")))"#
    );
    let (mut t, _) = desk(&state);
    assert!(t.has("the a") && t.has("the d"));
    state.set_layout(&DockLayout {
        closed: ["a", "b", "c", "d"].map(str::to_owned).into(),
        ..DockLayout::default()
    });
    t.settle();
    assert!(t.has("nothing is open"));
    state.open("c");
    t.settle();
    assert!(t.has("the c") && !t.has("nothing is open"));
    state.reset();
    t.settle();
    assert!(["the a", "the c", "the d"].iter().all(|text| t.has(*text)));
}
#[test]
fn a_new_panel_gets_its_default_place_in_an_old_layout() {
    let state = state();
    // From a time before `c`.
    state.set_layout(&r#"(row 200px (tabs "b" "a") (tabs "d"))"#.parse().unwrap());
    assert_eq!(
        main(&state),
        r#"(row 200px (tabs "b" "a") (column 0.5 (tabs "c") (tabs "d")))"#
    );
}
#[test]
fn omitted_panels_stay_hidden_across_a_save_and_an_ordinary_restore() {
    let layout: DockLayout =
        r#"(tabs "gone" "a" *"b") (window 320 240 (tabs "d")) (closed "a" "old")"#
            .parse()
            .unwrap();
    let dock = state();
    dock.set_layout_hiding_missing(&layout);
    let saved = dock.layout();
    assert!(dock.is_visible("b") && dock.is_visible("d"));
    assert!(!dock.is_open("a") && !dock.is_open("c"));
    assert_eq!(saved.closed, ["a", "old", "c"]);
    assert_eq!(saved.windows, layout.windows);
    assert!(saved.panels().contains(&"gone"));
    assert!(saved.panels().contains(&"c"));

    let restored = state();
    restored.set_layout(&saved.to_string().parse().unwrap());
    assert_eq!(restored.layout(), saved);
    restored.add("gone", DockPanel::new("Back", &note("e")));
    let (mut t, _) = desk(&restored);
    assert!(t.has("the b") && t.has("Back"));
    assert!(!t.has(tab("A")) && !t.has(tab("C")));
    assert!(restored.open("c"));
    t.settle();
    assert!(t.has("the c"));
    assert_eq!(restored.layout().closed, ["a", "old"]);
}

#[test]
fn hiding_missing_panels_works_before_registration_and_preserves_selected_names() {
    let dock = DockState::new(DockNode::tabs(["a", "b", "c"]));
    let stored = r#"(tabs "b" *"c") (closed "a")"#.parse().unwrap();
    dock.set_layout_hiding_missing(&stored);
    for name in ["a", "b", "c"] {
        dock.add(name, DockPanel::new(name, &note(name)));
    }
    assert_eq!(main(&dock), r#"(tabs "a" "b" *"c")"#);
    assert_eq!(dock.layout().closed, ["a"]);
    assert!(dock.is_visible("c") && !dock.is_open("a"));
    dock.set_layout_hiding_missing(&DockLayout::default());
    assert!(!["a", "b", "c"].iter().any(|name| dock.is_open(name)));
    dock.reset();
    assert!(dock.is_visible("a") && dock.is_open("b") && dock.is_open("c"));
}

#[test]
fn a_closed_panel_opens_where_it_was() {
    let state = state();
    let (mut t, log) = desk(&state);
    let before = state.layout();
    t.click(Find::from((Role::Button, "Close")).inside(tab("C")));
    assert_eq!(log.take(), "abcd");
    assert!(!state.is_open("c") && !t.has("the c"));
    // `d` has all of the room.
    assert_eq!(t.find(tab("D")).rect[1], 0.);
    state.open("c");
    t.settle();
    assert_eq!(state.layout(), before);
    // The next tab shows, and otherwise the one before.
    state.open("b");
    state.close("b");
    assert!(state.is_visible("a"));
    state.open("b");
    state.open("a");
    state.close("a");
    assert!(state.is_visible("b") && !state.open("gone"));
    // All of them.
    for name in ["b", "c", "d"] {
        state.close(name);
    }
    t.settle();
    assert!(t.has("nothing is open"));
    // The middle button closes too.
    state.open("d");
    t.settle();
    t.hover(tab("D"));
    t.window().pointer_pressed(PointerButton::Middle);
    t.window().pointer_cancelled(PointerButton::Middle);
    t.settle();
    assert!(state.is_open("d"));
    t.window().pointer_pressed(PointerButton::Middle);
    t.window().pointer_released(PointerButton::Middle);
    t.settle();
    assert!(!state.is_open("d"));
}
#[test]
fn a_panel_can_refuse() {
    let state = state();
    let closable = Value::new(false);
    let fixed = DockPanel::new("Panel A", &note("a"))
        .movable(false)
        .closable(&closable);
    state.add("a", fixed);
    state.add("c", DockPanel::new("Panel C", &note("c")).detachable(false));
    let log = Log::default();
    let desk = Desk {
        state: state.clone(),
        log: log.clone(),
        asks: true,
    };
    let mut t = TestUi::new(desk, [601., 401.]);
    let close = |name: &str| Find::from((Role::Button, "Close")).inside(tab(name));
    assert!(!t.has(close("A")));
    t.click(tab("A"));
    t.key(Key::Delete);
    t.key(with(Key::Right, |m| m.alt = true));
    assert_eq!(
        (log.take(), main(&state)),
        (String::new(), state.layout().main.to_string())
    );
    closable.set(true);
    t.settle();
    // The application decides, and does nothing here.
    t.click(close("A"));
    assert_eq!(log.take(), "?a abcd");
    assert!(state.is_open("a"));
    t.grab(tab("C"));
    t.drag_outside();
    t.release();
    assert_eq!(t.windows().len(), 1);
    // Nor does it go into the window of another panel.
    state.move_panel("b", DockTarget::Window);
    t.settle();
    let window = t.windows()[1];
    assert!(!drag(&mut t, "C", (window, [50., 100.])));
    // A panel of another dock is none of this one.
    let other = self::state();
    let second = t.open(
        &Entity::new(Desk {
            state: other,
            log,
            asks: false,
        }),
        [601., 401.],
    );
    let here = t.current();
    t.switch_to(second);
    assert!(!drag(&mut t, "C", (here, [150., 100.])));
}
#[test]
fn the_keys_reach_everything() {
    let state = state();
    let (mut t, log) = desk(&state);
    let alt = |key| with(key, |m| m.alt = true);
    let focused = |t: &TestUi<Desk>| {
        let e = t.focused().expect("the tabs have the focus");
        assert_eq!(e.role, Role::TabList);
        let all = t.find_all(Role::Tab).into_iter();
        let now = all.filter(|tab| tab.border_color == theme::FOCUS);
        now.map(|tab| tab.name.replace("Panel ", ""))
            .collect::<String>()
    };
    t.key(Key::Tab);
    assert_eq!(focused(&t), "A");
    for (key, tab) in [
        (Key::Right, "B"),
        (Key::Right, "A"),
        (Key::Left, "B"),
        (Key::Home, "A"),
        (Key::End, "B"),
    ] {
        t.key(key);
        assert_eq!(focused(&t), tab, "{key:?}");
    }
    log.take();
    // Along the tabs, into the next ones, down, and back to the left.
    for (key, panels) in [
        (Key::Left, "bacd"),
        (Key::Right, "abcd"),
        (Key::Right, "abcd"),
        (Key::Down, "acdb"),
        (Key::Left, "acbd"),
        (Key::Left, "abcd"),
    ] {
        t.key(alt(key));
        assert_eq!(state.layout().panels().concat(), panels, "{key:?}");
        assert_eq!(focused(&t), "B", "{key:?}");
    }
    assert_eq!(log.take(), "bacd abcd abcd acdb acbd abcd");
    // From inside of a panel.
    t.click(tab("A"));
    t.click("a");
    assert!(t.key(with(Key::Tab, |m| m.control = true)));
    assert_eq!(focused(&t), "B");
    assert!(t.key(with(Key::PageUp, |m| m.control = true)));
    assert_eq!(focused(&t), "A");
    t.click("a");
    for tab in ["C", "D", "A"] {
        t.key(Key::F(6));
        assert_eq!(focused(&t), tab);
    }
    t.key(with(Key::F(6), |m| m.shift = true));
    assert_eq!(focused(&t), "D");
    // The focus stays in the dock when the tabs end.
    t.key(Key::Delete);
    assert!(!state.is_open("d"));
    assert_eq!(focused(&t), "C");
    t.key(Key::Delete);
    t.key(Key::Delete);
    assert_eq!(focused(&t), "B");
}
#[test]
fn the_menu_of_a_tab_moves_and_closes() {
    let state = state();
    let (mut t, _) = desk(&state);
    let choose = |t: &mut TestUi<Desk>, name: &str, item: &str| {
        t.click(tab(name));
        t.key(Key::Menu);
        t.click((Role::MenuItem, item));
        assert!(!t.has(Role::Menu), "{item}");
    };
    choose(&mut t, "A", "Split down");
    assert!(main(&state).starts_with(r#"(row 0.5 (column 0.5 (tabs "b") (tabs "a"))"#));
    choose(&mut t, "A", "Move to a new window");
    assert_eq!(state.layout().windows.len(), 1);
    t.switch_to(t.windows()[1]);
    choose(&mut t, "A", "Move to the main window");
    assert!(main(&state).starts_with(r#"(row 0.5 (column 0.5 (tabs "b") (tabs "a"))"#));
    choose(&mut t, "C", "Maximize");
    assert_eq!(state.maximized().as_deref(), Some("c"));
    assert!(t.has("the c") && !t.has("the a") && !state.is_visible("a"));
    choose(&mut t, "C", "Restore");
    assert!(t.has("the a"));
    t.double_click(tab("D"));
    assert!(!t.has("the a"));
    // Another panel that opens ends it.
    state.open("a");
    t.settle();
    assert!(t.has("the c") && state.maximized().is_none());
    choose(&mut t, "D", "Close");
    assert!(!state.is_open("d"));
}
#[test]
fn the_application_translates_the_menu() {
    let (mut t, _) = desk(&state());
    t.update(|_, cx| cx.set_texts(|text| format!("<{}>", text.english())));
    t.click(tab("A"));
    t.key(Key::Menu);
    assert!(t.has((Role::MenuItem, "<Split right>")) && t.has((Role::Button, "<Close>")));
}
#[test]
fn the_application_changes_the_menu_and_adds_buttons() {
    struct Own(DockState, Value<String>);
    impl View for Own {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let run = |this: &mut Self, _: &mut Cx<'_, Self>| this.1.update(|log| log.push('!'));
            let pin = MenuItem::new("Pin").on_click(ui, run);
            let split = MenuItem::new("Split")
                .icon(Icon::COLUMNS_2)
                .on_click(ui, run);
            ui.add(
                dock(&self.0)
                    .tab_menu(move |name, menu| match name {
                        "a" => menu.item(pin.clone()),
                        _ => crate::Menu::new(""),
                    })
                    .tab_actions(move |name| match name {
                        "a" => vec![split.clone()],
                        _ => vec![],
                    }),
            );
        }
    }
    let (state, log) = (state(), Value::default());
    let mut t = TestUi::new(Own(state, log.clone()), [601., 401.]);
    t.click((Role::Button, "Split"));
    t.click(tab("A"));
    t.key(Key::Menu);
    t.click("Pin");
    assert_eq!(log.get(), "!!");
    t.click(tab("B"));
    assert!(!t.has((Role::Button, "Split")));
    t.key(Key::Menu);
    assert!(!t.has(Role::Menu));
}
#[test]
fn tabs_without_room_are_in_a_menu() {
    let names: Vec<String> = (0..12).map(|n| format!("panel {n}")).collect();
    let state = DockState::new(DockNode::tabs(names.clone()));
    for name in &names {
        state.add(name.clone(), DockPanel::new(name, &note("a")));
    }
    let (mut t, _) = desk(&state);
    let is_whole = |t: &TestUi<Desk>, name: &str| {
        let tab = t.find_all(tab(name)).pop();
        tab.is_some_and(|tab| tab.rect == tab.visible)
    };
    assert!(is_whole(&t, "panel 0") && !is_whole(&t, "panel 11"));
    t.click((Role::Button, "All tabs"));
    t.click((Role::MenuItem, "panel 11"));
    assert!(state.is_visible("panel 11"));
    assert!(is_whole(&t, "panel 11"), "{:?}", t.find(tab("panel 11")));
    // Overflow persists, but its viewport can change under the selected tab.
    t.resize([290., 400.]);
    assert!(is_whole(&t, "panel 11"));
    state.open("panel 0");
    t.settle();
    assert!(is_whole(&t, "panel 0"));
    // With enough room, there is no menu.
    t.resize([1600., 400.]);
    assert!(!t.has((Role::Button, "All tabs")));
    // The tabs fit only if the hidden button gives its space back.
    let width = t.find(Role::TabList).rect[2].ceil() + 1.;
    t.resize([width, 400.]);
    assert!(!t.has((Role::Button, "All tabs")));
    assert!(is_whole(&t, "panel 11"));
    assert_eq!(t.warnings(), []);
}
#[test]
fn a_flexible_toolbar_keeps_its_share_as_the_overflow_menu_appears() {
    struct Tools(DockState);
    impl View for Tools {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let tools = ui.content(|_, ui| {
                ui.block().fill_width_weight(2.).height(24.).key("tools");
            });
            ui.add(dock(&self.0).tab_content(move |_| Some(tools.clone())));
        }
    }
    let state = DockState::new(DockNode::tabs(["first", "second"]));
    let title = Value::new("Analysis".to_owned());
    state.add("first", DockPanel::new(&title, &note("a")));
    state.add("second", DockPanel::new("Watches", &note("b")));
    let mut t = TestUi::new(Tools(state), [1200., 400.]);
    let width = t.find(Role::TabList).rect[2].ceil() + 1.;
    t.resize([3. * width, 400.]);
    let toolbar = t.find(Find::key("tools")).rect;
    assert_eq!(toolbar[0], width);
    assert!(!t.has((Role::Button, "All tabs")));
    let watches = t.find(tab("Watches"));
    assert_eq!(watches.visible, watches.rect);
    t.click(tab("Watches"));
    for name in [
        "Analysis of the entire project",
        "A longer analysis of the entire project",
    ] {
        title.set(name.to_owned());
        t.settle();
        assert!(t.has((Role::Button, "All tabs")));
        assert_eq!(t.find(Find::key("tools")).rect, toolbar);
        let watches = t.find(tab("Watches"));
        assert_eq!(watches.visible, watches.rect);
    }
    title.set("Analysis".into());
    t.settle();
    assert!(!t.has((Role::Button, "All tabs")));
    assert_eq!(t.find(Find::key("tools")).rect, toolbar);
    t.key(Key::Home);
    let first = t.find(tab("Analysis"));
    assert_eq!(first.selected, Some(true));
    assert_eq!(first.visible, first.rect);
    assert_eq!(t.warnings(), []);
}
#[test]
fn local_dock_sizes_apply_to_both_axes_and_keep_the_grab_margin() {
    struct Custom(DockState);
    impl View for Custom {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.add(dock(&self.0).divider_size(5.).tab_height(32.));
        }
    }
    let state = state();
    let saved = state.layout();
    let mut t = TestUi::new(Custom(state.clone()), [605., 405.]);
    assert_eq!(t.find(tab("A")).rect[3], 32.);
    assert_eq!(
        t.find((Role::TabPanel, "Panel A")).rect,
        [0., 32., 300., 373.]
    );
    assert_eq!(
        t.find((Role::TabPanel, "Panel D")).rect,
        [305., 237., 300., 168.]
    );
    assert_eq!(
        t.find((Role::Splitter, "Panel A")).rect,
        [297., 0., 11., 405.]
    );
    assert_eq!(
        t.find((Role::Splitter, "Panel C")).rect,
        [305., 197., 300., 11.]
    );
    assert_eq!(state.layout(), saved);
    t.grab(tab("A"));
    t.drag_to((t.current(), [590., 100.]));
    let preview = t
        .find_all(Find::default())
        .into_iter()
        .find(|e| e.background == theme::ACCENT_SUBTLE)
        .unwrap()
        .rect;
    assert!(t.release());
    let [x, y, w, h] = t.find((Role::TabPanel, "Panel A")).rect;
    assert_eq!(preview, [x, y - 32., w, h + 32.]);
    state.set_layout(&saved);
    t.settle();
    t.drag((Role::Splitter, "Panel C"), [0., 300.]);
    assert_eq!(t.find((Role::TabPanel, "Panel D")).rect[3], 72. - 32.);
    assert_eq!(t.warnings(), []);
}

#[test]
fn a_bar_keeps_least_sizes() {
    let state = state();
    let (mut t, log) = desk(&state);
    let bar = |t: &TestUi<Desk>, name: &str| t.find(Find::from((Role::Splitter, &*title(name))));
    assert_eq!(
        (bar(&t, "A").rect, bar(&t, "A").number),
        ([297., 0., 7., 401.], Some(50.))
    );
    t.drag((Role::Splitter, "Panel A"), [-290., 0.]);
    assert_eq!(bar(&t, "A").rect[0], 96. - 3.);
    assert_eq!(log.take(), "abcd");
    t.drag((Role::Splitter, "Panel C"), [0., 300.]);
    assert_eq!(bar(&t, "C").rect[1], 400. - 72. - 3.);
    // The keys, and Escape during a drag.
    t.key(Key::Tab);
    while t.focused().is_none_or(|e| e.role != Role::Splitter) {
        t.key(Key::Tab);
    }
    t.key(Key::Right);
    assert_eq!(bar(&t, "A").rect[0], 96. + 16. - 3.);
    let before = state.layout();
    t.hover((Role::Splitter, "Panel A"));
    t.window().pointer_pressed(PointerButton::Primary);
    t.window().pointer_moved([400., 200.]);
    t.settle();
    assert_ne!(state.layout(), before);
    t.key(Key::Escape);
    t.window().pointer_released(PointerButton::Primary);
    t.settle();
    assert_eq!(state.layout(), before);
    log.take();
    t.hover((Role::Splitter, "Panel A"));
    t.window().pointer_pressed(PointerButton::Primary);
    t.window().pointer_moved([400., 200.]);
    t.settle();
    assert_ne!(state.layout(), before);
    t.window().pointer_cancelled(PointerButton::Primary);
    t.settle();
    assert_eq!(state.layout(), before);
    assert_eq!(log.take(), "");
    // Too small for all of them, the dock scrolls, and what is there stays large enough.
    t.resize([150., 100.]);
    let [_, _, w, h] = t.find(Find::role(Role::TabPanel).nth(0)).rect;
    assert!(w >= 96. && h >= 40., "{w} {h}");
    t.resize([601., 401.]);
    assert_eq!(state.layout(), before);
}
#[test]
fn a_position_in_pixels_stays() {
    let state = DockState::new(DockNode::row(
        SplitPosition::Pixels(200.),
        DockNode::tabs(["a"]),
        DockNode::tabs(["b"]),
    ));
    state.add("a", DockPanel::new("Panel A", &note("a")));
    state.add("b", DockPanel::new("B", &note("b")));
    let (mut t, _) = desk(&state);
    t.resize([901., 401.]);
    assert_eq!(t.find((Role::Splitter, "Panel A")).rect[0], 197.);
    t.drag((Role::Splitter, "Panel A"), [30., 0.]);
    assert_eq!(main(&state), r#"(row 230px (tabs "a") (tabs "b"))"#);
}
#[test]
fn a_tab_follows_its_panel() {
    let state = state();
    let (title, is_modified) = (Value::new("Draft".to_owned()), Value::new(false));
    let panel = DockPanel::new(&title, &note("a"))
        .modified(&is_modified)
        .icon(Icon::FILE);
    state.add("a", panel);
    let (mut t, _) = desk(&state);
    let draft = t.find(tab("Draft"));
    assert_eq!(
        (draft.selected, draft.description.as_str()),
        (Some(true), "")
    );
    assert_eq!(t.find((Role::TabPanel, "Draft")).rect[0], 0.);
    title.set("Letter".into());
    is_modified.set(true);
    t.settle();
    assert_eq!(t.find(tab("Letter")).description, "Modified");
    assert_eq!(t.unnamed(), []);
}
#[test]
fn a_dock_works_in_a_dialog_and_when_disabled() {
    struct Page(DockState, Value<Option<()>>, Value<bool>);
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.dialog(&self.1, |this, (), ui| {
                ui.stack()
                    .width(500.)
                    .height(300.)
                    .disabled(&this.2)
                    .show(|ui| {
                        ui.add(dock(&this.0));
                    });
            });
        }
    }
    let (state, is_disabled) = (state(), Value::new(false));
    let page = Page(state.clone(), Value::new(Some(())), is_disabled.clone());
    let mut t = TestUi::new(page, [601., 401.]);
    t.click(tab("B"));
    assert!(t.has("the b"));
    let end = (t.current(), t.find((Role::TabPanel, "Panel C")).center());
    t.grab(tab("B"));
    t.drag_to(end);
    assert!(t.release());
    assert_eq!(state.layout().panels().concat(), "acbd");
    is_disabled.set(true);
    t.settle();
    t.window().pointer_moved(end.1);
    assert!(t.find(tab("B")).is_disabled);
}
#[test]
fn sides_are_those_of_the_target() {
    let state = state();
    for (side, layout) in [
        (Side::Left, r#"(row 0.5 (tabs "a") (tabs "d"))"#),
        (Side::Right, r#"(row 0.5 (tabs "d") (tabs "a"))"#),
        (Side::Above, r#"(column 0.5 (tabs "a") (tabs "d"))"#),
        (Side::Below, r#"(column 0.5 (tabs "d") (tabs "a"))"#),
    ] {
        assert!(state.move_panel("a", DockTarget::Beside("d", side)));
        assert!(main(&state).contains(layout), "{side:?} {}", main(&state));
    }
}

/// A view around the dock with commands, and a panel with one of its own.
struct Shell {
    state: DockState,
    save: Command,
    wide: Command,
    is_changed: Value<bool>,
    question: Value<Option<u8>>,
    log: Log,
}
impl View for Shell {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let is_changed = |this: &Self| this.is_changed.get();
        ui.on_mount(|this, cx| {
            let file = crate::Menu::new("File").item(MenuItem::command(&this.save));
            cx.set_menus(crate::MenuBar::new().menu(file));
        });
        ui.column()
            .fill()
            .on_command_when(&self.save, is_changed, |this, _| this.log.add("page"))
            .on_command(&self.wide, |_, cx| {
                cx.window().expect("a key ran it").set_fullscreen(true);
            })
            .show(|ui| {
                ui.button("Disk").command(&self.save);
                ui.add(dock(&self.state));
                ui.dialog(&self.question, |_, _, ui| {
                    ui.button("Yes");
                });
            });
    }
}
struct Editor {
    save: Command,
    is_own: Value<bool>,
    question: Value<Option<u8>>,
    log: Log,
}
impl View for Editor {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.part(|this, ui| {
            let mut all = ui.column();
            if this.is_own.get() {
                all = all.on_command(&this.save, |this, _| this.log.add("panel"));
            }
            all.show(|ui| {
                ui.button("Editor");
                ui.dialog(&this.question, |_, _, ui| {
                    ui.button("No");
                });
            });
        });
    }
}
#[test]
fn commands_of_the_page_work_in_all_windows() {
    let log = Log::default();
    let save = Command::new("Save").with_shortcut(Key::Char('s').with_command());
    let wide = Command::new("Wide").with_shortcut(Key::F(2));
    let editor = Entity::new(Editor {
        save: save.clone(),
        is_own: Value::new(false),
        question: Value::default(),
        log: log.clone(),
    });
    let state = DockState::new(DockNode::tabs(["editor", "other"]));
    state.add("editor", DockPanel::new("Editing", &editor));
    state.add("other", DockPanel::new("Other", &note("other")));
    let shell = Shell {
        state: state.clone(),
        save: save.clone(),
        wide,
        is_changed: Value::new(true),
        question: Value::default(),
        log: log.clone(),
    };
    let mut t = TestUi::new(shell, [601., 401.]);
    let key = Key::Char('s').with_command();
    let main = t.current();
    t.click("Editor");
    assert!(t.key(key));
    assert_eq!(log.take(), "page");

    state.move_panel("editor", DockTarget::Window);
    t.settle();
    let own = t.windows()[1];
    t.switch_to(own);
    t.click("Editor");
    assert!(t.key(key) && save.is_enabled());
    t.choose_menu("Save");
    assert_eq!(log.take(), "page page");
    // The listener runs for the window of its view.
    assert!(t.key(Key::F(2)));
    assert!(!t.requested().is_fullscreen);
    t.switch_to(main);
    assert!(t.requested().is_fullscreen);
    t.switch_to(own);

    // The key and the menu follow the page, also before it has drawn a frame.
    t.read(|shell| shell.is_changed.set(false));
    assert!(t.window().key_pressed(key));
    assert_eq!(log.take(), "");
    t.settle();
    assert!(!save.is_enabled());
    t.read(|shell| shell.is_changed.set(true));
    t.settle();
    assert!(save.is_enabled());

    // A dialog of the main window covers its commands.
    t.read(|shell| shell.question.set(Some(1)));
    t.settle();
    assert!(!save.is_enabled() && !t.key(key));
    t.read(|shell| shell.question.set(None));
    t.settle();
    assert!(save.is_enabled());
    // One of the panel keeps the keys, as in the main window.
    editor.read(|editor| editor.question.set(Some(1)));
    t.settle();
    assert!(!t.key(key));
    editor.read(|editor| editor.question.set(None));
    t.settle();
    assert_eq!(log.take(), "");

    // What the panel handles itself does not leave it.
    editor.read(|editor| editor.is_own.set(true));
    t.settle();
    t.click("Editor");
    assert!(t.key(key));
    assert_eq!(log.take(), "panel");
    assert!(!t.window().needs_frame());
    assert_eq!(t.warnings(), []);
}
#[test]
fn a_panel_decides_about_its_window() {
    let state = DockState::new(DockNode::row(
        SplitPosition::Fraction(0.5),
        DockNode::tabs(["a"]),
        DockNode::tabs(["b", "c"]),
    ));
    let title = Value::new("Log of today".to_owned());
    let log = DockPanel::new("Log", &note("the log")).window_title(&title);
    state.add("a", DockPanel::new("A", &note("the a")));
    state.add("b", log.window(|options| options.size([700., 300.])));
    state.add("c", DockPanel::new("C", &note("the c")));
    let (mut t, _) = desk(&state);
    t.grab((Role::Tab, "Log"));
    t.drag_outside();
    t.release();
    assert_eq!(state.layout().windows[0].size, [700., 300.]);
    let own = t.windows()[1];
    t.switch_to(own);
    assert_eq!(t.requested().title, "Log of today");
    title.set("Log".into());
    t.settle();
    assert_eq!(t.requested().title, "Log");
    // The title follows the panel that shows.
    state.move_panel("c", DockTarget::Tab("b", 1));
    t.settle();
    assert_eq!(t.requested().title, "C");

    // The size from a stored layout counts more.
    t.resize([500., 350.]);
    state.open("b");
    t.settle();
    let stored = state.layout();
    assert_eq!(stored.windows[0].size, [500., 350.]);
    state.reset();
    t.settle();
    assert_eq!(t.windows().len(), 1);
    state.set_layout(&stored);
    t.settle();
    assert_eq!(state.layout().windows[0].size, [500., 350.]);
}

#[test]
fn custom_strip_content_follows_the_active_panel_and_leaves_tabs_reachable() {
    struct Editor(DockState, Value<String>, Log);
    impl View for Editor {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let tools = ui.content(|s, ui| {
                ui.text_input(&s.1).width(86.).accessibility_label("Filter");
            });
            let pin = MenuItem::new("Pin").on_click(ui, |s, _| s.2.add("pin"));
            ui.add(
                dock(&self.0)
                    .tab_height(36.)
                    .tab_content(move |name| (name == "a").then(|| tools.clone()))
                    .tab_actions(move |name| {
                        if name == "a" {
                            vec![pin.clone()]
                        } else {
                            vec![]
                        }
                    }),
            );
        }
    }
    let state = state();
    let log = Log::default();
    let text = Value::default();
    let mut t = TestUi::new(
        Editor(state.clone(), text.clone(), log.clone()),
        [601., 400.],
    );
    let filter = (Role::TextInput, "Filter");
    assert_eq!(t.find(filter).rect[1], t.find(tab("A")).rect[1]);
    t.click(filter);
    t.write("speed");
    assert_eq!(text.get(), "speed");
    t.click("Pin");
    assert_eq!(log.take(), "pin");
    t.click((Role::Button, "All tabs"));
    t.click((Role::MenuItem, "Panel B"));
    assert!(!t.has(filter));
    assert!(!t.has("Pin"));
    state.open("a");
    t.settle();
    assert!(t.has(filter));
    assert_eq!(text.get(), "speed");
    t.click(tab("A"));
    t.key(Key::Menu);
    t.click((Role::MenuItem, "Move to a new window"));
    assert!(!t.has(filter));
    t.switch_to(t.windows()[1]);
    assert!(t.has(filter));
    assert!(t.warnings().is_empty(), "{:?}", t.warnings());
}
