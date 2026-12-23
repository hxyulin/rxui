use crate::{standard_commands as std_cmd, *};
use std::time::Duration;

struct Measure;
impl TextMeasure for Measure {
    fn measure(&mut self, _: ElementId, r: TextRequest<'_>) -> Result<[f32; 2], UiError> {
        Ok([r.text.chars().count() as f32 * 8., r.font_size])
    }
}
const SIZE: [f32; 2] = [600., 400.];

struct Save;
impl Command for Save {}
struct Wrap;
impl Command for Wrap {}
struct Missing;
impl Command for Missing {}
struct Zoom;
impl Command for Zoom {}

#[derive(Default)]
struct Page {
    log: Vec<String>,
    locked: bool,
    wrap: bool,
    scale: usize,
    text: String,
    popup: Option<[f32; 2]>,
    tall: bool,
    built: std::cell::Cell<usize>,
}
impl Page {
    fn menus() -> MenuBar {
        MenuBar::new()
            .application_menu(Menu::new("App").role(NativeMenuRole::About))
            .menu(
                Menu::new("File")
                    .role(NativeMenuRole::Services)
                    .separator()
                    .command::<Save>("Save fallback")
                    .command::<Missing>("Missing")
                    .separator()
                    .separator()
                    .submenu(
                        Menu::new("Recent")
                            .item(MenuItem::new("One").enabled(false))
                            .item(MenuItem::new("Two"))
                            .submenu(Menu::new("Deep").item(MenuItem::new("Three"))),
                    )
                    .submenu(Menu::new("Empty"))
                    .command::<std_cmd::CloseWindow>("Close")
                    .separator(),
            )
            .menu(
                Menu::new("Edit")
                    .command::<std_cmd::Copy>("Copy")
                    .command::<std_cmd::Paste>("Paste"),
            )
            .menu(Menu::new("View").command::<Wrap>("Wrap"))
    }
}
impl View for Page {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let log = |text: &'static str| {
            cx.listener(move |s: &mut Self, _: &ClickEvent, _| s.log.push(text.into()))
        };
        let save = cx
            .command(Save, |s: &mut Self, _, _| s.log.push("save".into()))
            .label("Save")
            .enabled(!self.locked);
        let wrap = cx
            .command(Wrap, |s: &mut Self, _, _| s.wrap = !s.wrap)
            .label("Wrap lines")
            .checked(self.wrap);
        let inner = |name: &'static str| {
            cx.command(Zoom, move |s: &mut Self, _, _| s.log.push(name.into()))
                .label(name)
        };
        let options = menu_button(cx, button("Options").key("options").size(80., 30.), || {
            self.built.set(self.built.get() + 1);
            let scales = ["Linear", "Log"].into_iter().enumerate();
            Menu::new("Options")
                .item(&wrap)
                .item(
                    MenuItem::new("Delete")
                        .icon(Icon::TRASH)
                        .danger()
                        .shortcut(Shortcut::primary("d"))
                        .on_click(log("delete")),
                )
                .item(MenuItem::new("Locked").enabled(false).on_click(log("no")))
                .section("Scale")
                .items(scales.map(|(i, name)| {
                    MenuItem::new(name)
                        .radio(self.scale == i)
                        .on_click(cx.listener(move |s, _, _| s.scale = i))
                }))
        });
        let area = context_menu(
            cx,
            column()
                .key("area")
                .size(200., 100.)
                .on_command(inner("area"))
                .child(
                    button("Inside")
                        .key("inside")
                        .size(60., 20.)
                        .on_command(inner("inside")),
                ),
            || {
                let menu = Menu::new("Area").command::<Zoom>("Zoom");
                let rows = (0..if self.tall { 60 } else { 0 }).map(|i| format!("Row {i}"));
                menu.items(rows.map(MenuItem::new))
                    .submenu(Menu::new("More").item(MenuItem::new("Extra")))
            },
        );
        let popup = self.popup.map(|at| {
            menu_popover(
                cx,
                at,
                Menu::new("Popup").item(MenuItem::new("Go").on_click(log("go"))),
            )
            .on_dismiss(cx.listener(|s, e: &DismissEvent, _| {
                s.log.push(format!("{:?}", e.reason));
                s.popup = None;
            }))
        });
        column()
            .size(600., 400.)
            .on_command(save)
            .on_command(wrap.clone())
            .on_command(inner("root"))
            .child(menu_bar(cx, Self::menus()))
            .child(
                text_input(&self.text)
                    .key("text")
                    .size(200., 30.)
                    .on_change(cx.listener(|s, e: &TextChangeEvent, _| s.text = e.value.clone())),
            )
            .child(options)
            .child(area)
            .children(popup)
    }
}

struct Harness {
    r: Runtime,
    page: Entity<Page>,
    ui: Ui<Page>,
    now: u64,
}
impl Harness {
    fn new() -> Self {
        let mut r = Runtime::new();
        r.set_reduce_motion(true);
        r.begin_frame(Duration::ZERO);
        let page = r.update(|cx| cx.new(|_| Page::default()));
        let mut ui = Ui::new(&mut r, page.clone()).unwrap();
        ui.prepare(&mut r, SIZE, &mut Measure).unwrap();
        Self {
            r,
            page,
            ui,
            now: 0,
        }
    }
    fn prepare(&mut self) {
        self.ui.prepare(&mut self.r, SIZE, &mut Measure).unwrap();
    }
    fn wait(&mut self, millis: u64) {
        self.now += millis;
        self.r.begin_frame(Duration::from_millis(self.now));
        self.prepare();
    }
    fn update(&mut self, f: impl FnOnce(&mut Page)) {
        let page = self.page.clone();
        self.r.update(|cx| page.update(cx, |s, _| f(s)));
        self.prepare();
    }
    fn read<R>(&mut self, f: impl FnOnce(&Page) -> R) -> R {
        let page = self.page.clone();
        self.r.update(|cx| f(&page.read(cx)))
    }
    fn log(&mut self) -> Vec<String> {
        self.read(|s| s.log.clone())
    }
    fn event(&mut self, event: PointerEvent) {
        self.ui
            .pointer_with_text(&mut self.r, event, &mut Measure, false)
            .unwrap();
        self.prepare();
    }
    fn to(&mut self, position: [f32; 2]) {
        self.event(PointerEvent::Moved(position));
    }
    fn click(&mut self, position: [f32; 2]) {
        self.to(position);
        self.event(PointerEvent::Pressed(position));
        self.event(PointerEvent::Released(position));
    }
    fn secondary(&mut self, position: [f32; 2]) {
        let (button, modifiers) = (PointerButton::Secondary, Modifiers::default());
        self.event(PointerEvent::Down {
            position,
            button,
            modifiers,
        });
        self.event(PointerEvent::Up {
            position,
            button,
            modifiers,
        });
    }
    fn send(&mut self, key: KeyboardKey, pressed: bool, modifiers: Modifiers) -> InputResult {
        let event = KeyEvent {
            key,
            physical_key: Default::default(),
            pressed,
            repeat: false,
            modifiers,
        };
        let result = self.ui.key(&mut self.r, event).unwrap();
        self.prepare();
        result
    }
    fn key(&mut self, key: KeyboardKey) -> InputResult {
        self.send(key, true, Modifiers::default())
    }
    fn char(&mut self, c: &str) {
        self.key(KeyboardKey::Character(c.into()));
    }
    fn id(&self, key: &str) -> ElementId {
        let key = Key::from(key);
        let mut elements = self.ui.elements();
        elements.find(|e| e.key == Some(&key)).unwrap().id
    }
    fn focus(&mut self, key: &str) {
        let id = self.id(key);
        self.ui.focus(id);
        assert_eq!(self.focused(), Some(id));
        self.prepare();
    }
    fn focused(&self) -> Option<ElementId> {
        self.ui.focused_element()
    }
    /// A menu, title or item by its accessible name.
    fn node(&self, name: &str) -> Option<SemanticNode<'_>> {
        self.ui.semantics().find(|n| {
            let menu = matches!(
                n.role,
                SemanticRole::MenuItem
                    | SemanticRole::MenuItemCheckBox
                    | SemanticRole::MenuItemRadio
            );
            menu && n.label == Some(name)
        })
    }
    fn item(&self, name: &str) -> SemanticNode<'_> {
        self.node(name).unwrap_or_else(|| panic!("no item {name}"))
    }
    fn bounds(&self, name: &str) -> Bounds {
        self.item(name).bounds
    }
    fn center(&self, name: &str) -> [f32; 2] {
        let b = self.bounds(name);
        [b.x + b.width / 2., b.y + b.height / 2.]
    }
    /// Names of the open menus, outermost first.
    fn menus(&self) -> Vec<String> {
        let menus = self.ui.semantics().filter(|n| n.role == SemanticRole::Menu);
        menus.map(|n| n.label.unwrap().to_owned()).collect()
    }
    fn menu(&self, name: &str) -> Bounds {
        let mut nodes = self.ui.semantics();
        let menu = nodes.find(|n| n.role == SemanticRole::Menu && n.label == Some(name));
        menu.unwrap().bounds
    }
    /// The highlighted item announced for the focused menu.
    fn lit(&self) -> Option<String> {
        let menu = self.ui.semantic_node(self.focused()?)?;
        let item = self.ui.semantic_node(menu.active_descendant?)?;
        Some(item.label?.to_owned())
    }
    fn assert_idle(&mut self) {
        assert!(!self.ui.needs_prepare(&self.r).unwrap());
        assert_eq!(self.r.next_wakeup(), None);
    }
}

#[test]
fn a_button_opens_its_menu_lazily_and_an_item_runs_after_it_closes() {
    let mut h = Harness::new();
    assert_eq!(h.read(|s| s.built.get()), 0);
    let at = h.ui.element(h.id("options")).unwrap().bounds;
    h.click([at.x + 5., at.y + 5.]);
    assert_eq!(h.menus(), ["Options"]);
    assert_eq!(h.lit(), None);
    assert_eq!(h.menu("Options").y, at.y + at.height + 4.);
    h.assert_idle();
    h.to(h.center("Delete"));
    assert_eq!(h.lit().as_deref(), Some("Delete"));
    h.assert_idle();
    h.click(h.center("Delete"));
    assert_eq!(h.log(), ["delete"]);
    assert!(h.menus().is_empty());
    assert_eq!(h.focused(), Some(h.id("options")));
    let built = h.read(|s| s.built.get());
    h.wait(16);
    assert_eq!(h.read(|s| s.built.get()), built);
    h.assert_idle();
    // An outside press closes without choosing; a disabled item stays open.
    h.click([at.x + 5., at.y + 5.]);
    h.click(h.center("Locked"));
    assert_eq!(h.menus(), ["Options"]);
    h.click([590., 390.]);
    assert!(h.menus().is_empty());
    assert_eq!(h.log(), ["delete"]);
}

#[test]
fn items_publish_and_show_marks_shortcuts_and_state() {
    let mut h = Harness::new();
    h.focus("options");
    h.key(KeyboardKey::ArrowDown);
    let wrap = h.item("Wrap lines");
    assert_eq!(wrap.role, SemanticRole::MenuItemCheckBox);
    assert_eq!(wrap.checked, Some(Checked::False));
    let linear = h.item("Linear");
    assert_eq!(linear.role, SemanticRole::MenuItemRadio);
    assert_eq!(linear.checked, Some(Checked::True));
    assert_eq!(h.item("Log").checked, Some(Checked::False));
    assert!(h.item("Locked").disabled);
    let delete = h.item("Delete");
    assert_eq!(delete.role, SemanticRole::MenuItem);
    let shortcut = Shortcut::primary("d").label();
    assert_eq!(delete.keyboard_shortcut, Some(shortcut.as_str()));
    // Captions align past the mark column, whichever items have one.
    let caption = |name: &str| {
        let id = h.item(name).id;
        let children = h.ui.elements().filter(|e| e.parent == Some(id));
        let mut text = children.filter(|e| e.text == Some(name));
        text.next().unwrap().bounds.x
    };
    assert_eq!(caption("Wrap lines"), caption("Delete"));
    assert_eq!(caption("Delete"), caption("Locked"));
    let theme = h.ui.theme().palette().clone();
    assert_eq!(h.ui.element(delete.id).unwrap().color, theme.danger);
    let locked = h.ui.element(h.item("Locked").id).unwrap();
    assert_eq!(locked.color, theme.text_disabled);
    // Choosing changes application state, which the reopened menu shows.
    h.char("l");
    assert_eq!(h.lit().as_deref(), Some("Linear"));
    h.char("l");
    assert_eq!(h.lit().as_deref(), Some("Log"));
    h.key(KeyboardKey::Enter);
    assert_eq!(h.read(|s| s.scale), 1);
    h.key(KeyboardKey::ArrowDown);
    assert_eq!(h.item("Log").checked, Some(Checked::True));
    assert_eq!(h.lit().as_deref(), Some("Wrap lines"));
    h.key(KeyboardKey::Space);
    assert!(h.read(|s| s.wrap));
}

#[test]
fn keys_move_over_enabled_items_and_through_submenus() {
    let mut h = Harness::new();
    h.key(KeyboardKey::Function(10));
    assert_eq!(h.menus(), ["File"]);
    // The live command replaces the fallback before the first highlight.
    assert_eq!(h.lit().as_deref(), Some("Save"));
    assert!(h.item("Missing").disabled && h.item("Empty").disabled);
    h.key(KeyboardKey::ArrowDown);
    assert_eq!(h.lit().as_deref(), Some("Recent"));
    h.key(KeyboardKey::Home);
    assert_eq!(h.lit().as_deref(), Some("Save"));
    h.key(KeyboardKey::ArrowUp);
    let last = h.lit();
    h.key(KeyboardKey::End);
    assert_eq!(h.lit(), last);
    h.char("r");
    assert_eq!(h.lit().as_deref(), Some("Recent"));
    assert_eq!(h.item("Recent").expanded, Some(false));
    h.key(KeyboardKey::ArrowRight);
    assert_eq!(h.menus(), ["File", "Recent"]);
    assert_eq!(h.item("Recent").expanded, Some(true));
    assert_eq!(h.lit().as_deref(), Some("Two"));
    h.key(KeyboardKey::ArrowDown);
    h.key(KeyboardKey::Enter);
    assert_eq!(h.menus(), ["File", "Recent", "Deep"]);
    assert_eq!(h.lit().as_deref(), Some("Three"));
    h.key(KeyboardKey::ArrowLeft);
    assert_eq!(h.lit().as_deref(), Some("Deep"));
    h.key(KeyboardKey::Escape);
    assert_eq!(h.menus(), ["File"]);
    assert_eq!(h.lit().as_deref(), Some("Recent"));
    h.key(KeyboardKey::Escape);
    assert!(h.menus().is_empty());
    assert_eq!(h.focused(), None);
    h.assert_idle();
}

#[test]
fn the_bar_moves_between_menus_and_returns_focus() {
    let mut h = Harness::new();
    let bar = h.ui.semantics().find(|n| n.role == SemanticRole::MenuBar);
    assert!(bar.is_some());
    // The application menu belongs to macOS's bar.
    assert!(h.node("App").is_none());
    h.focus("text");
    h.key(KeyboardKey::Function(10));
    h.key(KeyboardKey::ArrowLeft);
    assert_eq!(h.menus(), ["View"]);
    assert_eq!(h.lit().as_deref(), Some("Wrap lines"));
    h.key(KeyboardKey::ArrowRight);
    assert_eq!(h.menus(), ["File"]);
    assert!(h.key(KeyboardKey::Function(10)).default_prevented);
    assert!(h.menus().is_empty());
    assert_eq!(h.focused(), Some(h.id("text")));
    // With the pointer: press opens, hover switches, press closes, and focus stays.
    h.click(h.center("File"));
    assert_eq!(h.menus(), ["File"]);
    h.to(h.center("Edit"));
    assert_eq!(h.menus(), ["Edit"]);
    assert_eq!(h.item("Edit").expanded, Some(true));
    h.click(h.center("Edit"));
    assert!(h.menus().is_empty());
    assert_eq!(h.focused(), Some(h.id("text")));
    h.to(h.center("File"));
    assert!(h.menus().is_empty());
    // Press, drag to an item and release.
    h.event(PointerEvent::Pressed(h.center("File")));
    h.to(h.center("Save"));
    h.event(PointerEvent::Released(h.center("Save")));
    assert_eq!(h.log(), ["save"]);
    assert!(h.menus().is_empty());
}

#[test]
fn a_tap_on_alt_toggles_the_bar_but_a_chord_or_press_does_not() {
    let mut h = Harness::new();
    let alt = Modifiers {
        alt: true,
        ..Default::default()
    };
    h.send(KeyboardKey::Alt, true, alt);
    h.send(KeyboardKey::Alt, false, alt);
    assert_eq!(h.menus(), ["File"]);
    h.send(KeyboardKey::Alt, true, Modifiers::default());
    h.send(KeyboardKey::Alt, false, Modifiers::default());
    assert!(h.menus().is_empty());
    h.send(KeyboardKey::Alt, true, alt);
    h.send(KeyboardKey::Character("x".into()), true, alt);
    h.send(KeyboardKey::Alt, false, alt);
    assert!(h.menus().is_empty());
    h.send(KeyboardKey::Alt, true, alt);
    h.click([590., 390.]);
    h.send(KeyboardKey::Alt, false, alt);
    assert!(h.menus().is_empty());
}

#[test]
fn live_commands_follow_the_model_while_open_and_run_for_the_former_focus() {
    let mut h = Harness::new();
    h.focus("text");
    h.key(KeyboardKey::Function(10));
    assert!(!h.item("Save").disabled);
    h.update(|s| s.locked = true);
    assert!(h.item("Save").disabled);
    h.assert_idle();
    h.update(|s| s.locked = false);
    h.click(h.center("Save"));
    assert_eq!(h.log(), ["save"]);
    assert_eq!(h.focused(), Some(h.id("text")));
}

#[cfg(feature = "native")]
#[test]
fn standard_commands_see_the_input_and_fall_back_to_the_host() {
    let mut h = Harness::new();
    h.update(|s| s.text = "hello".into());
    h.focus("text");
    h.key(KeyboardKey::Function(10));
    h.key(KeyboardKey::ArrowRight);
    assert!(h.item("Copy").disabled);
    assert_eq!(h.lit().as_deref(), Some("Paste"));
    h.key(KeyboardKey::Escape);
    h.ui.text_input(&mut h.r, TextInputEvent::SelectAll, &mut Measure)
        .unwrap();
    h.key(KeyboardKey::Function(10));
    h.key(KeyboardKey::ArrowRight);
    assert_eq!(h.lit().as_deref(), Some("Copy"));
    h.key(KeyboardKey::Enter);
    assert_eq!(
        h.r.inner.menu_fallback.take(),
        Some(CommandId::of::<std_cmd::Copy>())
    );
    assert_eq!(h.focused(), Some(h.id("text")));
    assert_eq!(h.ui.selected_text(), Some("hello"));
}

#[test]
fn a_context_menu_opens_at_the_pointer_or_focus_and_acts_on_its_target() {
    let mut h = Harness::new();
    h.focus("text");
    let area = h.ui.element(h.id("area")).unwrap().bounds;
    let at = [area.x + 100., area.y + 50.];
    h.secondary(at);
    let menu = h.menu("Area");
    assert_eq!([menu.x, menu.y], [at[0], at[1] + 4.]);
    assert_eq!(h.lit(), None);
    // The commands are the target's, not the focused input's.
    h.click(h.center("area"));
    assert_eq!(h.log(), ["area"]);
    assert_eq!(h.focused(), Some(h.id("text")));
    // Another secondary press in the target moves the menu; one elsewhere closes it.
    h.secondary(at);
    h.secondary([area.x + 10., area.y + 90.]);
    assert_eq!(h.menu("Area").x, area.x + 10.);
    h.secondary([590., 390.]);
    assert!(h.menus().is_empty());
    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };
    h.focus("inside");
    let inside = h.ui.element(h.id("inside")).unwrap().bounds;
    for (key, modifiers) in [
        (KeyboardKey::Function(10), shift),
        (KeyboardKey::ContextMenu, Modifiers::default()),
    ] {
        h.send(key, true, modifiers);
        assert_eq!(h.menu("Area").y, inside.y + inside.height + 4.);
        assert_eq!(h.lit().as_deref(), Some("inside"));
        h.key(KeyboardKey::Enter);
        assert_eq!(h.focused(), Some(h.id("inside")));
    }
    assert_eq!(h.log(), ["area", "inside", "inside"]);
}

#[test]
fn a_controlled_menu_reports_why_it_closes_before_the_item_runs() {
    let mut h = Harness::new();
    h.update(|s| s.popup = Some([50., 50.]));
    h.key(KeyboardKey::ArrowDown);
    h.key(KeyboardKey::Enter);
    assert_eq!(h.log(), ["Selected", "go"]);
    assert!(h.menus().is_empty());
    h.update(|s| s.popup = Some([50., 50.]));
    // Nothing is left of the last highlight.
    assert_eq!(h.lit(), None);
    h.key(KeyboardKey::Escape);
    assert_eq!(h.log(), ["Selected", "go", "Escape"]);
}

/// Opens File with its Recent submenu and returns the pointer's position on Recent.
#[cfg(feature = "native")]
fn recent(h: &mut Harness) -> [f32; 2] {
    h.click(h.center("File"));
    let at = h.center("Recent");
    h.to(at);
    assert_eq!(h.menus(), ["File", "Recent"]);
    at
}

// The native host names and enables Close Window.
#[cfg(feature = "native")]
#[test]
fn the_pointer_can_cut_across_items_into_a_submenu() {
    let mut h = Harness::new();
    let from = recent(&mut h);
    let sub = h.menu("Recent");
    let close = h.bounds("Close Window");
    // Heading down and right crosses later items without closing the submenu.
    let across = [sub.x - 20., close.y + 5.];
    assert!(across[1] < sub.y + sub.height);
    h.to(across);
    assert_eq!(h.menus(), ["File", "Recent"]);
    h.to(h.center("Two"));
    assert_eq!(h.lit().as_deref(), Some("Two"));
    h.wait(1000);
    assert_eq!(h.menus(), ["File", "Recent"]);
    h.assert_idle();
    // Straight down is another choice, so it switches at once.
    h.to(from);
    h.to([from[0], close.y + 5.]);
    assert_eq!(h.menus(), ["File"]);
    assert_eq!(h.lit().as_deref(), Some("Close Window"));
}

// The native host names and enables Close Window.
#[cfg(feature = "native")]
#[test]
fn resting_on_the_way_to_a_submenu_switches_after_a_pause() {
    let mut h = Harness::new();
    recent(&mut h);
    let sub = h.menu("Recent");
    h.to([sub.x - 20., h.bounds("Close Window").y + 5.]);
    h.wait(16);
    assert!(h.r.next_wakeup().is_some());
    h.wait(299);
    assert_eq!(h.menus(), ["File", "Recent"]);
    h.wait(1);
    assert_eq!(h.menus(), ["File"]);
    assert_eq!(h.lit().as_deref(), Some("Close Window"));
    h.assert_idle();
}

#[test]
fn menus_stay_in_the_window() {
    let mut h = Harness::new();
    let area = h.ui.element(h.id("area")).unwrap().bounds;
    let at = [area.x + 195., area.y + 95.];
    h.update(|s| s.tall = true);
    h.secondary(at);
    let menu = h.menu("Area");
    assert!(menu.y >= 8. && menu.y + menu.height <= SIZE[1] - 8.);
    // The keyboard scrolls the last item into view.
    h.key(KeyboardKey::End);
    assert_eq!(h.lit().as_deref(), Some("More"));
    let more = h.bounds("More");
    assert!(more.y >= menu.y && more.y + more.height <= menu.y + menu.height);
    h.key(KeyboardKey::ArrowRight);
    let sub = h.menu("More");
    assert_eq!(sub.x, more.x + more.width);
    assert!(sub.y + sub.height <= SIZE[1] - 8.);
    // Without room at the right, a submenu opens at the left.
    h.key(KeyboardKey::Escape);
    h.key(KeyboardKey::Escape);
    h.update(|s| s.popup = None);
    let narrow = |h: &mut Harness| {
        h.ui.prepare(&mut h.r, [400., 400.], &mut Measure).unwrap();
    };
    h.secondary(at);
    narrow(&mut h);
    h.ui.key(
        &mut h.r,
        KeyEvent {
            key: KeyboardKey::End,
            physical_key: Default::default(),
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        },
    )
    .unwrap();
    narrow(&mut h);
    let more = h.item("More").id;
    h.ui.semantic_action(&mut h.r, SemanticAction::Expand(more), &mut Measure)
        .unwrap();
    narrow(&mut h);
    let (sub, more) = (h.menu("More"), h.bounds("More"));
    assert_eq!(sub.x + sub.width, more.x);
}

#[test]
fn assistive_actions_open_and_choose_and_losing_the_window_closes() {
    let mut h = Harness::new();
    let act = |h: &mut Harness, action: SemanticAction| {
        h.ui.semantic_action(&mut h.r, action, &mut Measure)
            .unwrap();
        h.prepare();
    };
    let file = h.item("File").id;
    act(&mut h, SemanticAction::Activate(file));
    let recent = h.item("Recent").id;
    act(&mut h, SemanticAction::Expand(recent));
    assert_eq!(h.menus(), ["File", "Recent"]);
    let recent = h.item("Recent").id;
    act(&mut h, SemanticAction::Collapse(recent));
    assert_eq!(h.menus(), ["File"]);
    let save = h.item("Save").id;
    act(&mut h, SemanticAction::Activate(save));
    assert_eq!(h.log(), ["save"]);
    let file = h.item("File").id;
    act(&mut h, SemanticAction::Activate(file));
    h.ui.set_active(false);
    h.prepare();
    assert!(h.menus().is_empty());
}

#[cfg(feature = "accessibility")]
#[test]
fn accesskit_publishes_menu_roles() {
    use accesskit::{Role, Toggled};
    let mut h = Harness::new();
    h.focus("options");
    h.key(KeyboardKey::ArrowDown);
    let mut cache = AccessKitTree::new();
    let update = cache.update(&h.ui, "Page", 1.).unwrap().unwrap();
    let node = |role, name: &str| {
        let mut nodes = update.nodes.iter();
        let found = nodes.find(|(_, n)| n.role() == role && n.label() == Some(name));
        found
            .unwrap_or_else(|| panic!("no {role:?} {name}"))
            .1
            .clone()
    };
    assert!(update.nodes.iter().any(|(_, n)| n.role() == Role::MenuBar));
    let linear = node(Role::MenuItemRadio, "Linear");
    assert_eq!(linear.toggled(), Some(Toggled::True));
    assert!(linear.supports_action(accesskit::Action::Click));
    let wrap = node(Role::MenuItemCheckBox, "Wrap lines");
    assert_eq!(wrap.toggled(), Some(Toggled::False));
    assert!(node(Role::MenuItem, "Locked").is_disabled());
    node(Role::Menu, "Options");
}

fn chord(key: KeyboardKey, modifiers: Modifiers) -> Shortcut {
    Shortcut::new(key, modifiers)
}
const SHIFT: Modifiers = Modifiers {
    shift: true,
    control: false,
    alt: false,
    meta: false,
};
const CONTROL: Modifiers = Modifiers {
    shift: false,
    control: true,
    alt: false,
    meta: false,
};

#[test]
fn key_bindings_win_over_the_keys_that_open_menus() {
    let mut h = Harness::new();
    let plain = Modifiers::default();
    let keys = [
        ("text", KeyboardKey::Function(10), plain),
        ("inside", KeyboardKey::Function(10), SHIFT),
        ("inside", KeyboardKey::ContextMenu, plain),
        ("options", KeyboardKey::ArrowDown, plain),
    ];
    for (focus, key, modifiers) in keys.clone() {
        h.focus(focus);
        assert!(h.send(key, true, modifiers).default_prevented);
        assert_eq!(h.menus().len(), 1, "{focus}");
        h.key(KeyboardKey::Escape);
    }
    h.r.update(|cx| {
        let bind = |map: Keymap, (_, key, modifiers): &(&str, KeyboardKey, Modifiers)| {
            map.with(KeyBinding {
                shortcut: chord(key.clone(), *modifiers),
                command: CommandId::of::<Save>(),
                context: None,
            })
        };
        cx.set_keymap(keys.iter().fold(Keymap::new(), bind));
    });
    h.prepare();
    for (index, (focus, key, modifiers)) in keys.into_iter().enumerate() {
        h.focus(focus);
        h.send(key, true, modifiers);
        assert!(h.menus().is_empty(), "{focus}");
        assert_eq!(h.log().len(), index + 1, "{focus}");
    }
}

#[test]
fn a_pending_key_sequence_opens_no_menu() {
    let mut h = Harness::new();
    let k = || chord(KeyboardKey::Character("k".into()), CONTROL);
    h.r.update(|cx| cx.set_keymap(Keymap::new().bind::<Save>(k().then(k()))));
    h.prepare();
    let alt = Modifiers {
        alt: true,
        ..Default::default()
    };
    for (focus, key, modifiers) in [
        ("text", KeyboardKey::Function(10), Modifiers::default()),
        ("text", KeyboardKey::Alt, alt),
        ("inside", KeyboardKey::Function(10), SHIFT),
        ("inside", KeyboardKey::ContextMenu, Modifiers::default()),
        ("options", KeyboardKey::ArrowDown, Modifiers::default()),
        ("options", KeyboardKey::Enter, Modifiers::default()),
    ] {
        h.focus(focus);
        h.send(KeyboardKey::Character("k".into()), true, CONTROL);
        assert!(h.ui.key_sequence_pending());
        h.send(key.clone(), true, modifiers);
        h.send(key.clone(), false, Modifiers::default());
        assert!(h.menus().is_empty(), "{key:?}");
        // A held modifier may start the next chord; any other key ended the sequence.
        assert_eq!(h.ui.key_sequence_pending(), key == KeyboardKey::Alt);
        h.key(KeyboardKey::Escape);
    }
    // Without a sequence the tap opens the bar again.
    h.focus("text");
    h.send(KeyboardKey::Alt, true, alt);
    h.send(KeyboardKey::Alt, false, Modifiers::default());
    assert_eq!(h.menus(), ["File"]);
}

#[test]
fn items_show_the_current_binding_before_their_own_label() {
    let mut h = Harness::new();
    let (one, two) = (Shortcut::primary("1"), Shortcut::primary("2").shift());
    h.focus("options");
    h.key(KeyboardKey::ArrowDown);
    for shortcut in [&one, &two] {
        h.r.update(|cx| cx.set_keymap(Keymap::new().bind::<Wrap>(shortcut.clone())));
        h.prepare();
        let shown = h.item("Wrap lines").keyboard_shortcut.map(str::to_owned);
        assert_eq!(shown, Some(shortcut.label()));
    }
    let info = |live: Vec<Shortcut>| {
        let item = MenuItem::new("Copy").shortcut(Shortcut::primary("c"));
        item.live_info(Some(CommandInfo {
            label: "Copy".into(),
            enabled: true,
            shortcuts: live,
            mark: None,
        }))
        .shortcuts
    };
    assert_eq!(info(vec![one.clone()]), [one]);
    assert_eq!(info(Vec::new()), [Shortcut::primary("c")]);
}

#[test]
fn assistive_expand_and_collapse_open_and_close_a_button_menu() {
    let mut h = Harness::new();
    let button = h.id("options");
    let act = |h: &mut Harness, action| {
        let changed =
            h.ui.semantic_action(&mut h.r, action, &mut Measure)
                .unwrap();
        h.prepare();
        changed
    };
    assert!(!act(&mut h, SemanticAction::Collapse(button)));
    assert!(act(&mut h, SemanticAction::Expand(button)));
    assert_eq!(h.menus(), ["Options"]);
    assert!(!act(&mut h, SemanticAction::Expand(button)));
    assert!(act(&mut h, SemanticAction::Collapse(button)));
    assert!(h.menus().is_empty());
}
