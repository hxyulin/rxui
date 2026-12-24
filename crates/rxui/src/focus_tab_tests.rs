use crate::FixedMeasure as Measure;
use crate::*;
fn keyed(ui: &Ui, key: &str) -> ElementId {
    ui.elements()
        .find(|e| e.key == Some(&Key::from(key)))
        .unwrap()
        .id
}
fn prepare(r: &mut Runtime, ui: &mut Ui) {
    ui.prepare(r, [640., 400.], &mut Measure).unwrap();
}
fn activate(r: &mut Runtime, ui: &mut Ui, key: &str) {
    let id = keyed(ui, key);
    assert!(
        ui.semantic_action(r, SemanticAction::Activate(id), &mut Measure)
            .unwrap()
    );
    prepare(r, ui);
}
fn key(r: &mut Runtime, ui: &mut Ui, key: KeyboardKey) -> InputResult {
    ui.key(
        r,
        KeyEvent {
            physical_key: Default::default(),
            key,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        },
    )
    .unwrap()
}
struct FocusPage {
    handle: FocusHandle,
    saved: Option<FocusPlacement>,
    show: bool,
    disabled: bool,
    duplicate: bool,
}
impl View for FocusPage {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let mut group = column()
            .key("scope")
            .focus_scope(FocusScope::Cycle)
            .focus_handle(self.handle.clone())
            .child(text_input("First").key("first"))
            .child(text_input("Second").key("second").disabled(self.disabled));
        if !self.show {
            group = group.layout(|s| s.display = taffy::Display::None);
        }
        let mut root = column()
            .child(button("Outside").key("outside"))
            .child(
                button("Restore")
                    .key("restore")
                    .on_click(cx.listener(|s, _, cx| {
                        s.saved = Some(s.handle.placement(cx).unwrap());
                        s.handle.focus(cx).unwrap();
                    })),
            )
            .child(group);
        if self.duplicate {
            root = root.child(column().focus_handle(self.handle.clone()));
        }
        root
    }
}
#[test]
fn scope_cycles_restores_and_resolves_handles_in_only_the_source_window() {
    let mut r = Runtime::new();
    let e = r.update(|cx| {
        cx.new(|_| FocusPage {
            handle: FocusHandle::new(),
            saved: None,
            show: true,
            disabled: false,
            duplicate: false,
        })
    });
    let mut a = Ui::new(&mut r, e.clone()).unwrap();
    let mut b = Ui::new(&mut r, e.clone()).unwrap();
    prepare(&mut r, &mut a);
    prepare(&mut r, &mut b);
    assert!(a.focus(keyed(&a, "first")));
    assert!(a.focus_next(false));
    assert_eq!(a.focused_element(), Some(keyed(&a, "second")));
    assert!(a.focus_next(false));
    assert_eq!(a.focused_element(), Some(keyed(&a, "first")));
    assert!(a.focus_next(true));
    assert_eq!(a.focused_element(), Some(keyed(&a, "second")));
    a.focus(keyed(&a, "outside"));
    activate(&mut r, &mut a, "restore");
    assert_eq!(a.focused_element(), Some(keyed(&a, "second")));
    assert_eq!(b.focused_element(), None);
    let saved = r.update(|cx| e.read(cx).saved.clone().unwrap());
    let foreign = r.update(|cx| e.read(cx).handle.clone());
    assert_eq!(
        r.update(|cx| foreign.focus(cx)),
        Err(FocusError::NoPlacement)
    );
    r.update(|cx| e.update(cx, |s, _| s.disabled = true));
    prepare(&mut r, &mut a);
    r.update(|cx| saved.focus(cx)).unwrap();
    prepare(&mut r, &mut a);
    assert_eq!(a.focused_element(), Some(keyed(&a, "first")));
    let mut other = Runtime::new();
    assert_eq!(
        other.update(|cx| saved.focus(cx)),
        Err(FocusError::WrongRuntime)
    );
    r.update(|cx| e.update(cx, |s, _| s.show = false));
    prepare(&mut r, &mut a);
    assert_eq!(a.focused_element(), None);
    r.update(|cx| saved.focus(cx)).unwrap();
    prepare(&mut r, &mut a);
    assert_eq!(a.focused_element(), None);
    drop(a);
    assert_eq!(r.update(|cx| saved.focus(cx)), Err(FocusError::Disposed));
    prepare(&mut r, &mut b);
}
#[test]
fn duplicate_focus_bindings_fail_and_retry_without_panicking() {
    let mut r = Runtime::new();
    let e = r.update(|cx| {
        cx.new(|_| FocusPage {
            handle: FocusHandle::new(),
            saved: None,
            show: true,
            disabled: false,
            duplicate: true,
        })
    });
    let mut ui = Ui::new(&mut r, e.clone()).unwrap();
    assert!(matches!(
        ui.prepare(&mut r, [640., 400.], &mut Measure),
        Err(UiError::DuplicateFocusHandle)
    ));
    r.update(|cx| e.update(cx, |s, _| s.duplicate = false));
    prepare(&mut r, &mut ui);
    activate(&mut r, &mut ui, "restore");
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "first")));
}
struct Document {
    name: String,
    handle: ScrollHandle,
}
impl View for Document {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column()
            .fill_height()
            .child(
                text_input(self.name.clone())
                    .key("field")
                    .accessibility_label(self.name.clone())
                    .on_change(cx.listener(|s, e: &TextChangeEvent, _| s.name = e.value.clone())),
            )
            .child(
                scroll_area(
                    column().children((0..40).map(|i| label(format!("Line {i}")).height(24.))),
                )
                .handle(self.handle.clone())
                .size(400., 100.),
            )
    }
}
struct Page {
    selected: Option<Key>,
    entries: Vec<u32>,
    docs: Vec<Entity<Document>>,
    policy: TabContentPolicy,
    activation: TabActivation,
    disabled: bool,
    close: Option<TabCloseEvent>,
}
impl View for Page {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let mut group = tabs()
            .key("tabs")
            .content_policy(self.policy)
            .activation(self.activation)
            .tabs(self.entries.iter().map(|i| {
                tab(*i, format!("Doc {i}"), self.docs[*i as usize].clone())
                    .closable(true)
                    .disabled(self.disabled && *i == 1)
            }))
            .on_select(cx.listener(|s, e: &TabSelectEvent, _| s.selected = Some(e.key.clone())))
            .on_close(cx.listener(|s, e: &TabCloseEvent, _| {
                s.entries.retain(|i| Key::from(*i) != e.key);
                s.selected = e.next_selection.clone();
                s.close = Some(e.clone());
            }));
        if let Some(selected) = &self.selected {
            group = group.selected(selected.clone());
        }
        column()
            .fill_width()
            .fill_height()
            .child(button("Outside").key("outside"))
            .child(group)
    }
}

fn setup(policy: TabContentPolicy) -> (Runtime, Entity<Page>, Ui) {
    let mut r = Runtime::new();
    let e = r.update(|cx| {
        let docs = (0..3)
            .map(|i| {
                cx.new(|_| Document {
                    name: format!("Field {i}"),
                    handle: ScrollHandle::new(),
                })
            })
            .collect();
        cx.new(|_| Page {
            selected: Some(0.into()),
            entries: vec![0, 1, 2],
            docs,
            policy,
            activation: TabActivation::Automatic,
            disabled: false,
            close: None,
        })
    });
    let mut ui = Ui::new(&mut r, e.clone()).unwrap();
    prepare(&mut r, &mut ui);
    (r, e, ui)
}
fn header(ui: &Ui, name: &str) -> ElementId {
    ui.semantics()
        .find(|s| s.role == SemanticRole::Tab && s.label == Some(name))
        .unwrap()
        .id
}
#[test]
fn tabs_retain_mounts_scroll_and_editor_selection_and_restore_panel_focus() {
    let (mut r, e, mut ui) = setup(TabContentPolicy::KeepMounted);
    assert_eq!(ui.mount_ids().count(), 4);
    let field = keyed(&ui, "field");
    assert!(ui.focus(field));
    let revision = ui.element(field).unwrap().text_revision;
    ui.semantic_action(
        &mut r,
        SemanticAction::SetSelection {
            target: field,
            text_revision: revision,
            selection: TextSelection {
                anchor: TextPosition::new(2),
                focus: TextPosition::new(4),
            },
        },
        &mut Measure,
    )
    .unwrap();
    let viewport = ui.elements().find(|n| n.scroll_range[1] > 0.).unwrap();
    let point = [viewport.bounds.x + 2., viewport.bounds.y + 2.];
    let scroll_id = viewport.id;
    assert!(ui.scroll(point, [0., 80.]).unwrap());
    r.update(|cx| e.update(cx, |s, _| s.selected = Some(1.into())));
    prepare(&mut r, &mut ui);
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "field")));
    assert_ne!(keyed(&ui, "field"), field);
    r.update(|cx| e.update(cx, |s, _| s.selected = Some(0.into())));
    prepare(&mut r, &mut ui);
    assert_eq!(keyed(&ui, "field"), field);
    assert_eq!(ui.focused_element(), Some(field));
    assert_eq!(
        ui.element(field)
            .unwrap()
            .editing
            .unwrap()
            .selection
            .range(),
        2..4
    );
    assert_eq!(ui.element(scroll_id).unwrap().scroll_offset[1], 80.);
    assert_eq!(ui.mount_ids().count(), 4);
    // Tab enters the remembered panel target rather than an arbitrary first control.
    ui.focus(header(&ui, "Doc 0"));
    assert!(ui.focus_next(false));
    assert_eq!(ui.focused_element(), Some(field));
}
#[test]
fn tab_keys_roving_stop_manual_activation_close_and_disabled_headers() {
    let (mut r, e, mut ui) = setup(TabContentPolicy::KeepMounted);
    ui.focus(header(&ui, "Doc 0"));
    assert!(key(&mut r, &mut ui, KeyboardKey::ArrowRight).default_prevented);
    prepare(&mut r, &mut ui);
    assert_eq!(r.update(|cx| e.read(cx).selected.clone()), Some(1.into()));
    assert_eq!(ui.focused_element(), Some(header(&ui, "Doc 1")));
    assert!(ui.focus_next(false));
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "field")));
    r.update(|cx| {
        e.update(cx, |s, _| {
            s.activation = TabActivation::Manual;
            s.selected = Some(0.into());
            s.disabled = true;
        })
    });
    prepare(&mut r, &mut ui);
    ui.focus(header(&ui, "Doc 0"));
    key(&mut r, &mut ui, KeyboardKey::ArrowRight);
    prepare(&mut r, &mut ui);
    assert_eq!(ui.focused_element(), Some(header(&ui, "Doc 2")));
    assert_eq!(r.update(|cx| e.read(cx).selected.clone()), Some(0.into()));
    assert!(ui.activate_focused(&mut r).unwrap());
    prepare(&mut r, &mut ui);
    assert_eq!(r.update(|cx| e.read(cx).selected.clone()), Some(2.into()));
    assert!(key(&mut r, &mut ui, KeyboardKey::Delete).default_prevented);
    prepare(&mut r, &mut ui);
    assert_eq!(r.update(|cx| e.read(cx).selected.clone()), Some(0.into()));
    assert_eq!(ui.focused_element(), Some(header(&ui, "Doc 0")));
    assert_eq!(
        r.update(|cx| e.read(cx).close.clone().unwrap().next_selection),
        Some(0.into())
    );
}
#[test]
fn mount_selected_disposes_widget_placement_but_retains_application_entity() {
    let (mut r, e, mut ui) = setup(TabContentPolicy::MountSelected);
    assert_eq!(ui.mount_ids().count(), 2);
    let old = keyed(&ui, "field");
    ui.focus(old);
    let doc = r.update(|cx| e.read(cx).docs[0].clone());
    r.update(|cx| e.update(cx, |s, _| s.selected = Some(1.into())));
    prepare(&mut r, &mut ui);
    assert!(!ui.contains_element(old));
    assert_eq!(ui.mount_ids().count(), 2);
    r.update(|cx| doc.update(cx, |s, _| s.name = "Saved model".into()));
    r.update(|cx| e.update(cx, |s, _| s.selected = Some(0.into())));
    prepare(&mut r, &mut ui);
    assert_ne!(keyed(&ui, "field"), old);
    assert_eq!(
        ui.element(keyed(&ui, "field")).unwrap().text,
        Some("Saved model")
    );
}
#[cfg(feature = "accessibility")]
#[test]
fn tab_accessibility_links_and_selection_update_on_controlled_switch() {
    let (mut r, e, mut ui) = setup(TabContentPolicy::KeepMounted);
    let mut cache = AccessKitTree::new();
    let first = cache.update(&ui, "Tabs", 2.).unwrap().unwrap();
    let panel = first
        .nodes
        .iter()
        .find(|(_, n)| n.role() == accesskit::Role::TabPanel)
        .unwrap();
    let header = first
        .nodes
        .iter()
        .find(|(_, n)| n.role() == accesskit::Role::Tab && n.is_selected() == Some(true))
        .unwrap();
    assert_eq!(header.1.controls(), &[panel.0]);
    assert_eq!(panel.1.labelled_by(), &[header.0]);
    let mut consumer = accesskit_consumer::Tree::new(first, true);
    r.update(|cx| e.update(cx, |s, _| s.selected = Some(1.into())));
    prepare(&mut r, &mut ui);
    consumer.update_and_process_changes(
        cache.update(&ui, "Tabs", 2.).unwrap().unwrap(),
        &mut Changes,
    );
    let node = ui
        .semantics()
        .find(|n| n.role == SemanticRole::TabPanel)
        .unwrap();
    assert_eq!(node.label, Some("Doc 1"));
}

#[cfg(feature = "accessibility")]
struct Changes;
#[cfg(feature = "accessibility")]
impl accesskit_consumer::TreeChangeHandler for Changes {
    fn node_added(&mut self, _: &accesskit_consumer::NodeRef) {}
    fn node_updated(&mut self, _: &accesskit_consumer::NodeRef, _: &accesskit_consumer::NodeRef) {}
    fn focus_moved(
        &mut self,
        _: Option<&accesskit_consumer::NodeRef>,
        _: Option<&accesskit_consumer::NodeRef>,
    ) {
    }
    fn node_removed(&mut self, _: &accesskit_consumer::NodeRef) {}
}

#[test]
fn tab_validation_retry_reordering_and_last_close_preserve_a_valid_focus_target() {
    let (mut r, e, mut ui) = setup(TabContentPolicy::KeepMounted);
    r.update(|cx| e.update(cx, |s, _| s.entries.push(0)));
    assert!(matches!(
        ui.prepare(&mut r, [640., 400.], &mut Measure),
        Err(UiError::DuplicateTabKey)
    ));
    r.update(|cx| {
        e.update(cx, |s, _| {
            s.entries = vec![2, 1, 0];
            s.selected = Some(99.into());
        })
    });
    assert!(matches!(
        ui.prepare(&mut r, [640., 400.], &mut Measure),
        Err(UiError::InvalidTabSelection)
    ));
    r.update(|cx| e.update(cx, |s, _| s.selected = Some(0.into())));
    prepare(&mut r, &mut ui);
    let field = keyed(&ui, "field");
    ui.focus(field);
    r.update(|cx| e.update(cx, |s, _| s.entries.reverse()));
    prepare(&mut r, &mut ui);
    assert_eq!(keyed(&ui, "field"), field);
    assert_eq!(ui.focused_element(), Some(field));
    for name in ["Doc 0", "Doc 1", "Doc 2"] {
        ui.focus(header(&ui, name));
        assert!(key(&mut r, &mut ui, KeyboardKey::Delete).default_prevented);
        prepare(&mut r, &mut ui);
    }
    assert!(r.update(|cx| e.read(cx).entries.is_empty()));
    assert_eq!(r.update(|cx| e.read(cx).selected.clone()), None);
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "outside")));
    assert_eq!(ui.mount_ids().count(), 1);
}
#[test]
fn tab_stop_exclusion_keeps_pointer_programmatic_and_assistive_activation_available() {
    struct Buttons {
        clicks: u32,
    }
    impl View for Buttons {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            row()
                .child(button("First").key("first"))
                .child(
                    button("Skip")
                        .key("skip")
                        .tab_stop(false)
                        .on_click(cx.listener(|s, _, _| s.clicks += 1)),
                )
                .child(button("Last").key("last"))
        }
    }
    let mut r = Runtime::new();
    let e = r.update(|cx| cx.new(|_| Buttons { clicks: 0 }));
    let mut ui = Ui::new(&mut r, e.clone()).unwrap();
    prepare(&mut r, &mut ui);
    ui.focus(keyed(&ui, "first"));
    ui.focus_next(false);
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "last")));
    let skip = keyed(&ui, "skip");
    ui.focus(skip);
    assert!(ui.activate_focused(&mut r).unwrap());
    prepare(&mut r, &mut ui);
    let b = ui.element(skip).unwrap().bounds;
    let point = [b.x + 2., b.y + 2.];
    ui.pointer(&mut r, PointerEvent::Pressed(point)).unwrap();
    ui.pointer(&mut r, PointerEvent::Released(point)).unwrap();
    prepare(&mut r, &mut ui);
    assert_eq!(r.update(|cx| e.read(cx).clicks), 2);
    assert!(
        ui.semantic_action(&mut r, SemanticAction::Activate(skip), &mut Measure)
            .unwrap()
    );
    assert_eq!(r.update(|cx| e.read(cx).clicks), 3);
}
#[test]
fn tab_navigation_does_not_restore_a_non_tab_stop_but_explicit_focus_can() {
    struct Page {
        focus: FocusHandle,
    }
    impl View for Page {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .child(button("Outside").key("outside"))
                .child(
                    column()
                        .focus_scope(FocusScope::Group)
                        .focus_handle(self.focus.clone())
                        .child(button("First").key("first"))
                        .child(button("Skip").key("skip").tab_stop(false)),
                )
                .child(
                    button("Restore")
                        .key("restore")
                        .on_click(cx.listener(|s, _, cx| s.focus.focus(cx).unwrap())),
                )
                .child(tabs().selected(0).tab(tab(
                    0,
                    "Only non-tab-stop content",
                    button("Explicit only").tab_stop(false),
                )))
        }
    }
    let mut r = Runtime::new();
    let e = r.update(|cx| {
        cx.new(|_| Page {
            focus: FocusHandle::new(),
        })
    });
    let mut ui = Ui::new(&mut r, e).unwrap();
    prepare(&mut r, &mut ui);
    let skip = keyed(&ui, "skip");
    ui.focus(skip);
    ui.focus(keyed(&ui, "outside"));
    ui.focus_next(false);
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "first")));
    ui.focus(skip);
    activate(&mut r, &mut ui, "restore");
    assert_eq!(ui.focused_element(), Some(skip));
    let header = ui
        .semantics()
        .find(|n| n.role == SemanticRole::Tab)
        .unwrap()
        .id;
    ui.focus(header);
    ui.focus_next(false);
    assert_eq!(
        ui.semantics()
            .find(|n| Some(n.id) == ui.focused_element())
            .unwrap()
            .role,
        SemanticRole::TabPanel
    );
}

#[test]
fn vertical_tabs_respect_key_prevention_and_do_not_claim_horizontal_arrows() {
    struct Vertical {
        selected: Key,
        prevent: bool,
    }
    impl View for Vertical {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            let mut element = tabs()
                .axis(Axis::Vertical)
                .selected(self.selected.clone())
                .tab(tab(0, "First", label("First content")))
                .tab(tab(1, "Second", label("Second content")))
                .on_select(cx.listener(|s, e: &TabSelectEvent, _| s.selected = e.key.clone()))
                .into_element();
            if self.prevent {
                element = element
                    .on_key_down_capture(cx.listener(|_, e: &KeyInput, _| e.prevent_default()));
            }
            element
        }
    }
    let mut r = Runtime::new();
    let e = r.update(|cx| {
        cx.new(|_| Vertical {
            selected: 0.into(),
            prevent: true,
        })
    });
    let mut ui = Ui::new(&mut r, e.clone()).unwrap();
    prepare(&mut r, &mut ui);
    let first = ui
        .semantics()
        .find(|n| n.role == SemanticRole::Tab && n.label == Some("First"))
        .unwrap()
        .id;
    ui.focus(first);
    assert!(key(&mut r, &mut ui, KeyboardKey::ArrowDown).default_prevented);
    prepare(&mut r, &mut ui);
    assert_eq!(r.update(|cx| e.read(cx).selected.clone()), 0.into());
    r.update(|cx| e.update(cx, |s, _| s.prevent = false));
    prepare(&mut r, &mut ui);
    assert!(!key(&mut r, &mut ui, KeyboardKey::ArrowRight).default_prevented);
    assert!(key(&mut r, &mut ui, KeyboardKey::ArrowDown).default_prevented);
    prepare(&mut r, &mut ui);
    assert_eq!(r.update(|cx| e.read(cx).selected.clone()), 1.into());
    ui.focus_next(false);
    assert_eq!(
        ui.semantics()
            .find(|n| Some(n.id) == ui.focused_element())
            .unwrap()
            .role,
        SemanticRole::TabPanel
    );
}

#[test]
fn entity_panels_constrain_filling_scroll_areas_and_long_headers_reveal_on_navigation() {
    struct LongDocument;
    impl View for LongDocument {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .fill_width()
                .fill_height()
                .min_height(0.)
                .child(label("Top").height(24.))
                .child(scroll_area(column().children(
                    (0..100).map(|i| label(format!("Row {i}")).height(24.)),
                )))
        }
    }
    struct Many {
        doc: Entity<LongDocument>,
        selected: Key,
    }
    impl View for Many {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            tabs()
                .size(300., 200.)
                .selected(self.selected.clone())
                .tabs((0..12).map(|i| tab(i, format!("Document {i}"), self.doc.clone())))
                .on_select(cx.listener(|s, e: &TabSelectEvent, _| s.selected = e.key.clone()))
        }
    }
    let mut r = Runtime::new();
    let e = r.update(|cx| {
        let doc = cx.new(|_| LongDocument);
        cx.new(|_| Many {
            doc,
            selected: 0.into(),
        })
    });
    let mut ui = Ui::new(&mut r, e).unwrap();
    prepare(&mut r, &mut ui);
    let viewport = ui.elements().find(|n| n.scroll_range[1] > 0.).unwrap();
    assert!(
        viewport.bounds.height > 0. && viewport.bounds.height < 200.,
        "panel viewport: {:?}",
        viewport.bounds
    );
    let header = ui
        .semantics()
        .find(|n| n.role == SemanticRole::Tab && n.label == Some("Document 0"))
        .unwrap()
        .id;
    ui.focus(header);
    assert!(key(&mut r, &mut ui, KeyboardKey::End).default_prevented);
    prepare(&mut r, &mut ui);
    let strip = ui
        .semantics()
        .find(|n| n.role == SemanticRole::TabList)
        .unwrap();
    assert!(
        strip.scroll_offset[0] > 0.,
        "overflowing headers should reveal the focused last tab"
    );
    let focused = ui.element(ui.focused_element().unwrap()).unwrap();
    assert!(focused.bounds.intersection(focused.clip_bounds).width > 0.);
}

struct FocusNotifications {
    events: Vec<(&'static str, bool, bool)>,
    show: bool,
    disabled: bool,
    redirect: bool,
    handle: FocusHandle,
}
impl View for FocusNotifications {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let mut group = column().on_focus_change(cx.listener(|s, e: &FocusEvent, _| {
            s.events.push(("group", e.focused, e.keyboard));
        }));
        if self.show {
            group = group.child(
                button("first")
                    .key("first")
                    .disabled(self.disabled)
                    .on_focus_change(cx.listener(|s, e: &FocusEvent, cx| {
                        s.events.push(("first", e.focused, e.keyboard));
                        if e.focused && s.redirect {
                            s.handle.focus(cx).unwrap();
                        }
                    })),
            );
        }
        group.child(
            button("second")
                .key("second")
                .focus_handle(self.handle.clone())
                .on_focus_change(cx.listener(|s, e: &FocusEvent, _| {
                    s.events.push(("second", e.focused, e.keyboard));
                })),
        )
    }
}
#[test]
fn focus_notifications_commit_then_deliver_leave_before_enter_and_allow_redirect() {
    let mut r = Runtime::new();
    let model = r.update(|cx| {
        cx.new(|_| FocusNotifications {
            events: vec![],
            show: true,
            disabled: false,
            redirect: false,
            handle: FocusHandle::new(),
        })
    });
    let mut ui = Ui::new(&mut r, model.clone()).unwrap();
    prepare(&mut r, &mut ui);
    ui.focus_next(false);
    // Custom-host focus APIs queue until preparation; there is no model lease.
    assert!(r.update(|cx| model.read(cx).events.is_empty()));
    prepare(&mut r, &mut ui);
    assert_eq!(
        r.update(|cx| model.read(cx).events.clone()),
        vec![("group", true, true), ("first", true, true)]
    );
    r.update(|cx| {
        model.update(cx, |s, _| {
            s.events.clear();
            s.show = false;
        })
    });
    prepare(&mut r, &mut ui);
    assert_eq!(
        r.update(|cx| model.read(cx).events.clone()),
        vec![("first", false, true), ("group", false, true)]
    );
    r.update(|cx| {
        model.update(cx, |s, _| {
            s.events.clear();
            s.show = true;
            s.redirect = true;
        })
    });
    prepare(&mut r, &mut ui);
    ui.focus(keyed(&ui, "first"));
    prepare(&mut r, &mut ui);
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "second")));
    assert_eq!(
        r.update(|cx| model.read(cx).events.clone()),
        vec![
            ("group", true, true),
            ("first", true, true),
            ("first", false, true),
            ("second", true, true)
        ]
    );
    r.update(|cx| model.update(cx, |s, _| s.events.clear()));
    prepare(&mut r, &mut ui);
    ui.focus(keyed(&ui, "second"));
    prepare(&mut r, &mut ui);
    assert!(r.update(|cx| model.read(cx).events.is_empty()));
}

#[test]
fn removed_component_focus_listeners_are_weak_and_other_windows_keep_focus() {
    use std::{cell::RefCell, rc::Rc};
    struct Child(Rc<RefCell<Vec<bool>>>);
    impl View for Child {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            button("child").key("child").on_focus_change(
                cx.listener(|s, e: &FocusEvent, _| s.0.borrow_mut().push(e.focused)),
            )
        }
    }
    struct Parent {
        child: Entity<Child>,
        show: bool,
    }
    impl View for Parent {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            let root = column();
            if self.show {
                root.child(self.child.clone())
            } else {
                root
            }
        }
    }
    let mut r = Runtime::new();
    let seen = Rc::new(RefCell::new(vec![]));
    let child = r.update(|cx| cx.new(|_| Child(seen.clone())));
    let parent = r.update(|cx| {
        cx.new(|_| Parent {
            child: child.clone(),
            show: true,
        })
    });
    let mut a = Ui::new(&mut r, parent.clone()).unwrap();
    let mut b = Ui::new(&mut r, parent.clone()).unwrap();
    prepare(&mut r, &mut a);
    prepare(&mut r, &mut b);
    a.focus_next(false);
    prepare(&mut r, &mut a);
    assert_eq!(seen.borrow().as_slice(), [true]);
    assert!(b.focused_element().is_none());
    b.focus_next(false);
    prepare(&mut r, &mut b);
    let b_focus = b.focused_element();
    drop(a);
    assert_eq!(b.focused_element(), b_focus);
    r.update(|cx| parent.update(cx, |s, _| s.show = false));
    prepare(&mut r, &mut b);
    assert_eq!(seen.borrow().as_slice(), [true, true]);
    assert!(b.focused_element().is_none());
    assert!(r.update(|cx| child.try_read(cx).is_ok()));
}
#[test]
fn tab_headers_only_border_their_indicator_side() {
    let (_, _, ui) = setup(TabContentPolicy::KeepMounted);
    for name in ["Doc 0", "Doc 1"] {
        let info = ui.element(header(&ui, name)).unwrap();
        assert_eq!(info.border, [0., 0., 0., 2.], "{name}");
    }
}
#[test]
fn close_marks_are_smaller_than_icons_and_muted_until_their_tab_is_selected() {
    let (mut r, _, mut ui) = setup(TabContentPolicy::KeepMounted);
    for (theme, side) in [(Theme::dark(), 12.), (Theme::dark().compact(), 10.)] {
        ui.set_theme(theme.clone()).unwrap();
        prepare(&mut r, &mut ui);
        let c = theme.palette();
        let closes: Vec<_> = ui
            .elements()
            .filter(|e| e.key == Some(&Key::from("close")))
            .map(|e| e.id)
            .collect();
        assert_eq!(closes.len(), 3);
        for (index, close) in closes.into_iter().enumerate() {
            let button = ui.element(close).unwrap();
            assert!(button.bounds.width >= 20. && button.bounds.height >= 20.);
            let mark = ui.elements().find(|e| e.parent == Some(close)).unwrap().id;
            let mark = ui.element(mark).unwrap();
            let content = mark.content_bounds;
            assert_eq!([content.width, content.height], [side; 2]);
            // Doc 0 is selected.
            let color = if index == 0 { c.text } else { c.text_muted };
            assert_eq!(mark.color, color, "tab {index}");
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Eligibility {
    Normal,
    Disabled,
    Inert,
    Hidden,
}
/// Opens fields from the same listener that requests their focus.
struct Late {
    field: FocusHandle,
    other: FocusHandle,
    open: bool,
    opens: bool,
    other_open: bool,
    modal: bool,
    dialog: Option<Entity<LateDialog>>,
    eligibility: Eligibility,
    duplicate: bool,
}
/// Closes itself while it requests focus outside.
struct LateDialog {
    page: WeakEntity<Late>,
    target: FocusHandle,
}
impl View for LateDialog {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        modal(button("Edit").key("edit").on_click(cx.listener(|s, _, cx| {
            s.target.focus(cx).unwrap();
            s.page
                .update(cx, |page, _| {
                    page.dialog = None;
                    page.open = true;
                })
                .unwrap();
        })))
        .key("dialog")
    }
}
impl View for Late {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let mut root = column()
            .child(button("Outside").key("outside"))
            .child(button("Open").key("open").on_click(cx.listener(|s, _, cx| {
                s.open = s.opens;
                s.field.focus(cx).unwrap();
            })))
            .child(
                button("Press")
                    .key("press")
                    .on_pointer_down(cx.listener(|s, _, cx| {
                        s.open = true;
                        s.field.focus(cx).unwrap();
                    })),
            )
            .child(
                button("Other first")
                    .key("other-first")
                    .on_click(cx.listener(|s, _, cx| {
                        s.open = true;
                        s.other_open = true;
                        s.other.focus(cx).unwrap();
                        s.field.focus(cx).unwrap();
                    })),
            )
            .child(
                button("Field first")
                    .key("field-first")
                    .on_click(cx.listener(|s, _, cx| {
                        s.open = true;
                        s.field.focus(cx).unwrap();
                        s.other.focus(cx).unwrap();
                    })),
            )
            .child(button("Blur").key("blur").on_click(cx.listener(|s, _, cx| {
                s.open = true;
                s.field.focus(cx).unwrap();
                s.field.blur(cx).unwrap();
            })));
        if self.other_open {
            root = root.child(text_input("").key("other").focus_handle(self.other.clone()));
        }
        if self.open {
            let mut field = text_input("")
                .key("field")
                .disabled(self.eligibility == Eligibility::Disabled)
                .focus_handle(self.field.clone());
            if self.eligibility == Eligibility::Hidden {
                field = field.layout(|s| s.display = taffy::Display::None);
            }
            let field = column()
                .key("fields")
                .inert(self.eligibility == Eligibility::Inert)
                .child(button("First").key("first"))
                .child(field);
            root = if self.modal {
                root.child(modal(field).key("modal"))
            } else {
                root.child(field)
            };
        }
        if self.duplicate {
            root = root.child(column().focus_handle(self.field.clone()));
        }
        root.children(self.dialog.clone())
    }
}
fn late() -> (Runtime, Entity<Late>, Ui) {
    let mut r = Runtime::new();
    let e = r.update(|cx| {
        cx.new(|_| Late {
            field: FocusHandle::new(),
            other: FocusHandle::new(),
            open: false,
            opens: true,
            other_open: false,
            modal: false,
            dialog: None,
            eligibility: Eligibility::Normal,
            duplicate: false,
        })
    });
    let mut ui = Ui::new(&mut r, e.clone()).unwrap();
    prepare(&mut r, &mut ui);
    (r, e, ui)
}
/// Runs a button's listener and leaves its request for the next preparation.
fn click(r: &mut Runtime, ui: &mut Ui, key: &str) {
    let id = keyed(ui, key);
    ui.semantic_action(r, SemanticAction::Activate(id), &mut Measure)
        .unwrap();
    assert!(ui.needs_prepare(r).unwrap());
}
#[test]
fn focus_reaches_an_element_mounted_by_the_same_change_in_the_source_window() {
    let (mut r, e, mut a) = late();
    let mut b = Ui::new(&mut r, e.clone()).unwrap();
    prepare(&mut r, &mut b);
    click(&mut r, &mut a, "open");
    // The other window prepares first and leaves the request alone.
    prepare(&mut r, &mut b);
    assert_eq!(b.focused_element(), None);
    prepare(&mut r, &mut a);
    assert_eq!(a.focused_element(), Some(keyed(&a, "field")));
    // The handle is bound in both windows now, and still follows the source.
    b.focus(keyed(&b, "outside"));
    a.focus(keyed(&a, "outside"));
    click(&mut r, &mut b, "open");
    prepare(&mut r, &mut a);
    prepare(&mut r, &mut b);
    assert_eq!(a.focused_element(), Some(keyed(&a, "outside")));
    assert_eq!(b.focused_element(), Some(keyed(&b, "field")));
}
#[test]
fn focus_request_ends_when_its_element_does_not_appear() {
    let (mut r, e, mut ui) = late();
    r.update(|cx| e.update(cx, |s, _| s.opens = false));
    prepare(&mut r, &mut ui);
    ui.focus(keyed(&ui, "outside"));
    click(&mut r, &mut ui, "open");
    prepare(&mut r, &mut ui);
    assert!(!ui.needs_prepare(&r).unwrap());
    r.update(|cx| e.update(cx, |s, _| s.open = true));
    prepare(&mut r, &mut ui);
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "outside")));
}
#[test]
fn focus_request_survives_a_failed_preparation() {
    let (mut r, e, mut ui) = late();
    click(&mut r, &mut ui, "open");
    r.update(|cx| e.update(cx, |s, _| s.duplicate = true));
    assert!(matches!(
        ui.prepare(&mut r, [640., 400.], &mut Measure),
        Err(UiError::DuplicateFocusHandle)
    ));
    r.update(|cx| e.update(cx, |s, _| s.duplicate = false));
    prepare(&mut r, &mut ui);
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "field")));
}
#[test]
fn focus_request_ends_when_its_element_mounts_disabled_inert_or_hidden() {
    for eligibility in [
        Eligibility::Disabled,
        Eligibility::Inert,
        Eligibility::Hidden,
    ] {
        let (mut r, e, mut ui) = late();
        r.update(|cx| e.update(cx, |s, _| s.eligibility = eligibility));
        prepare(&mut r, &mut ui);
        ui.focus(keyed(&ui, "outside"));
        click(&mut r, &mut ui, "open");
        prepare(&mut r, &mut ui);
        r.update(|cx| e.update(cx, |s, _| s.eligibility = Eligibility::Normal));
        prepare(&mut r, &mut ui);
        assert_eq!(ui.focused_element(), Some(keyed(&ui, "outside")));
    }
}
#[test]
fn later_user_focus_ends_a_request_but_the_requesting_press_does_not() {
    let (mut r, _, mut ui) = late();
    let center = |ui: &Ui, key: &str| {
        let b = ui.element(keyed(ui, key)).unwrap().bounds;
        [b.x + b.width / 2., b.y + b.height / 2.]
    };
    let down = |position| PointerEvent::Down {
        position,
        button: PointerButton::Primary,
        modifiers: Modifiers::default(),
    };
    for by_pointer in [false, true] {
        click(&mut r, &mut ui, "open");
        let outside = keyed(&ui, "outside");
        if by_pointer {
            ui.focus(keyed(&ui, "press"));
            click(&mut r, &mut ui, "open");
            let point = center(&ui, "outside");
            ui.pointer(&mut r, down(point)).unwrap();
        } else {
            ui.focus(outside);
        }
        prepare(&mut r, &mut ui);
        assert_eq!(ui.focused_element(), Some(outside));
    }
    // The press focuses its button after the listener makes the request.
    let point = center(&ui, "press");
    ui.pointer(&mut r, down(point)).unwrap();
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "press")));
    prepare(&mut r, &mut ui);
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "field")));
}
#[test]
fn newest_focus_request_wins() {
    let (mut r, _, mut ui) = late();
    click(&mut r, &mut ui, "other-first");
    prepare(&mut r, &mut ui);
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "field")));
    click(&mut r, &mut ui, "field-first");
    prepare(&mut r, &mut ui);
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "other")));
    // A newer request whose element is missing also replaces the older one.
    let (mut r, _, mut ui) = late();
    ui.focus(keyed(&ui, "outside"));
    click(&mut r, &mut ui, "field-first");
    prepare(&mut r, &mut ui);
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "outside")));
    let (mut r, _, mut ui) = late();
    ui.focus(keyed(&ui, "outside"));
    click(&mut r, &mut ui, "blur");
    prepare(&mut r, &mut ui);
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "outside")));
}
#[test]
fn focus_request_overrides_modal_autofocus_and_outlives_its_closing_source() {
    let (mut r, e, mut ui) = late();
    r.update(|cx| e.update(cx, |s, _| s.modal = true));
    prepare(&mut r, &mut ui);
    ui.focus(keyed(&ui, "outside"));
    click(&mut r, &mut ui, "open");
    prepare(&mut r, &mut ui);
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "field")));
    r.update(|cx| e.update(cx, |s, _| s.open = false));
    prepare(&mut r, &mut ui);
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "outside")));

    r.update(|cx| {
        let target = e.read(cx).field.clone();
        let dialog = cx.new(|_| LateDialog {
            page: e.downgrade(),
            target,
        });
        e.update(cx, |s, _| {
            s.modal = false;
            s.dialog = Some(dialog);
        });
    });
    prepare(&mut r, &mut ui);
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "edit")));
    click(&mut r, &mut ui, "edit");
    prepare(&mut r, &mut ui);
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "field")));
}
#[test]
fn focus_bound_works_without_a_source_window_and_needs_a_single_binding() {
    struct Field(FocusHandle);
    impl View for Field {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            button("Field").focus_handle(self.0.clone())
        }
    }
    let handle = FocusHandle::new();
    let mut r = Runtime::new();
    let e = r.update(|cx| cx.new(|_| Field(handle.clone())));
    assert!(!r.update(|cx| handle.focus_bound(cx)));
    let mut ui = Ui::new(&mut r, e.clone()).unwrap();
    ui.prepare(&mut r, [200., 100.], &mut Measure).unwrap();
    r.update(|cx| {
        assert_eq!(handle.focus(cx), Err(FocusError::NoPlacement));
        assert!(handle.focus_bound(cx));
    });
    ui.prepare(&mut r, [200., 100.], &mut Measure).unwrap();
    assert!(ui.focused_element().is_some());
    let mut other = Ui::new(&mut r, e).unwrap();
    other.prepare(&mut r, [200., 100.], &mut Measure).unwrap();
    assert!(!r.update(|cx| handle.focus_bound(cx)));
    drop(other);
    assert!(r.update(|cx| handle.focus_bound(cx)));
}
