use crate::*;

struct Measure;
impl TextMeasure for Measure {
    fn measure(&mut self, _: ElementId, r: TextRequest<'_>) -> Result<[f32; 2], UiError> {
        Ok([r.text.chars().count() as f32 * 8., 16.])
    }
}

const NAMES: [&str; 8] = [
    "Cargo.toml",
    "README.md",
    "build.rs",
    "benches",
    "docs",
    "examples",
    "src",
    "tests",
];

struct Files {
    names: Vec<String>,
    selection: ListSelection,
    proposals: usize,
    /// Visible rows.
    rows: f32,
    /// Keys from `on_open`, which is bound while this is `Some`.
    opened: Option<Vec<Key>>,
    /// Selecting a row moves it to the front.
    recent_first: bool,
    inert: bool,
    /// Enter presses that reached the parent.
    enters: usize,
}
impl View for Files {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let mut list = list_view(cx)
            .key("files")
            .accessibility_label("Files")
            .height(self.rows * ThemeMetrics::balanced().row_height)
            .selection(&self.selection)
            .items(self.names.len(), |i| {
                ListItem::new(self.names[i].as_str(), &self.names[i]).icon(Icon::FILE)
            })
            .on_change(cx.listener(|s, e: &ListSelectionEvent, _| {
                s.selection = e.selection.clone();
                s.proposals += 1;
                if s.recent_first {
                    let selection = &s.selection;
                    s.names
                        .sort_by_key(|n| !selection.is_selected(&n.as_str().into()));
                }
            }));
        if self.opened.is_some() {
            list = list.on_open(cx.listener(|s, e: &OpenEvent, _| {
                s.opened.as_mut().unwrap().push(e.key.clone());
            }));
        }
        column()
            .padding(10.)
            .gap(10.)
            .on_key_down(cx.listener(|s, e: &KeyInput, _| {
                s.enters += usize::from(e.event.key == KeyboardKey::Enter);
            }))
            .child(button("Before").key("before"))
            .child(list.into_element().inert(self.inert))
    }
}

struct Harness {
    r: Runtime,
    e: Entity<Files>,
    ui: Ui,
}
impl Harness {
    fn new(mode: SelectionMode) -> Self {
        Self::with_rows(mode, 8.)
    }
    fn with_rows(mode: SelectionMode, rows: f32) -> Self {
        let mut r = Runtime::new();
        let e = r.update(|cx| {
            cx.new(|_| Files {
                names: NAMES.iter().map(|n| n.to_string()).collect(),
                selection: ListSelection::new(mode),
                proposals: 0,
                rows,
                opened: None,
                recent_first: false,
                inert: false,
                enters: 0,
            })
        });
        let ui = Ui::new(&mut r, e.clone()).unwrap();
        let mut h = Self { r, e, ui };
        h.prepare();
        h.ui.focus(h.id("files"));
        h.prepare();
        h
    }
    fn prepare(&mut self) {
        // The list measures its viewport before describing rows.
        for _ in 0..3 {
            self.ui
                .prepare(&mut self.r, [400., 400.], &mut Measure)
                .unwrap();
        }
    }
    fn read<R>(&mut self, f: impl FnOnce(&Files) -> R) -> R {
        let e = self.e.clone();
        self.r.update(|cx| f(&e.read(cx)))
    }
    fn find(&self, key: &str) -> Option<ElementId> {
        let key = Key::from(key);
        self.ui
            .elements()
            .find(|e| e.key == Some(&key))
            .map(|e| e.id)
    }
    fn id(&self, key: &str) -> ElementId {
        self.find(key)
            .unwrap_or_else(|| panic!("no element {key:?}"))
    }
    /// The option row inside the virtual list's slot for `key`.
    fn row(&self, key: &str) -> ElementId {
        let slot = self.id(key);
        self.ui
            .elements()
            .find(|e| e.parent == Some(slot))
            .unwrap()
            .id
    }
    fn key_with(&mut self, key: KeyboardKey, modifiers: Modifiers) -> bool {
        let event = KeyEvent {
            physical_key: Default::default(),
            key,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let prevented = self.ui.key(&mut self.r, event).unwrap().default_prevented;
        self.prepare();
        prevented
    }
    fn key(&mut self, key: KeyboardKey) -> bool {
        self.key_with(key, Modifiers::default())
    }
    fn click(&mut self, key: &str, modifiers: Modifiers) {
        let b = self.ui.element(self.row(key)).unwrap().bounds;
        let position = [b.x + 4., b.y + b.height / 2.];
        let button = PointerButton::Primary;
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
            self.ui.pointer(&mut self.r, event).unwrap();
            self.prepare();
        }
    }
    fn update(&mut self, f: impl FnOnce(&mut Files)) {
        let e = self.e.clone();
        self.r.update(|cx| e.update(cx, |s, _| f(s)));
        self.prepare();
    }
    fn center(&self, key: &str) -> [f32; 2] {
        let b = self.ui.element(self.row(key)).unwrap().bounds;
        [b.x + 4., b.y + b.height / 2.]
    }
    /// One press and release, with the click count a host reports.
    fn press(&mut self, position: [f32; 2], modifiers: Modifiers, count: u8) {
        let button = PointerButton::Primary;
        let down = PointerEvent::Down {
            position,
            button,
            modifiers,
        };
        let up = PointerEvent::Up {
            position,
            button,
            modifiers,
        };
        for (event, count) in [(down, count), (up, 1)] {
            self.ui
                .pointer_with_text_clicks(&mut self.r, event, &mut Measure, false, count)
                .unwrap();
            self.prepare();
        }
    }
    fn opened(&mut self) -> Vec<Key> {
        self.read(|s| s.opened.clone().unwrap_or_default())
    }
    fn selected(&mut self) -> Vec<String> {
        let mut keys: Vec<String> = self.read(|s| {
            s.selection
                .selected()
                .iter()
                .map(|k| match k {
                    Key::String(s) => s.to_string(),
                    Key::Integer(i) => i.to_string(),
                })
                .collect()
        });
        keys.sort_by_key(|k| NAMES.iter().position(|n| n == k));
        keys
    }
    fn active(&mut self) -> Option<Key> {
        self.read(|s| s.selection.active().cloned())
    }
}

fn primary() -> Modifiers {
    Modifiers {
        control: !cfg!(target_os = "macos"),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    }
}
fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Modifiers::default()
    }
}

#[test]
fn single_selection_follows_arrows_pages_and_ends() {
    let mut h = Harness::with_rows(SelectionMode::Single, 4.);
    assert!(h.key(KeyboardKey::ArrowDown));
    assert_eq!(h.selected(), ["README.md"]);
    assert!(h.key(KeyboardKey::ArrowUp));
    assert_eq!(h.selected(), ["Cargo.toml"]);
    // Up at the top changes nothing and proposes nothing.
    let proposals = h.read(|s| s.proposals);
    assert!(h.key(KeyboardKey::ArrowUp));
    assert_eq!(h.read(|s| s.proposals), proposals);
    // A page is the 4 visible rows.
    assert!(h.key(KeyboardKey::PageDown));
    assert_eq!(h.selected(), ["docs"]);
    assert!(h.key(KeyboardKey::End));
    assert_eq!(h.selected(), ["tests"]);
    // The active row scrolled into view.
    assert!(h.find("tests").is_some());
    assert!(h.find("Cargo.toml").is_none());
    assert!(h.key(KeyboardKey::Home));
    assert_eq!(h.selected(), ["Cargo.toml"]);
    // Primary moves only the active row; Space selects it.
    assert!(h.key_with(KeyboardKey::ArrowDown, primary()));
    assert_eq!(h.selected(), ["Cargo.toml"]);
    assert_eq!(h.active(), Some(Key::from("README.md")));
    assert!(h.key(KeyboardKey::Space));
    assert_eq!(h.selected(), ["README.md"]);
    // Shift does not extend in single mode.
    assert!(h.key_with(KeyboardKey::ArrowDown, shift()));
    assert_eq!(h.selected(), ["build.rs"]);
    // Clicks select, and Primary-click does not deselect in single mode.
    h.click("benches", Modifiers::default());
    assert_eq!(h.selected(), ["benches"]);
    h.click("Cargo.toml", primary());
    assert_eq!(h.selected(), ["Cargo.toml"]);
    h.click("Cargo.toml", primary());
    assert_eq!(h.selected(), ["Cargo.toml"]);
}

#[test]
fn multiple_selection_extends_with_shift_and_toggles_with_primary() {
    let mut h = Harness::new(SelectionMode::Multiple);
    h.click("README.md", Modifiers::default());
    assert!(h.key_with(KeyboardKey::ArrowDown, shift()));
    assert!(h.key_with(KeyboardKey::ArrowDown, shift()));
    assert_eq!(h.selected(), ["README.md", "build.rs", "benches"]);
    // Shift-click selects from the anchor.
    h.click("docs", shift());
    assert_eq!(h.selected(), ["README.md", "build.rs", "benches", "docs"]);
    // Primary-click toggles and moves the anchor.
    h.click("build.rs", primary());
    assert_eq!(h.selected(), ["README.md", "benches", "docs"]);
    h.click("src", primary());
    assert_eq!(h.selected(), ["README.md", "benches", "docs", "src"]);
    // Primary+Shift adds a range from the new anchor.
    h.click(
        "tests",
        Modifiers {
            shift: true,
            ..primary()
        },
    );
    assert_eq!(
        h.selected(),
        ["README.md", "benches", "docs", "src", "tests"]
    );
    // Primary+Space toggles the active row; Primary moves it without selecting.
    assert!(h.key_with(KeyboardKey::ArrowUp, primary()));
    assert!(h.key_with(KeyboardKey::ArrowUp, primary()));
    assert_eq!(h.active(), Some(Key::from("examples")));
    assert!(h.key_with(KeyboardKey::Space, primary()));
    assert_eq!(
        h.selected(),
        ["README.md", "benches", "docs", "examples", "src", "tests"]
    );
    // Primary+A selects everything; a plain move selects one row again.
    assert!(h.key_with(KeyboardKey::Character("a".into()), primary()));
    assert_eq!(h.selected(), NAMES);
    assert!(h.key(KeyboardKey::ArrowDown));
    assert_eq!(h.selected(), ["src"]);
}

#[test]
fn typing_selects_the_next_row_starting_with_the_typed_text() {
    let mut h = Harness::new(SelectionMode::Multiple);
    assert!(h.key(KeyboardKey::Character("b".into())));
    assert_eq!(h.selected(), ["build.rs"]);
    // A repeated letter cycles; a longer prefix keeps the current match.
    assert!(h.key(KeyboardKey::Character("b".into())));
    assert_eq!(h.selected(), ["benches"]);
    assert!(h.key(KeyboardKey::Character("b".into())));
    assert_eq!(h.selected(), ["build.rs"]);
    assert!(h.key(KeyboardKey::Character("e".into())));
    assert_eq!(h.selected(), ["benches"]);
    // Type-ahead does not extend a range, even with Shift.
    h.click("Cargo.toml", Modifiers::default());
    assert!(h.key_with(KeyboardKey::Character("S".into()), shift()));
    assert_eq!(h.selected(), ["src"]);
    // Primary+A is select-all, not type-ahead; other shortcuts pass through.
    assert!(!h.key_with(KeyboardKey::Character("x".into()), primary()));
    assert_eq!(h.selected(), ["src"]);
}

#[test]
fn selection_paints_inactive_without_focus_and_publishes_listbox_semantics() {
    let mut h = Harness::new(SelectionMode::Multiple);
    h.click("README.md", Modifiers::default());
    h.click("docs", primary());
    let theme = Theme::dark();
    let c = theme.palette();
    let background = |h: &Harness, key: &str| h.ui.element(h.row(key)).unwrap().background;
    assert_eq!(h.ui.focused_element(), Some(h.id("files")));
    assert_eq!(background(&h, "README.md"), Some(c.row_selected));
    assert_eq!(background(&h, "build.rs"), None);
    h.ui.focus(h.id("before"));
    h.prepare();
    assert_eq!(background(&h, "README.md"), Some(c.row_selected_inactive));

    let list = h.ui.semantic_node(h.id("files")).unwrap();
    assert_eq!(list.role, SemanticRole::ListBox);
    assert_eq!(list.label, Some("Files"));
    assert!(list.multiselectable);
    assert!(list.focusable);
    assert_eq!(list.active_descendant, Some(h.row("docs")));
    let option = h.ui.semantic_node(h.row("README.md")).unwrap();
    assert_eq!(option.role, SemanticRole::ListBoxOption);
    assert_eq!(option.label, Some("README.md"));
    assert_eq!(option.selected, Some(true));
    assert_eq!(
        (option.position_in_set, option.set_size),
        (Some(1), Some(8))
    );
    assert!(!option.focusable);
    // One Tab stop: Tab from the button enters the list, and the next leaves it.
    h.ui.focus_next(false);
    h.prepare();
    assert_eq!(h.ui.focused_element(), Some(h.id("files")));
    h.ui.focus_next(false);
    h.prepare();
    assert_eq!(h.ui.focused_element(), Some(h.id("before")));
    let single = Harness::new(SelectionMode::Single);
    let list = single.ui.semantic_node(single.id("files")).unwrap();
    assert!(!list.multiselectable);
}

#[test]
fn assistive_selection_is_controlled() {
    let mut h = Harness::new(SelectionMode::Single);
    let row = h.row("docs");
    assert!(
        h.ui.semantic_action(&mut h.r, SemanticAction::Select(row), &mut Measure)
            .unwrap()
    );
    h.prepare();
    assert_eq!(h.selected(), ["docs"]);
    assert_eq!(h.active(), Some(Key::from("docs")));
}

/// A list below the fold of a scrolling page.
struct Page {
    selection: ListSelection,
}
impl View for Page {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column()
            .key("page")
            .fill_width()
            .height(200.)
            .scroll_y()
            .child(column().height(600.))
            .child(
                list_view(cx)
                    .key("files")
                    .height(200.)
                    .selection(&self.selection)
                    .items(NAMES.len(), |i| ListItem::new(NAMES[i], NAMES[i]))
                    .on_change(cx.listener(|s, e: &ListSelectionEvent, _| {
                        s.selection = e.selection.clone();
                    })),
            )
    }
}
#[test]
fn only_a_focused_list_scrolls_the_page_to_its_highlight() {
    let mut r = Runtime::new();
    let e = r.update(|cx| {
        cx.new(|_| Page {
            selection: ListSelection::new(SelectionMode::Single),
        })
    });
    let mut ui = Ui::new(&mut r, e.clone()).unwrap();
    let element = |ui: &Ui, key: &str| {
        let e = ui.elements().find(|e| e.key == Some(&Key::from(key)));
        let e = e.unwrap();
        (e.id, e.scroll_offset[1])
    };
    let prepare = |r: &mut Runtime, ui: &mut Ui, width| {
        ui.prepare(r, [width, 200.], &mut Measure).unwrap();
        ui.prepare(r, [width, 200.], &mut Measure).unwrap();
        element(ui, "page").1
    };
    assert_eq!(prepare(&mut r, &mut ui, 300.), 0.);
    // Neither does a new layout of the page.
    assert_eq!(prepare(&mut r, &mut ui, 400.), 0.);
    ui.focus(element(&ui, "files").0);
    ui.key(
        &mut r,
        KeyEvent {
            key: KeyboardKey::ArrowDown,
            pressed: true,
            repeat: false,
            physical_key: Default::default(),
            modifiers: Modifiers::default(),
        },
    )
    .unwrap();
    assert!(prepare(&mut r, &mut ui, 400.) > 400.);
}

fn with_control() -> Modifiers {
    Modifiers {
        control: true,
        ..Modifiers::default()
    }
}
fn with_meta() -> Modifiers {
    Modifiers {
        meta: true,
        ..Modifiers::default()
    }
}
#[test]
fn enter_opens_the_active_row_once_and_without_selecting_it() {
    let mut h = Harness::new(SelectionMode::Multiple);
    // Without a listener, Enter belongs to the ancestors.
    assert!(!h.key(KeyboardKey::Enter));
    assert_eq!(h.read(|s| s.enters), 1);

    h.update(|s| s.opened = Some(Vec::new()));
    h.click("README.md", Modifiers::default());
    h.key_with(KeyboardKey::ArrowDown, primary());
    let before = h.read(|s| (s.selection.clone(), s.proposals));
    assert!(h.key(KeyboardKey::Enter));
    assert_eq!(h.opened(), ["build.rs".into()]);
    assert_eq!(h.read(|s| (s.selection.clone(), s.proposals)), before);
    assert_eq!(h.read(|s| s.enters), 1);

    // A held Enter is consumed without opening again.
    let repeat = KeyEvent {
        physical_key: Default::default(),
        key: KeyboardKey::Enter,
        pressed: true,
        repeat: true,
        modifiers: Modifiers::default(),
    };
    assert!(h.ui.key(&mut h.r, repeat).unwrap().default_prevented);
    for modifiers in [shift(), with_control(), with_meta()] {
        assert!(!h.key_with(KeyboardKey::Enter, modifiers));
    }
    assert_eq!(h.opened().len(), 1);
    assert_eq!(h.read(|s| s.enters), 4);
    h.key(KeyboardKey::Space);
    assert_eq!(h.opened().len(), 1);

    // An empty list has nothing to open.
    h.update(|s| s.names.clear());
    assert!(!h.key(KeyboardKey::Enter));
    assert_eq!(h.opened().len(), 1);
}
#[test]
fn a_double_click_opens_once_and_a_click_only_selects() {
    let mut h = Harness::new(SelectionMode::Multiple);
    h.update(|s| s.opened = Some(Vec::new()));
    let at = h.center("docs");
    h.press(at, Modifiers::default(), 1);
    assert_eq!(h.selected(), ["docs"]);
    assert!(h.opened().is_empty());
    h.press(at, Modifiers::default(), 2);
    h.press(at, Modifiers::default(), 3);
    assert_eq!(h.opened(), ["docs".into()]);
    assert_eq!(h.selected(), ["docs"]);
    for modifiers in [shift(), with_control(), with_meta()] {
        h.press(at, modifiers, 1);
        h.press(at, modifiers, 2);
    }
    assert_eq!(h.opened().len(), 1);

    h.update(|s| s.inert = true);
    h.press(at, Modifiers::default(), 1);
    h.press(at, Modifiers::default(), 2);
    h.key(KeyboardKey::Enter);
    assert_eq!(h.opened().len(), 1);
}
#[test]
fn a_double_click_opens_only_the_row_under_both_clicks() {
    let mut h = Harness::new(SelectionMode::Single);
    h.update(|s| {
        s.opened = Some(Vec::new());
        s.recent_first = true;
    });
    // The first click moves "docs" away, and "benches" under the pointer.
    let at = h.center("docs");
    h.press(at, Modifiers::default(), 1);
    assert_ne!(h.center("docs"), at);
    h.press(at, Modifiers::default(), 2);
    assert!(h.opened().is_empty());
    assert_eq!(h.selected(), ["benches"]);

    // A rebuilt list that keeps the row in place opens it.
    let at = h.center("benches");
    h.press(at, Modifiers::default(), 1);
    h.update(|s| s.names.push("zebra".into()));
    h.press(at, Modifiers::default(), 2);
    assert_eq!(h.opened(), ["benches".into()]);
}
#[test]
fn a_double_click_opens_a_row_that_the_edge_cuts_off() {
    let mut h = Harness::with_rows(SelectionMode::Single, 3.5);
    h.update(|s| s.opened = Some(Vec::new()));
    let center = h.center("benches");
    let at = [
        center[0],
        center[1] - ThemeMetrics::balanced().row_height / 4.,
    ];
    h.press(at, Modifiers::default(), 1);
    assert_eq!(h.selected(), ["benches"]);
    assert_eq!(h.center("benches"), center);
    h.press(at, Modifiers::default(), 2);
    assert_eq!(h.opened(), ["benches".into()]);
    // The keyboard still scrolls to the active row.
    let top = h.center("benches")[1];
    h.key(KeyboardKey::ArrowDown);
    assert!(h.center("benches")[1] < top);
}
#[test]
fn assistive_activation_selects_without_opening() {
    let mut h = Harness::new(SelectionMode::Single);
    h.update(|s| s.opened = Some(Vec::new()));
    for (key, action) in [
        ("docs", SemanticAction::Activate as fn(ElementId) -> _),
        ("src", SemanticAction::Select),
    ] {
        let action = action(h.row(key));
        h.ui.semantic_action(&mut h.r, action, &mut Measure)
            .unwrap();
        h.prepare();
        assert_eq!(h.selected(), [key]);
    }
    assert!(h.opened().is_empty());
}
