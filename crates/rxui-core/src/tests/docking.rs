//! Content that moves inside of a window and between windows, and the dock on top of it.
use super::{FakeText, Screen, layout::Random};
use crate::{
    ElementRef, Entity, FrameCounts, Key, KeyCode, KeyEvent, ListValue, Modifiers, Movable, Plot,
    PointerButton, RawKeyEvent, Series, Side, Stroke, Ui, Value, View, Window, WindowEvent,
    WindowId, Windows,
    app::{Life, Opening, Stage},
    controls::{
        DockLayout, DockNode, DockPanel, DockState, DockTarget, DockWindow, SplitPosition,
        dock as dock_control,
    },
    files::FileRequest,
    follow::queue_len,
    open::{OpenReply, Opened},
    scene::{Color, VideoId},
    tree::{Kind, NONE},
};
use std::{cell::RefCell, rc::Rc};

type Log = Rc<RefCell<Vec<String>>>;
fn take(log: &Log) -> String {
    log.take().join(" ")
}

/// Windows with one storage, and their screens.
#[derive(Default)]
pub(super) struct Desk {
    pub windows: Windows,
    life: Life,
    engine: FakeText,
    screens: Vec<(WindowId, Screen)>,
    /// Debug builds run everything again, which the logs would contain.
    checks: bool,
    /// What assistive technology knows of some windows.
    #[cfg(feature = "accessibility")]
    readers: Vec<(WindowId, super::access::Reader)>,
}
impl Stage for Desk {
    fn contents(&mut self) -> &mut Windows {
        &mut self.windows
    }
    fn open(&mut self, opening: Opening) -> std::io::Result<()> {
        let size = opening.options.size;
        let id = opening.open(&mut self.windows, size, 2.);
        self.add(id);
        Ok(())
    }
    fn close(&mut self, id: WindowId) {
        Desk::close(self, id);
    }
    fn bring_to_front(&mut self, _: WindowId) {}
    fn minimize(&mut self, _: WindowId) {}
    fn toggle_maximized(&mut self, _: WindowId) {}
    fn ask_for_files(&mut self, _: Option<WindowId>, _: FileRequest) {}
    fn show(&mut self, _: Opened, _: OpenReply) {}
}
impl Desk {
    /// Opens and closes the windows that the application asked for.
    fn serve(&mut self) -> bool {
        let mut life = std::mem::take(&mut self.life);
        life.keeps_running = true;
        let has_served = life.serve(self);
        self.life = life;
        has_served
    }
    pub fn open<V: View>(&mut self, view: &Entity<V>, size: [f32; 2], scale: f32) -> WindowId {
        let id = self.windows.open(view, size, scale);
        self.add(id);
        id
    }
    fn add(&mut self, id: WindowId) {
        self.screens.push((id, Screen::default()));
        #[cfg(debug_assertions)]
        {
            let checks = self.checks;
            self.on(id).set_checks(checks);
        }
    }
    fn close(&mut self, id: WindowId) {
        self.windows.close(id);
        self.screens.retain(|s| s.0 != id);
        #[cfg(feature = "accessibility")]
        self.readers.retain(|r| r.0 != id);
    }
    pub fn on(&mut self, id: WindowId) -> &mut Window {
        self.windows.get(id).unwrap()
    }
    pub fn frame(&mut self, id: WindowId) -> FrameCounts {
        let window = self.windows.get(id).unwrap();
        let counts = window.frame(&mut self.engine);
        window.tree.check_scene();
        let screen = self.screens.iter_mut().find(|s| s.0 == id).unwrap();
        screen.1.draw(&window.scene());
        #[cfg(feature = "accessibility")]
        if let Some(reader) = self.readers.iter_mut().find(|r| r.0 == id) {
            reader.1.update(window.accessibility_update());
        }
        counts
    }
    /// Draws all windows that need it, in this order or the opposite one.
    pub fn frames(&mut self, backwards: bool) {
        for round in 0.. {
            let mut idle = !self.serve();
            let mut ids: Vec<_> = self.windows.ids().collect();
            if backwards {
                ids.reverse();
            }
            for &id in &ids {
                if self.on(id).needs_frame() {
                    idle = false;
                    self.frame(id);
                }
            }
            if idle {
                return;
            }
            // The first round shows the change. Another one may only tidy up.
            assert!(round < 3, "the windows never rest");
        }
    }
    fn screen(&self, id: WindowId) -> &Screen {
        &self.screens.iter().find(|s| s.0 == id).unwrap().1
    }
    pub fn text(&self, id: WindowId) -> String {
        self.screen(id).text()
    }
    fn find(&mut self, id: WindowId, wanted: impl Fn(Kind, &str) -> bool) -> u32 {
        let window = self.on(id);
        let tree = &window.tree;
        let mut all = vec![tree.layer, tree.root];
        while let Some(e) = all.pop() {
            let mut child = tree.links[e as usize].last;
            while child != NONE {
                all.push(child);
                child = tree.links[child as usize].previous;
            }
            if wanted(tree.heads[e as usize].kind, tree.texts[e as usize].as_str()) {
                return e;
            }
        }
        panic!("no such element")
    }
    fn click(&mut self, id: WindowId, text: &str) {
        let e = self.find(id, |_, t| t == text);
        let window = self.on(id);
        let [x, y, w, h] = window.tree.window_rect(e);
        window.pointer_moved([x + w / 2., y + h / 2.]);
        window.pointer_pressed(PointerButton::Primary);
        window.pointer_released(PointerButton::Primary);
    }
    /// The screens have to be those of a full write.
    pub fn check_screens(&mut self, what: &str) {
        for id in self.windows.ids().collect::<Vec<_>>() {
            let shown = self.screen(id).shown();
            self.on(id).invalidate_scene();
            self.frame(id);
            let full = self.screen(id).shown();
            let differs = shown.iter().zip(&full).position(|(a, b)| a != b);
            let differs = differs.map(|at| (&shown[at], &full[at]));
            assert_eq!((differs, shown.len()), (None, full.len()), "{what}");
        }
        #[cfg(feature = "accessibility")]
        for (id, reader) in &self.readers {
            reader.compare(self.windows.get(*id).unwrap(), what);
        }
    }
    /// Assistive technology reads a window from now on. Without the feature, nothing does.
    fn read(&mut self, id: WindowId) {
        #[cfg(feature = "accessibility")]
        {
            let reader = super::access::Reader::new(self.on(id));
            self.readers.push((id, reader));
        }
        #[cfg(not(feature = "accessibility"))]
        let _ = id;
    }
}

/// A panel with each kind of state.
struct Editor {
    name: &'static str,
    text: Value<String>,
    fade: Value<f32>,
    lines: ListValue<Value<u32>>,
    menu: Value<bool>,
    /// What a task writes while the panel exists.
    news: Value<u32>,
    input: ElementRef,
    log: Log,
    builds: Value<u32>,
}
impl View for Editor {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        self.log.borrow_mut().push(format!("build {}", self.name));
        ui.on_mount(|this, _| this.log.borrow_mut().push(format!("mount {}", this.name)));
        ui.on_unmount(|this, _| this.log.borrow_mut().push(format!("end {}", this.name)));
        ui.column()
            .on_focus(|this, on, _| this.log.borrow_mut().push(format!("focus {on}")))
            .show(|ui| {
                ui.text_input(&self.text).width(80.).reference(&self.input);
                ui.label(self.name).opacity(&self.fade);
                let clicks = ui.keep("clicks", || Value::new(0));
                let shown = clicks.clone();
                ui.button("more")
                    .on_click(move |_, _| clicks.update(|c| *c += 1));
                ui.part(move |this, ui| {
                    this.builds.with(|_| ());
                    ui.label(format!("clicks{}", shown.get()));
                    let own = ui.keep("own", || Value::new(0));
                    own.update(|n| *n += 0);
                    ui.label(&this.news);
                });
                ui.popup(&self.menu, |this, ui| {
                    ui.label("menu");
                    ui.label(&this.news);
                });
                ui.scroll().height(60.).show(|ui| {
                    ui.each(&self.lines, |ui| {
                        ui.text(|_, line, out| write!(out, "line{}", line.get()));
                    });
                });
                ui.part(|_, ui| {
                    ui.label(format!("w{}", ui.window_size()[0]));
                });
            });
    }
}
fn editor(name: &'static str, log: &Log) -> Entity<Editor> {
    Entity::new(Editor {
        name,
        text: Value::new("abc".into()),
        fade: Value::new(1.),
        lines: ListValue::from_iter((0..20).map(Value::new)),
        menu: Value::new(false),
        news: Value::new(0),
        input: ElementRef::new(),
        log: log.clone(),
        builds: Value::new(0),
    })
}

/// A window that can show a movable in two places.
struct Room {
    content: Movable,
    /// 0 for nowhere.
    place: Value<u32>,
}
impl View for Room {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.row().show(|ui| {
            for place in 1..=2 {
                ui.stack().width(150.).height(200.).clip().show(|ui| {
                    ui.when(
                        move |this| this.place.get() == place,
                        |this, ui| {
                            ui.movable(&this.content);
                        },
                    );
                });
            }
        });
    }
}
struct Two {
    desk: Desk,
    ids: [WindowId; 2],
    places: [Value<u32>; 2],
    editor: Entity<Editor>,
    log: Log,
}
/// Two windows, of which the first one shows an editor. The second one has another scale.
fn two() -> Two {
    let log = Log::default();
    let editor = editor("e", &log);
    let content = Movable::new(&editor);
    let places = [1, 0].map(Value::new);
    let mut desk = Desk::default();
    let ids = [0, 1].map(|i| {
        let room = Room {
            content: content.clone(),
            place: places[i].clone(),
        };
        let size = [[320., 240.], [400., 300.]][i];
        desk.open(&Entity::new(room), size, 1. + i as f32)
    });
    drop(content);
    desk.frames(false);
    assert_eq!(take(&log), "build e mount e");
    Two {
        desk,
        ids,
        places,
        editor,
        log,
    }
}
impl Two {
    /// Moves the editor and draws. Returns the window that has it.
    fn go(&mut self, step: Step) -> WindowId {
        let (window, backwards) = match step {
            Step::Inside => (0, false),
            Step::OldFirst => (1, false),
            Step::NewFirst => (1, true),
        };
        match window {
            0 => self.places[0].set(2),
            _ => {
                self.places[0].set(0);
                self.places[1].set(1);
            }
        }
        self.desk.frames(backwards);
        self.desk.check_screens("after a move");
        self.ids[window]
    }
}
/// A move inside of a window, or to another one that draws after or before the old one.
#[derive(Clone, Copy, Debug)]
enum Step {
    Inside,
    OldFirst,
    NewFirst,
}
const STEPS: [Step; 3] = [Step::Inside, Step::OldFirst, Step::NewFirst];

#[test]
fn the_focus_the_caret_and_undo_move_along() {
    for step in STEPS {
        let mut t = two();
        let window = t.desk.on(t.ids[0]);
        window.key_pressed(Key::Tab);
        window.text_committed("d");
        window.text_committed("e");
        window.key_pressed(Key::Left);
        window.key_pressed(Key::Left);
        t.desk.frames(false);
        assert_eq!(take(&t.log), "focus true");
        let id = t.go(step);
        // Nothing was built again, and the panel does not hear about the move.
        assert_eq!(take(&t.log), "", "{step:?}");
        let window = t.desk.on(id);
        assert_eq!(window.selection(), Some((3, 3)), "{step:?}");
        assert!(window.caret_rect().is_some());
        window.text_committed("X");
        let undo = KeyEvent {
            modifiers: Modifiers {
                meta: cfg!(target_os = "macos"),
                control: !cfg!(target_os = "macos"),
                ..Modifiers::default()
            },
            ..Key::Char('z').into()
        };
        let text = t.editor.peek(|e| e.text.clone());
        for expected in ["abcXde", "abcde", "abc"] {
            assert_eq!(text.get(), expected, "{step:?}");
            window.key_pressed(undo);
        }
        // Only one window has the focus.
        if !matches!(step, Step::Inside) {
            assert_eq!(t.desk.on(t.ids[0]).focused(), None);
            assert!(!t.desk.on(t.ids[0]).text_committed("lost"));
        }
        t.desk.on(id).set_focus(None, false);
        assert_eq!(take(&t.log), "focus false");
    }
}
#[test]
fn an_input_method_goes_on_after_a_move() {
    for step in STEPS {
        let mut t = two();
        let window = t.desk.on(t.ids[0]);
        window.key_pressed(Key::Tab);
        window.key_pressed(Key::Home);
        window.composition_changed("ni", 2);
        t.desk.frames(false);
        let id = t.go(step);
        assert!(t.desk.text(id).starts_with("niabc"), "{step:?}");
        let window = t.desk.on(id);
        window.composition_changed("nih", 3);
        window.text_committed("你");
        assert_eq!(window.selection(), Some((3, 3)));
        assert_eq!(t.editor.peek(|e| e.text.get()), "你abc", "{step:?}");
    }
}
#[test]
fn offsets_kept_state_and_animations_move_along() {
    for step in STEPS {
        let mut t = two();
        t.desk.click(t.ids[0], "more");
        t.desk.click(t.ids[0], "more");
        let scroll = t.desk.find(t.ids[0], |k, _| k == Kind::Scroll);
        let window = t.desk.on(t.ids[0]);
        let [x, y, ..] = window.tree.window_rect(scroll);
        window.pointer_moved([x + 5., y + 5.]);
        window.wheel([0., 100.]);
        let fade = t.editor.peek(|e| e.fade.clone());
        fade.set(0.75);
        t.desk.frames(false);
        // The next step of the animation comes together with the move, and one after it.
        fade.set(0.5);
        take(&t.log);
        let id = t.go(step);
        for opacity in [0.5, 0.25] {
            fade.set(opacity);
            t.desk.frames(false);
            let shown = t.desk.screen(id).shown();
            let name = shown.iter().find(|s| s.glyph == 'e' && s.opacity < 1.);
            assert_eq!(name.map(|s| s.opacity), Some(opacity), "{step:?}");
        }
        let text = t.desk.text(id);
        assert!(text.contains("clicks2") && text.contains("line5"), "{text}");
        assert!(!text.contains("line4"), "{text}");
        let width = if id == t.ids[0] { "w320" } else { "w400" };
        assert!(text.ends_with(width), "{text}");
        t.desk.click(id, "more");
        t.desk.frames(false);
        assert!(t.desk.text(id).contains("clicks3"));
        assert_eq!(take(&t.log), "");
    }
}
#[test]
fn tasks_and_subscriptions_go_on() {
    for step in STEPS {
        let mut t = two();
        let (news, lines) = t.editor.peek(|e| (e.news.clone(), e.lines.clone()));
        let writer = news.writer();
        // One result arrives together with the move, and one after it.
        let task = std::thread::spawn(move || {
            writer.set(41);
            writer
        });
        let writer = task.join().unwrap();
        lines.get_at(0).unwrap().set(77);
        let followers = news.followers();
        let id = t.go(step);
        let text = t.desk.text(id);
        assert!(text.contains(" 41 ") && text.contains("line77"), "{text}");
        std::thread::spawn(move || writer.set(42)).join().unwrap();
        lines.remove_at(0);
        lines.insert(0, Value::new(88));
        t.desk.frames(false);
        let text = t.desk.text(id);
        assert!(text.contains(" 42 ") && text.contains("line88"), "{text}");
        // The subscriptions are the same ones, and `on_unmount` runs only at the end.
        assert_eq!(news.followers(), followers);
        assert_eq!(take(&t.log), "");
        t.places.iter().for_each(|p| p.set(0));
        t.desk.frames(false);
        assert_eq!(take(&t.log), "");
        for id in t.ids {
            t.desk.close(id);
        }
        // Both rooms are gone, and with them the last handle.
        drop(t.desk);
        assert_eq!(take(&t.log), "end e");
    }
}
#[test]
fn an_open_popup_moves_along() {
    for step in STEPS {
        let mut t = two();
        let (menu, news) = t.editor.peek(|e| (e.menu.clone(), e.news.clone()));
        menu.set(true);
        t.desk.frames(false);
        let id = t.go(step);
        news.set(5);
        t.desk.frames(false);
        assert!(t.desk.text(id).ends_with("menu 5"), "{}", t.desk.text(id));
        if !matches!(step, Step::Inside) {
            assert_eq!(t.desk.text(t.ids[0]), "");
            assert!(!t.desk.on(t.ids[0]).key_pressed(Key::Escape));
        }
        assert!(t.desk.on(id).key_pressed(Key::Escape));
        t.desk.frames(false);
        assert!(!t.desk.text(id).contains("menu"));
    }
}
#[test]
fn a_hidden_movable_does_nothing_until_it_shows() {
    let mut t = two();
    let (news, input) = t.editor.peek(|e| (e.news.clone(), e.input.clone()));
    t.desk.on(t.ids[0]).key_pressed(Key::Tab);
    t.places[0].set(0);
    t.desk.frames(false);
    assert_eq!(t.desk.text(t.ids[0]), "");
    let home = |t: &mut Two| {
        let window = t.desk.on(t.ids[0]);
        *window.tree.homes.list.keys().next().unwrap()
    };
    let queue = home(&mut t);
    let mut longest = 0;
    for i in 1..2000 {
        news.set(i);
        for id in t.ids {
            assert!(!t.desk.on(id).needs_frame());
        }
        // Another change starts a frame, which must not take the hidden ones.
        let counts = t.desk.frame(t.ids[0]);
        assert_eq!((counts.bindings, counts.parts), (0, 0));
        longest = longest.max(queue_len(queue));
    }
    assert!(longest <= 128, "the queue has {longest} entries");
    // It still has the focus, because nothing else got it.
    t.places[0].set(2);
    t.desk.frames(false);
    assert!(t.desk.text(t.ids[0]).contains(" 1999 "));
    assert!(t.desk.on(t.ids[0]).text_committed("!"));
    // While it is hidden, nothing can be focused in it.
    t.places[0].set(0);
    t.desk.frames(false);
    super::logged();
    t.editor.update(|_, cx| cx.focus(&input));
    t.desk.frames(false);
    assert_eq!(super::logged().len(), 1);
    assert_eq!(t.desk.on(t.ids[0]).focused(), None);
}
#[test]
fn moving_builds_and_lays_out_nothing_inside() {
    let mut t = two();
    t.places[0].set(2);
    let counts = t.desk.frame(t.ids[0]);
    // Two conditions ran. The row and its two stacks were laid out, nothing in the panel.
    assert_eq!((counts.bindings, counts.parts, counts.laid_out), (2, 2, 3));
    t.places[0].set(0);
    t.places[1].set(1);
    t.desk.frame(t.ids[0]);
    let counts = t.desk.frame(t.ids[1]);
    // The part that shows the size of the window ran too.
    assert_eq!((counts.bindings, counts.parts), (2, 2));
    assert_eq!(take(&t.log), "");
}
#[test]
fn a_movable_in_a_movable_moves_with_it_and_out_of_it() {
    struct Outer(Movable, Value<bool>);
    impl View for Outer {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().show(|ui| {
                ui.label("outer");
                ui.when(
                    |this| this.1.get(),
                    |this, ui| {
                        ui.movable(&this.0);
                    },
                );
            });
        }
    }
    let log = Log::default();
    let inner = editor("i", &log);
    let content = Movable::new(&inner);
    let has_inner = Value::new(true);
    let outer = Movable::new(&Entity::new(Outer(content.clone(), has_inner.clone())));
    let places = [1, 0, 0].map(Value::new);
    let mut desk = Desk::default();
    let ids = [0, 1, 2].map(|i| {
        let content = if i < 2 { &outer } else { &content };
        let room = Room {
            content: content.clone(),
            place: places[i].clone(),
        };
        desk.open(&Entity::new(room), [320., 240.], 1.)
    });
    desk.frames(false);
    take(&log);
    let news = inner.peek(|e| e.news.clone());
    for backwards in [false, true] {
        places[0].set(0);
        news.set(7);
        desk.frames(backwards);
        places[1].set(1);
        desk.frames(backwards);
        assert!(desk.text(ids[1]).starts_with("outer abc"));
        assert!(desk.text(ids[1]).contains(" 7 "));
        // The inner one leaves while the outer one is hidden.
        places[1].set(0);
        desk.frames(backwards);
        has_inner.set(false);
        places[2].set(1);
        desk.frames(backwards);
        news.set(8);
        desk.frames(backwards);
        assert!(desk.text(ids[2]).contains(" 8 "));
        places[0].set(1);
        desk.frames(backwards);
        assert_eq!(desk.text(ids[0]), "outer");
        places[2].set(0);
        has_inner.set(true);
        desk.frames(backwards);
        assert!(desk.text(ids[0]).contains(" 8 "));
        desk.check_screens("nested");
    }
    assert_eq!(take(&log), "");
}

/// A dock that fills its window.
struct Shell(DockState);
impl View for Shell {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.add(dock_control(&self.0));
    }
}
const HALF: SplitPosition = SplitPosition::Fraction(0.5);
fn start() -> DockNode {
    DockNode::row(
        HALF,
        DockNode::tabs(["a", "b"]),
        DockNode::column(HALF, DockNode::tabs(["c"]), DockNode::tabs(["d", "e", "f"])),
    )
}
/// A dock with panels `a` to `f`.
fn dock(log: &Log) -> (DockState, Vec<Entity<Editor>>) {
    let dock = DockState::new(start());
    let names = ["a", "b", "c", "d", "e", "f"];
    let editors = names.map(|name| {
        let editor = editor(name, log);
        let panel = DockPanel::new(name.to_uppercase(), &editor);
        dock.add(name, panel.keep_hidden(name != "f"));
        editor
    });
    (dock, editors.into())
}
/// The panels of the main area, and then those of each window.
fn places(dock: &DockState) -> String {
    let layout = dock.layout();
    let windows = layout.windows.iter().map(|window| &window.node);
    let nodes = std::iter::once(&layout.main).chain(windows);
    nodes
        .map(|node| node.panels().join(" "))
        .collect::<Vec<_>>()
        .join(" | ")
}
#[test]
fn a_panel_is_built_again_also_if_it_was_hidden_only_between_two_frames() {
    let log = Log::default();
    let (dock, _) = dock(&log);
    let mut desk = Desk::default();
    desk.open(&Entity::new(Shell(dock.clone())), [600., 400.], 1.);
    dock.open("f");
    desk.frames(false);
    take(&log);
    dock.open("d");
    dock.open("f");
    desk.frames(false);
    assert_eq!(take(&log), "build f mount f end f");
}
#[cfg(feature = "hot-reload")]
#[test]
fn a_dock_and_its_panels_stay_when_all_views_are_built_again() {
    let log = Log::default();
    let (dock, _) = dock(&log);
    let mut desk = Desk::default();
    let id = desk.open(&Entity::new(Shell(dock.clone())), [600., 400.], 1.);
    dock.move_panel("c", DockTarget::Window);
    desk.frames(false);
    // Panel `a` keeps a click, and a hidden panel has been built before.
    desk.click(id, "more");
    desk.click(id, "B");
    desk.frames(false);
    let layout = places(&dock);
    let text = desk.text(id);
    take(&log);
    assert_eq!(crate::hot::reload(&mut desk.windows), 0);
    desk.frames(false);
    assert_eq!((places(&dock), desk.text(id)), (layout, text));
    // The panels in sight are built again, and none is mounted or ends.
    let built = take(&log);
    let mut names: Vec<_> = built.split(' ').filter(|word| *word != "build").collect();
    names.sort_unstable();
    assert_eq!(names, ["b", "c", "d"], "{built}");
    desk.click(id, "A");
    desk.frames(false);
    assert_eq!(take(&log), "build a");
    assert!(desk.text(id).contains("clicks1"));
    desk.check_screens("after the edit");
}
#[test]
fn tabs_and_splits_keep_their_panels() {
    let log = Log::default();
    let (dock, _) = dock(&log);
    let mut desk = Desk::default();
    let id = desk.open(&Entity::new(Shell(dock.clone())), [600., 400.], 1.);
    desk.frames(false);
    // Only what is visible is built.
    assert_eq!(
        take(&log),
        "build a build c build d mount a mount c mount d"
    );
    desk.click(id, "B");
    desk.frames(false);
    assert_eq!(take(&log), "build b mount b");
    desk.click(id, "A");
    desk.frames(false);
    // Another place in the same tabs, other tabs, and a new split.
    for (target, panels) in [
        (DockTarget::Tab("a", 1), "b a c d e f"),
        (DockTarget::Tab("d", 0), "b c a d e f"),
        (DockTarget::Beside("c", Side::Left), "b a c d e f"),
        (DockTarget::Beside("b", Side::Above), "a b c d e f"),
        (DockTarget::Window, "b c d e f | a"),
        (DockTarget::Home, "a b c d e f"),
    ] {
        assert!(dock.move_panel("a", target), "{target:?}");
        assert_eq!(places(&dock), panels, "{target:?}");
        desk.frames(false);
        desk.check_screens(panels);
        assert_eq!(take(&log), "", "{target:?}");
    }
    assert!(!dock.move_panel("a", DockTarget::Beside("a", Side::Above)));
    assert!(!dock.move_panel("a", DockTarget::Tab("gone", 0)));
    assert!(!dock.move_panel("gone", DockTarget::Home));
    // This one does not want to stay while it is hidden.
    for _ in 0..2 {
        dock.open("f");
        desk.frames(false);
        assert_eq!(take(&log), "build f mount f");
        dock.open("d");
        desk.frames(false);
        assert_eq!(take(&log), "end f");
    }
    // A closed panel keeps its state, and a removed one ends.
    dock.close("a");
    desk.frames(false);
    assert_eq!(take(&log), "");
    dock.remove("a");
    desk.frames(false);
    assert_eq!(take(&log), "end a");
}
#[test]
fn a_splitter_moves_without_a_part() {
    let log = Log::default();
    let (dock, _) = dock(&log);
    let mut desk = Desk::default();
    let id = desk.open(&Entity::new(Shell(dock.clone())), [601., 400.], 1.);
    desk.frames(false);
    let window = desk.on(id);
    window.pointer_moved([300., 100.]);
    window.pointer_pressed(PointerButton::Primary);
    window.pointer_moved([150., 90.]);
    let counts = desk.frame(id);
    assert_eq!(counts.parts, 0, "{counts:?}");
    let part = |dock: &DockState| match dock.layout().main {
        DockNode::Split { position, .. } => position,
        DockNode::Tabs { .. } => panic!("the area is split"),
    };
    assert_eq!(part(&dock), SplitPosition::Fraction(0.25));
    let window = desk.on(id);
    window.pointer_released(PointerButton::Primary);
    window.pointer_moved([400., 90.]);
    assert_eq!(part(&dock), SplitPosition::Fraction(0.25));
    desk.frames(false);
    desk.check_screens("splitter");
}
#[test]
fn a_panel_goes_home_when_its_window_closes() {
    let log = Log::default();
    let (dock, editors) = dock(&log);
    let mut desk = Desk::default();
    let main = desk.open(&Entity::new(Shell(dock.clone())), [600., 400.], 1.);
    desk.frames(false);
    assert!(dock.move_panel("c", DockTarget::Window));
    desk.frames(true);
    let torn = desk.windows.ids().nth(1).expect("the panel has a window");
    assert!(
        desk.text(torn).starts_with("C") && desk.text(torn).contains(" abc c "),
        "{}",
        desk.text(torn)
    );
    let input = editors[2].peek(|e| e.input.clone());
    editors[2].update(|_, cx| cx.focus(&input));
    desk.frames(true);
    desk.on(torn).composition_changed("x", 1);
    take(&log);
    desk.close(torn);
    desk.frames(false);
    assert_eq!(places(&dock), "a b c d e f");
    assert_eq!(dock.layout().main, start());
    assert!(desk.on(main).text_committed("y"));
    assert_eq!(editors[2].peek(|e| e.text.get()), "abcy");
    assert_eq!(take(&log), "");
    desk.frames(false);
    desk.check_screens("home");
}
#[test]
fn a_stored_layout_keeps_what_was_built() {
    let log = Log::default();
    let (dock, _) = dock(&log);
    dock.move_panel("c", DockTarget::Window);
    dock.open("e");
    let stored = dock.layout();
    let mut desk = Desk::default();
    let id = desk.open(&Entity::new(Shell(dock.clone())), [600., 400.], 1.);
    desk.frames(false);
    dock.set_layout(&DockNode::tabs(["c", "d", "b"]).into());
    assert!(dock.layout().windows.is_empty());
    dock.remove("a");
    dock.remove("b");
    take(&log);
    dock.set_layout(&stored);
    desk.frames(false);
    // The panels that are gone have no tabs, but keep their place.
    assert_eq!(dock.layout().panels(), stored.panels());
    // `e` was built before and only came back.
    assert_eq!(take(&log), "end a");
    assert!(
        desk.text(id).starts_with("D") && desk.text(id).contains(" abc e "),
        "{}",
        desk.text(id)
    );
}

/// Two lists whose rows contain a movable, and one place for a row in full screen.
struct Board {
    lists: [ListValue<Movable>; 2],
    large: Value<Option<Movable>>,
}
impl View for Board {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.part(|this, ui| match this.large.get() {
            Some(movable) => {
                ui.movable(&movable);
            }
            None => {
                ui.row().show(|ui| {
                    for list in &this.lists {
                        ui.column().width(150.).show(|ui| {
                            ui.each(list, |ui| {
                                ui.part(|_, movable, ui| {
                                    ui.movable(movable);
                                });
                            });
                        });
                    }
                });
            }
        });
    }
}
#[test]
fn a_row_moves_to_another_list_and_to_full_screen() {
    let log = Log::default();
    let (a, b) = (editor("a", &log), editor("b", &log));
    let input = a.peek(|e| e.input.clone());
    let panels = [Movable::new(&a), Movable::new(&b)];
    let board = Board {
        lists: [ListValue::from_iter(panels.clone()), ListValue::new()],
        large: Value::new(None),
    };
    let (lists, large) = (board.lists.clone(), board.large.clone());
    let mut desk = Desk::default();
    let id = desk.open(&Entity::new(board), [400., 500.], 1.);
    desk.frames(false);
    assert_eq!(take(&log), "build a build b mount a mount b");
    a.update(|_, cx| cx.focus(&input));
    desk.frames(false);
    assert_eq!(take(&log), "focus true");
    // To the other list, in another order, to full screen and back.
    lists[0].remove_at(0);
    lists[1].push(panels[0].clone());
    desk.frames(false);
    desk.check_screens("another list");
    lists[0].insert(0, panels[0].clone());
    lists[1].remove_at(0);
    desk.frames(false);
    desk.check_screens("back");
    large.set(Some(panels[0].clone()));
    desk.frames(false);
    desk.check_screens("full screen");
    assert!(!desk.text(id).contains(" b "), "{}", desk.text(id));
    large.set(None);
    desk.frames(false);
    desk.check_screens("small");
    assert!(desk.text(id).contains(" b "), "{}", desk.text(id));
    assert_eq!(take(&log), "");
    assert!(desk.on(id).text_committed("!"));
    assert_eq!(a.peek(|e| e.text.get()), "abc!");
}
/// A page with an input, a menu and a dialog. The dialog has an input, a button and a menu.
struct Page {
    name: Value<String>,
    note: Value<String>,
    dialog: Value<Option<u32>>,
    menu: Value<bool>,
    inner: Value<bool>,
    input: ElementRef,
    log: Log,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        self.log.borrow_mut().push("build".into());
        ui.column().show(|ui| {
            ui.text_input(&self.name).width(80.).reference(&self.input);
            ui.popup(&self.menu, |_, ui| {
                ui.label("menu");
            });
            ui.dialog(&self.dialog, |this, _, ui| {
                ui.column()
                    .on_focus(|this, on, _| this.log.borrow_mut().push(format!("dialog {on}")))
                    .show(|ui| {
                        ui.text_input(&this.note).width(80.);
                        ui.button("ok");
                        ui.popup(&this.inner, |_, ui| {
                            ui.label("inner");
                        });
                    });
            });
        });
    }
}
/// A window with an input and a dialog of its own, which can show a page in two places or in its
/// dialog.
struct Around {
    page: Movable,
    /// 0 for nowhere, and 3 for the dialog.
    place: Value<u32>,
    own: Value<String>,
    input: ElementRef,
    dialog: Value<Option<u32>>,
    clicks: Value<u32>,
}
impl View for Around {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let page = |ui: &mut Ui<'_, Self>, place| {
            ui.when(
                move |this| this.place.get() == place,
                |this, ui| {
                    ui.movable(&this.page);
                },
            );
        };
        ui.column().show(|ui| {
            ui.text_input(&self.own).width(80.).reference(&self.input);
            ui.button("count")
                .on_click(|this, _| this.clicks.update(|c| *c += 1));
            page(ui, 1);
            page(ui, 2);
            ui.dialog(&self.dialog, |_, _, ui| {
                ui.button("front");
                ui.when(
                    |this| this.place.get() == 3,
                    |this, ui| {
                        ui.movable(&this.page);
                    },
                );
            });
        });
    }
}
struct Pages {
    desk: Desk,
    ids: [WindowId; 2],
    around: [Entity<Around>; 2],
    page: Entity<Page>,
    log: Log,
}
impl Pages {
    /// The first window shows the page.
    fn new() -> Self {
        let log = Log::default();
        let page = Entity::new(Page {
            name: Value::new("name".into()),
            note: Value::new("note".into()),
            dialog: Value::new(None),
            menu: Value::new(false),
            inner: Value::new(false),
            input: ElementRef::new(),
            log: log.clone(),
        });
        let movable = Movable::new(&page);
        let around = [1, 0].map(|place| {
            Entity::new(Around {
                page: movable.clone(),
                place: Value::new(place),
                own: Value::new("own".into()),
                input: ElementRef::new(),
                dialog: Value::new(None),
                clicks: Value::new(0),
            })
        });
        let mut desk = Desk::default();
        let ids = [0, 1].map(|i| desk.open(&around[i], [320., 240.], 1. + i as f32));
        desk.frames(false);
        assert_eq!(take(&log), "build");
        for id in ids {
            desk.read(id);
        }
        desk.frames(false);
        Self {
            desk,
            ids,
            around,
            page,
            log,
        }
    }
    fn place(&self, window: usize, place: u32) {
        self.around[window].peek(|a| a.place.set(place));
    }
    fn go(&mut self, step: Step) -> usize {
        let window = match step {
            Step::Inside => {
                self.place(0, 2);
                0
            }
            Step::OldFirst | Step::NewFirst => {
                self.place(0, 0);
                self.place(1, 1);
                1
            }
        };
        self.draw(matches!(step, Step::NewFirst));
        window
    }
    fn draw(&mut self, backwards: bool) {
        self.desk.frames(backwards);
        self.desk.check_screens("pages");
        for id in self.ids {
            check_popups(&mut self.desk, id);
        }
    }
    /// The text of the input with the focus.
    fn focused(&mut self, window: usize) -> String {
        let window = self.desk.on(self.ids[window]);
        let e = window.focused();
        e.map_or("none".into(), |e| {
            window.tree.texts[e as usize].as_str().into()
        })
    }
    fn key(&mut self, window: usize, key: Key) -> bool {
        let used = self.desk.on(self.ids[window]).key_pressed(key);
        self.draw(false);
        used
    }
    /// The labels and buttons in the popups of a window, from back to front.
    fn popups(&mut self, window: usize) -> String {
        let window = self.desk.on(self.ids[window]);
        let tree = &window.tree;
        let mut all = Vec::new();
        for popup in tree.popups.iter().filter(|p| tree.has_popup(p)) {
            let mut inside = vec![popup.element];
            while let Some(e) = inside.pop() {
                let text = tree.texts[e as usize].as_str();
                if !text.is_empty() && tree.heads[e as usize].kind != Kind::Input {
                    all.push(text.to_owned());
                    break;
                }
                let mut child = tree.links[e as usize].last;
                while child != NONE {
                    inside.push(child);
                    child = tree.links[child as usize].previous;
                }
            }
        }
        all.join(" ")
    }
}
/// The layer of a window has its popups in the order of the list, which contains those of all.
fn check_popups(desk: &mut Desk, id: WindowId) {
    let window = desk.on(id);
    let tree = &window.tree;
    let listed = tree.popups.iter().filter(|p| tree.has_popup(p));
    let listed: Vec<_> = listed.map(|p| p.element).collect();
    let mut shown = Vec::new();
    let mut child = tree.links[tree.layer as usize].first;
    while child != NONE {
        shown.push(child);
        child = tree.links[child as usize].next;
    }
    assert_eq!(shown, listed);
}
#[test]
fn an_open_dialog_moves_along_and_keeps_the_focus() {
    for step in STEPS {
        let mut t = Pages::new();
        let input = t.page.peek(|p| p.input.clone());
        t.page.update(|_, cx| cx.focus(&input));
        t.draw(false);
        t.page.peek(|p| p.dialog.set(Some(1)));
        t.draw(false);
        assert_eq!(t.focused(0), "note");
        t.desk.on(t.ids[0]).key_pressed(Key::Home);
        assert_eq!(take(&t.log), "dialog true");
        let at = t.go(step);
        // Nothing in the dialog hears about the move.
        assert_eq!(take(&t.log), "", "{step:?}");
        assert_eq!(t.focused(at), "note");
        assert_eq!(t.desk.on(t.ids[at]).selection(), Some((0, 0)));
        // It covers its new window, and only that one.
        for window in [0, 1] {
            t.desk.click(t.ids[window], "count");
            t.draw(false);
            let clicks = t.around[window].peek(|a| a.clicks.get());
            assert_eq!(clicks, u32::from(window != at), "{step:?}");
        }
        t.key(at, Key::Tab);
        assert_eq!(t.focused(at), "ok");
        t.key(at, Key::Tab);
        assert_eq!(t.focused(at), "note", "{step:?}");
        assert!(t.key(at, Key::Escape));
        assert_eq!(t.page.peek(|p| p.dialog.get()), None);
        assert_eq!(t.focused(at), "name", "{step:?}");
    }
}
#[test]
fn a_dialog_that_moved_gives_the_focus_to_its_new_window() {
    let mut t = Pages::new();
    for around in &t.around {
        let input = around.peek(|a| a.input.clone());
        around.update(|_, cx| cx.focus(&input));
    }
    t.around[1].peek(|a| a.own.set("second".into()));
    t.draw(false);
    t.page.peek(|p| p.dialog.set(Some(1)));
    t.draw(false);
    assert_eq!(
        (t.focused(0), t.focused(1)),
        ("note".into(), "second".into())
    );
    t.go(Step::OldFirst);
    assert_eq!(t.focused(1), "note");
    // What had the focus before is in the old window.
    t.key(1, Key::Escape);
    assert_eq!(t.focused(1), "second");
}
#[test]
fn a_dialog_waits_while_its_movable_is_hidden() {
    for (closes, other_focus) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut t = Pages::new();
        let input = t.page.peek(|p| p.input.clone());
        t.page.update(|_, cx| cx.focus(&input));
        t.draw(false);
        t.page.peek(|p| p.dialog.set(Some(1)));
        t.draw(false);
        t.place(0, 0);
        t.draw(false);
        // The window can be used, and has nothing to close.
        assert_eq!((t.popups(0), t.focused(0)), (String::new(), "none".into()));
        assert!(!t.key(0, Key::Escape));
        assert!(t.page.peek(|p| p.dialog.get()).is_some());
        if other_focus {
            t.desk.click(t.ids[0], "count");
            t.draw(false);
            assert_eq!(t.around[0].peek(|a| a.clicks.get()), 1);
            let input = t.around[0].peek(|a| a.input.clone());
            t.around[0].update(|_, cx| cx.focus(&input));
            t.draw(false);
            assert_eq!(t.focused(0), "own");
        }
        if closes {
            t.page.peek(|p| p.dialog.set(None));
            // Whether it is open is a derived value, which asks for a frame. That does nothing.
            let counts = t.desk.frame(t.ids[0]);
            assert_eq!((counts.bindings, counts.parts, counts.laid_out), (0, 0, 0));
        }
        t.place(1, 2);
        t.draw(false);
        assert_eq!(take(&t.log).matches("build").count(), 0);
        if !closes {
            assert_eq!((t.popups(1), t.focused(1)), ("ok".into(), "note".into()));
            t.key(1, Key::Escape);
        }
        assert_eq!(t.popups(1), "");
        // A dialog gives the focus back. One that closed unseen can only do that if nothing else got
        // the focus in between.
        let expected = if closes && other_focus {
            "none"
        } else {
            "name"
        };
        assert_eq!(t.focused(1), expected, "{closes} {other_focus}");
    }
}
#[test]
fn popups_are_in_order_after_a_move() {
    let mut t = Pages::new();
    let (dialog, menu, inner) = t
        .page
        .peek(|p| (p.dialog.clone(), p.menu.clone(), p.inner.clone()));
    let front = t.around[1].peek(|a| a.dialog.clone());
    // The menu opens last, but it is behind the dialog of the window.
    front.set(Some(1));
    t.draw(false);
    menu.set(true);
    t.draw(false);
    t.go(Step::OldFirst);
    assert_eq!(
        (t.popups(0), t.popups(1)),
        (String::new(), "menu front".into())
    );
    // In the dialog, it is above it.
    t.place(1, 3);
    t.draw(false);
    assert_eq!(t.popups(1), "front menu");
    t.place(1, 0);
    t.place(0, 1);
    t.draw(true);
    assert_eq!((t.popups(0), t.popups(1)), ("menu".into(), "front".into()));
    // A dialog goes to the front with what is open in it. The menu of its page does not.
    dialog.set(Some(1));
    t.draw(false);
    inner.set(true);
    t.draw(false);
    assert_eq!(t.popups(0), "menu ok inner");
    t.go(Step::NewFirst);
    assert_eq!(t.popups(1), "menu front ok inner");
    // Each Escape closes the one in front.
    for left in ["menu front ok", "menu front", "menu"] {
        t.key(1, Key::Escape);
        assert_eq!(t.popups(1), left);
    }
    assert_eq!(t.popups(0), "");
}
#[test]
fn a_focus_that_arrives_behind_a_dialog_waits_for_it() {
    let mut t = Pages::new();
    let input = t.page.peek(|p| p.input.clone());
    t.page.update(|_, cx| cx.focus(&input));
    t.around[1].peek(|a| a.dialog.set(Some(1)));
    t.draw(false);
    t.go(Step::OldFirst);
    assert_ne!(t.focused(1), "name");
    t.key(1, Key::Escape);
    assert_eq!(t.focused(1), "name");
}
/// Rows of two kinds.
struct Kinds(ListValue<u32>);
impl View for Kinds {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.list(&self.0, 20., |ui| {
            ui.variant(
                |row| *row % 2 == 1,
                |ui| {
                    ui.row().show(|ui| {
                        ui.label("odd");
                        ui.text(|_, v, out| out.push(&v.to_string()));
                    });
                },
            );
            ui.text(|_, v, out| out.push(&v.to_string()));
        });
    }
}
#[test]
fn rows_of_several_kinds_move_and_change_while_hidden() {
    let rows = ListValue::from([1, 2, 3]);
    let kinds = Movable::new(&Entity::new(Kinds(rows.clone())));
    let places = [1, 0].map(Value::new);
    let mut desk = Desk::default();
    let ids = [0, 1].map(|i| {
        let room = Room {
            content: kinds.clone(),
            place: places[i].clone(),
        };
        desk.open(&Entity::new(room), [320., 240.], 1. + i as f32)
    });
    desk.frames(false);
    assert_eq!(desk.text(ids[0]), "odd1 2 odd3");
    places[0].set(0);
    places[1].set(2);
    desk.frames(true);
    desk.check_screens("moved");
    assert_eq!(
        (desk.text(ids[0]), desk.text(ids[1])),
        (String::new(), "odd1 2 odd3".into())
    );
    // A row gets another kind while it is hidden, and while it is shown.
    places[1].set(0);
    desk.frames(false);
    rows.set_at(0, 4);
    rows.push(5);
    assert!(!ids.iter().any(|id| desk.on(*id).needs_frame()));
    places[0].set(1);
    desk.frames(false);
    desk.check_screens("shown again");
    assert_eq!(desk.text(ids[0]), "4 2 odd3 odd5");
    rows.set_at(1, 7);
    desk.frames(false);
    desk.check_screens("changed");
    assert_eq!(desk.text(ids[0]), "4 odd7 odd3 odd5");
}

/// A canvas with samples, which also notes what is held.
struct Jog {
    line: Series,
    color: Value<Color>,
    draws: Value<u32>,
    captures: Value<bool>,
    log: Log,
}
impl View for Jog {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.canvas(|this, c| {
            this.draws.update(|d| *d += 1);
            c.fill_rect([0., 0., 5., 5.], 0., this.color.get());
            let plot = Plot::new([0., 0., 60., 40.], 0. ..100.);
            c.series(&this.line, &plot, Stroke::new(2., Color::theme(1)));
        })
        .width(60.)
        .height(40.);
        ui.button("jog")
            .on_window(|this, _, _| this.log.borrow_mut().push("window".into()))
            .on_pointer_down(|this, _, cx| {
                if this.captures.get() {
                    cx.capture_pointer();
                }
                this.log.borrow_mut().push("down".into());
            })
            .on_pointer_up(|this, _, _| this.log.borrow_mut().push("up".into()))
            .on_raw_key(|this, e, _| this.log.borrow_mut().push(format!("key {}", e.is_pressed)));
    }
}
/// Two windows, of which the first one shows the canvas.
fn jog() -> (Desk, [WindowId; 2], [Value<u32>; 2], Entity<Jog>) {
    let view = Entity::new(Jog {
        line: Series::new(40),
        color: Value::new(Color::theme(1)),
        draws: Value::new(0),
        captures: Value::new(true),
        log: Log::default(),
    });
    let content = Movable::new(&view);
    let places = [1, 0].map(Value::new);
    let mut desk = Desk::default();
    let ids = [0, 1].map(|i| {
        let room = Room {
            content: content.clone(),
            place: places[i].clone(),
        };
        desk.open(&Entity::new(room), [320., 240.], 1.)
    });
    desk.frames(false);
    (desk, ids, places, view)
}
#[test]
fn a_canvas_moves_and_gets_samples_while_hidden() {
    let (mut desk, ids, places, view) = jog();
    let (line, color, draws) = view.peek(|v| (v.line.clone(), v.color.clone(), v.draws.clone()));
    let drawn = draws.get();
    let grow = |desk: &mut Desk, what: &str| {
        for i in 0..7 {
            line.push(i as f32);
        }
        desk.frames(false);
        desk.check_screens(what);
    };
    grow(&mut desk, "at the start");
    for (from, to, backwards) in [(0, 1, false), (1, 0, true), (0, 1, true)] {
        places[from].set(0);
        places[to].set(2);
        line.push(50.);
        desk.frames(backwards);
        desk.check_screens("moved");
        grow(&mut desk, "after a move");
    }
    // Only the samples changed, and the size is the same.
    assert_eq!(draws.get(), drawn);
    places[1].set(0);
    desk.frames(false);
    for i in 0..100 {
        line.push(i as f32);
        assert!(!ids.iter().any(|id| desk.on(*id).needs_frame()));
    }
    color.set(Color::theme(0));
    places[0].set(1);
    desk.frames(false);
    desk.check_screens("shown again");
    assert_eq!(draws.get(), drawn + 1);
    grow(&mut desk, "at the end");
}
#[test]
fn a_reaction_of_a_hidden_panel_runs() {
    let mut t = two();
    let news = t.editor.peek(|e| e.news.clone());
    t.editor.update(|_, cx| {
        cx.on_change(&news, |this, new, _| {
            this.log.borrow_mut().push(format!("news {new}"));
        });
    });
    t.places[0].set(0);
    t.desk.frames(false);
    news.set(7);
    let counts = t.desk.frame(t.ids[1]);
    assert_eq!(take(&t.log), "news 7");
    assert_eq!((counts.bindings, counts.parts), (0, 0));
}
#[test]
fn only_the_window_that_shows_a_panel_tells_it_about_changes() {
    let (mut desk, ids, places, view) = jog();
    let log = view.peek(|v| v.log.clone());
    let tell = |desk: &mut Desk| {
        ids.map(|id| {
            desk.on(id).window_event(WindowEvent::Focus(true));
            take(&log)
        })
    };
    assert_eq!(tell(&mut desk), ["window", ""]);
    places[0].set(0);
    desk.frames(false);
    assert_eq!(tell(&mut desk), ["", ""]);
    places[1].set(2);
    desk.frames(false);
    assert_eq!(tell(&mut desk), ["", "window"]);
}
#[test]
fn what_is_held_is_released_after_a_move() {
    for (hides, captures) in [(false, false), (false, true), (true, false), (true, true)] {
        let (mut desk, ids, places, view) = jog();
        view.peek(|v| v.captures.set(captures));
        let log = view.peek(|v| v.log.clone());
        let e = desk.find(ids[0], |_, text| text == "jog");
        let raw = |pressed| RawKeyEvent {
            code: KeyCode::Char('A'),
            is_pressed: pressed,
            is_repeat: false,
        };
        let window = desk.on(ids[0]);
        let [x, y, w, h] = window.tree.window_rect(e);
        window.pointer_moved([x + w / 2., y + h / 2.]);
        window.pointer_pressed(PointerButton::Primary);
        window.raw_key(raw(true));
        assert_eq!(take(&log), "down key true");
        places[0].set(0);
        places[1].set(u32::from(!hides));
        desk.frames(false);
        // The button gets the release when it leaves, and only once.
        assert_eq!(take(&log), "up", "{hides}");
        let window = desk.on(ids[0]);
        window.pointer_released(PointerButton::Primary);
        window.raw_key(raw(false));
        assert_eq!(take(&log), "key false", "{hides}");
    }
}

/// What the storage of all windows contains.
fn usage(desk: &mut Desk) -> Vec<(&'static str, usize)> {
    let ids: Vec<_> = desk.windows.ids().collect();
    let mut all = Vec::new();
    for (at, &id) in ids.iter().enumerate() {
        let window = desk.on(id);
        let tree = &window.tree;
        if at == 0 {
            let live = (0..tree.heads.len()).filter(|e| tree.heads[*e].birth != 0);
            all.push(("elements", live.clone().count()));
            // An element that is used again keeps its extra part, even if it needs none now.
            // So the number depends on the past, but each part has to have an element.
            let extras = live.filter(|e| tree.extra(*e as u32).is_some()).count();
            assert_eq!(tree.extras.len() - tree.free_extras.len(), extras);
            all.push(("styles", tree.styles.len()));
            all.push(("popups", tree.popups.len()));
            all.push(("movables", tree.homes.list.len()));
            all.push(("messages", tree.left.len()));
            all.push(("sizes", tree.fitted.len()));
        }
        all.push(("spaces", tree.scene.spaces_in_use()));
        all.push(("videos and images", tree.scene.cuts_in_use()));
        all.push(("instances", tree.scene.end as usize));
    }
    all
}
/// The seeds are in four parts that run at the same time.
macro_rules! random_moves {
    ($($name:ident $seeds:expr;)*) => {$(
        #[test]
        fn $name() {
            random_moves_leave_nothing_behind($seeds);
        }
    )*};
}
random_moves! {
    random_moves_0 0..15;
    random_moves_1 15..30;
    random_moves_2 30..45;
    random_moves_3 45..60;
}
fn random_moves_leave_nothing_behind(seeds: std::ops::Range<u64>) {
    struct Small(
        Value<u32>,
        ListValue<Value<u32>>,
        Value<bool>,
        Value<Option<u32>>,
    );
    impl View for Small {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().show(|ui| {
                ui.label(&self.0);
                ui.video(&VideoId(1))
                    .width(9.)
                    .height(9.)
                    .bind_accessibility_label(|this, out| out.push(&this.0.get().to_string()));
                ui.text_input_with(|this, out| out.push(&this.0.get().to_string()))
                    .width(50.);
                ui.when(
                    |this| this.2.get(),
                    |this, ui| {
                        ui.label(&this.0).background(Color::theme(1));
                    },
                );
                ui.popup(&self.2, |this, ui| {
                    ui.label(&this.0);
                    ui.video(&VideoId(2)).height(4.);
                });
                ui.dialog(&self.3, |this, _, ui| {
                    ui.text_input_with(|this, out| out.push(&this.0.get().to_string()))
                        .width(40.);
                    ui.popup(&this.2, |this, ui| {
                        ui.label(&this.0);
                    });
                });
                ui.list(&self.1, 20., |ui| {
                    ui.variant(
                        |v| v.get() % 3 == 0,
                        |ui| {
                            ui.text(|_, v, out| out.push(&v.get().to_string()));
                        },
                    );
                    ui.row()
                        .bind_accessibility_selected(|this, v| v.get() == this.0.get())
                        .show(|ui| {
                            ui.text(|_, v, out| out.push(&v.get().to_string()));
                        });
                });
            });
        }
    }
    let names = ["a", "b", "c", "d", "e", "f"];
    let ids = |desk: &Desk| desk.windows.ids().collect::<Vec<_>>();
    for seed in seeds {
        let r = &mut Random(seed * 41 + 3);
        let dock = DockState::new(start());
        let panels = names.map(|name| {
            let lines = ListValue::from_iter((0..30).map(Value::new));
            let small = Small(Value::new(1), lines, Value::new(false), Value::new(None));
            let values = (
                small.0.clone(),
                small.1.clone(),
                small.2.clone(),
                small.3.clone(),
            );
            let panel = DockPanel::new(name, &Entity::new(small));
            dock.add(name, panel.keep_hidden(name != "f"));
            values
        });
        let mut desk = Desk {
            checks: true,
            ..Desk::default()
        };
        let main = desk.open(&Entity::new(Shell(dock.clone())), [500., 400.], 1.);
        // `d` is alone in a window at the start of each round.
        let mut first = DockLayout::from(start());
        first.main.retain(|panel| panel != "d");
        first.windows.push(DockWindow {
            node: DockNode::tabs(["d"]),
            size: [400., 300.],
            position: None,
        });
        desk.frames(false);
        if seed % 2 == 0 {
            desk.read(main);
        }
        let reset = |desk: &mut Desk| {
            // Each panel is visible once without rows, so its list starts again at the top.
            // It also takes the changes that waited for it.
            for (number, lines, open, dialog) in &panels {
                dialog.set(None);
                open.set(false);
                number.set(1);
                while !lines.is_empty() {
                    lines.remove_at(0);
                }
            }
            dock.set_layout(&DockNode::tabs(names).into());
            for panel in names {
                dock.open(panel);
                desk.frames(false);
            }
            dock.set_layout(&first);
            // The number of rows that a list prepares depends on the size it had before.
            desk.frames(false);
            for (_, lines, _, _) in &panels {
                for i in 0..30 {
                    lines.push(Value::new(i));
                }
            }
            for id in ids(desk) {
                desk.on(id).pointer_left();
                desk.on(id).set_focus(None, false);
            }
            desk.frames(false);
            desk.check_screens("reset");
        };
        reset(&mut desk);
        let before = usage(&mut desk);
        let texts = |desk: &Desk| {
            ids(desk)
                .into_iter()
                .map(|id| desk.text(id))
                .collect::<Vec<_>>()
        };
        let text = texts(&desk);
        let followers = panels[0].0.followers();
        super::logged();
        for step in 0..60 {
            for _ in 0..=r.below(3) {
                let some = |r: &mut Random| r.below(6) as usize;
                let (panel, other) = (names[some(r)], names[some(r)]);
                let (number, lines, open, dialog) = &panels[some(r)];
                let all = ids(&desk);
                let id = all[r.below(all.len() as u32) as usize];
                match r.below(17) {
                    0 => {
                        dock.move_panel(panel, DockTarget::Tab(other, some(r)));
                    }
                    1 | 2 => {
                        let sides = [Side::Left, Side::Right, Side::Above, Side::Below];
                        let side = sides[r.below(4) as usize];
                        dock.move_panel(panel, DockTarget::Beside(other, side));
                    }
                    3 | 4 => {
                        let target = [DockTarget::Window, DockTarget::Home][r.below(2) as usize];
                        dock.move_panel(panel, target);
                    }
                    5 | 6 => drop(dock.open(panel)),
                    15 => dock.close(panel),
                    16 => dock.set_maximized((r.below(2) == 0).then_some(panel)),
                    7 => number.set(r.below(5000)),
                    8 => open.toggle(),
                    9 => {
                        lines.remove_at(some(r));
                        lines.push(Value::new(step));
                    }
                    10 => {
                        let window = desk.on(id);
                        window.pointer_moved([r.below(500) as f32, r.below(400) as f32]);
                        window.wheel([0., r.below(300) as f32 - 100.]);
                        window.pointer_pressed(PointerButton::Primary);
                        if r.below(2) == 0 {
                            window.pointer_released(PointerButton::Primary);
                        }
                    }
                    11 | 12 => dialog.update(|d| *d = d.is_none().then_some(1)),
                    13 => {
                        desk.on(id).key_pressed(Key::Escape);
                    }
                    _ => {
                        let window = desk.on(id);
                        window.key_pressed(Key::Tab);
                        window.composition_changed("x", 1);
                    }
                }
            }
            desk.frames(r.below(2) == 0);
            desk.check_screens(&format!("seed {seed}, step {step}"));
            for id in ids(&desk) {
                check_popups(&mut desk, id);
            }
        }
        for id in ids(&desk) {
            desk.on(id).pointer_released(PointerButton::Primary);
        }
        reset(&mut desk);
        assert_eq!(texts(&desk), text, "seed {seed}");
        assert_eq!(usage(&mut desk), before, "seed {seed}");
        assert_eq!(super::logged(), [""; 0], "seed {seed}");
        // Gone followers leave when the list has doubled.
        let now = panels[0].0.followers();
        let is_read = cfg!(feature = "accessibility") && seed % 2 == 0;
        assert!(
            // With assistive technology, each row follows it too.
            now <= followers.max(if is_read { 30 } else { 4 }) * 4,
            "{followers} followers, now {now}"
        );
        drop(dock);
        desk.close(main);
        desk.frames(false);
        desk.open(&Entity::new(Empty), [9., 9.], 1.);
        desk.frames(false);
        let left = usage(&mut desk);
        assert_eq!(left[0], ("elements", 3), "seed {seed}: {left:?}");
        assert_eq!(left[3], ("movables", 0), "seed {seed}");
    }
}
struct Empty;
impl View for Empty {
    fn build(&self, _: &mut Ui<'_, Self>) {}
}
