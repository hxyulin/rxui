use super::*;

fn middle(b: Bounds) -> [f32; 2] {
    [b.x + b.width * 0.5, b.y + b.height * 0.5]
}
fn group_bounds(ui: &Ui, id: DockNodeId) -> Bounds {
    ui.elements()
        .find(|e| e.key == Some(&id.key()))
        .unwrap()
        .bounds
}
fn viewport(ui: &Ui) -> ElementInfo<'_> {
    (ui.elements())
        .find(|e| e.key == Some(&key("viewport")))
        .unwrap()
}
fn body(ui: &Ui, name: &str) -> Bounds {
    let id = ui
        .semantics()
        .find(|n| n.id == header(ui, name))
        .unwrap()
        .controls
        .unwrap();
    ui.element(id).unwrap().bounds
}
fn start(r: &mut Runtime, ui: &mut Ui, name: &str) {
    let point = middle(ui.element(header(ui, name)).unwrap().bounds);
    assert!(ui.pointer(r, PointerEvent::Pressed(point)).unwrap());
    assert!(ui.dock_drag().is_none());
    assert!(ui.captured_pointer().is_some());
}
fn move_to(r: &mut Runtime, ui: &mut Ui, point: [f32; 2]) -> DockDropPreview {
    assert!(ui.pointer(r, PointerEvent::Moved(point)).unwrap());
    ui.dock_drag().unwrap().preview.unwrap()
}
fn escape(r: &mut Runtime, ui: &mut Ui) {
    ui.key(
        r,
        KeyEvent {
            key: KeyboardKey::Escape,
            physical_key: Default::default(),
            modifiers: Modifiers::default(),
            pressed: true,
            repeat: false,
        },
    )
    .unwrap();
}
fn drops(r: &mut Runtime, e: &Entity<Workspace>) -> Vec<DockEvent> {
    r.update(|cx| {
        e.read(cx)
            .events
            .iter()
            .filter(|e| matches!(e, DockEvent::Drop { .. }))
            .cloned()
            .collect()
    })
}
#[test]
fn a_small_motion_remains_a_click_and_close_buttons_never_begin_a_drag() {
    let (mut r, e, mut ui, main, _) = setup();
    let point = middle(ui.element(header(&ui, "preview")).unwrap().bounds);
    start(&mut r, &mut ui, "preview");
    ui.pointer(&mut r, PointerEvent::Moved([point[0] + 2., point[1]]))
        .unwrap();
    assert!(ui.dock_drag().is_none());
    ui.pointer(&mut r, PointerEvent::Released([point[0] + 2., point[1]]))
        .unwrap();
    prepare(&mut r, &mut ui);
    assert!(ui.captured_pointer().is_none());
    assert!(drops(&mut r, &e).is_empty());
    assert_eq!(
        r.update(|cx| e
            .read(cx)
            .tree
            .node(main)
            .unwrap()
            .tabs()
            .unwrap()
            .selected()
            .cloned()),
        Some(key("preview"))
    );
    let close = ui
        .semantics()
        .find(|n| n.label == Some("Close String(\"preview\")"))
        .unwrap()
        .id;
    let point = middle(ui.element(close).unwrap().bounds);
    ui.pointer(&mut r, PointerEvent::Pressed(point)).unwrap();
    assert!(ui.captured_pointer().is_none());
    ui.pointer(&mut r, PointerEvent::Moved([point[0], point[1] + 150.]))
        .unwrap();
    assert!(ui.dock_drag().is_none());
    ui.pointer(&mut r, PointerEvent::Released([point[0], point[1] + 150.]))
        .unwrap();
    assert!(r.update(|cx| e.read(cx).tree.group_for(&key("preview")).is_some()));
}
#[test]
fn header_reorder_is_a_single_controlled_drop_without_model_updates_during_motion() {
    let (mut r, e, mut ui, main, _) = setup();
    let editor_id = field(&ui, "editor");
    ui.focus(editor_id);
    ui.text_input(&mut r, TextInputEvent::SelectAll, &mut Measure)
        .unwrap();
    let selection = ui.element(editor_id).unwrap().editing.unwrap().selection;
    let before = r.update(|cx| e.read(cx).tree.clone());
    let revision = r.revision(&e).unwrap();
    let evaluations = ui.stats().component_evaluations;
    let b = ui.element(header(&ui, "editor")).unwrap().bounds;
    let point = [b.x + 1., b.y + b.height * 0.5];
    start(&mut r, &mut ui, "preview");
    for _ in 0..16 {
        let preview = move_to(&mut r, &mut ui, point);
        assert!(preview.insertion);
        assert_eq!(
            preview.target,
            DockDropTarget::Tab {
                group: main,
                index: 0
            }
        );
        prepare(&mut r, &mut ui);
    }
    assert_eq!(r.revision(&e).unwrap(), revision);
    assert_eq!(ui.stats().component_evaluations, evaluations);
    assert_eq!(r.update(|cx| e.read(cx).tree.clone()), before);
    assert!(drops(&mut r, &e).is_empty());
    ui.pointer(&mut r, PointerEvent::Released(point)).unwrap();
    prepare(&mut r, &mut ui);
    assert_eq!(drops(&mut r, &e).len(), 1);
    assert!(ui.dock_drag().is_none());
    assert!(ui.captured_pointer().is_none());
    assert_eq!(
        r.update(|cx| e
            .read(cx)
            .tree
            .node(main)
            .unwrap()
            .tabs()
            .unwrap()
            .panels()
            .to_vec()),
        vec![key("preview"), key("editor")]
    );
    assert!(ui.contains_element(editor_id));
    r.update(|cx| {
        e.update(cx, |s, _| {
            s.tree.select(main, &key("editor")).unwrap();
        })
    });
    prepare(&mut r, &mut ui);
    assert_eq!(field(&ui, "editor"), editor_id);
    assert_eq!(
        ui.element(editor_id).unwrap().editing.unwrap().selection,
        selection
    );
    // Drop the first tab after the last header: the post-removal index is one.
    let b = ui.element(header(&ui, "editor")).unwrap().bounds;
    let point = [b.x + b.width - 1., b.y + b.height * 0.5];
    start(&mut r, &mut ui, "preview");
    assert_eq!(
        move_to(&mut r, &mut ui, point).target,
        DockDropTarget::Tab {
            group: main,
            index: 1
        }
    );
    ui.pointer(&mut r, PointerEvent::Released(point)).unwrap();
    prepare(&mut r, &mut ui);
    assert_eq!(
        r.update(|cx| e
            .read(cx)
            .tree
            .node(main)
            .unwrap()
            .tabs()
            .unwrap()
            .panels()
            .to_vec()),
        vec![key("editor"), key("preview")]
    );
}
#[test]
fn center_drop_merges_and_rejecting_it_preserves_the_model() {
    for accept in [false, true] {
        let (mut r, e, mut ui, main, output) = setup();
        r.update(|cx| e.update(cx, |s, _| s.accept = accept));
        prepare(&mut r, &mut ui);
        let before = r.update(|cx| e.read(cx).tree.clone());
        let point = middle(body(&ui, "output"));
        let old = field(&ui, "editor");
        start(&mut r, &mut ui, "editor");
        let preview = move_to(&mut r, &mut ui, point);
        assert_eq!(
            preview.target,
            DockDropTarget::Tab {
                group: output,
                index: 1
            }
        );
        assert!(!preview.insertion);
        ui.pointer(&mut r, PointerEvent::Released(point)).unwrap();
        prepare(&mut r, &mut ui);
        assert_eq!(drops(&mut r, &e).len(), 1);
        if accept {
            assert_eq!(
                r.update(|cx| e.read(cx).tree.group_for(&key("editor"))),
                Some(output)
            );
            assert_eq!(
                r.update(|cx| e
                    .read(cx)
                    .tree
                    .node(main)
                    .unwrap()
                    .tabs()
                    .unwrap()
                    .selected()
                    .cloned()),
                Some(key("preview"))
            );
            assert_ne!(field(&ui, "editor"), old);
            assert_eq!(ui.focused_element(), Some(header(&ui, "editor")));
        } else {
            assert_eq!(r.update(|cx| e.read(cx).tree.clone()), before);
            assert_eq!(field(&ui, "editor"), old);
        }
    }
}
#[test]
fn all_edges_preview_half_panes_and_apply_checked_split_proposals() {
    for side in [
        DockSide::Left,
        DockSide::Right,
        DockSide::Top,
        DockSide::Bottom,
    ] {
        let (mut r, e, mut ui, main, _) = setup();
        let b = body(&ui, "editor");
        let pane = group_bounds(&ui, main);
        let point = match side {
            DockSide::Left => [b.x + 2., b.y + b.height * 0.5],
            DockSide::Right => [b.x + b.width - 2., b.y + b.height * 0.5],
            DockSide::Top => [b.x + b.width * 0.5, b.y + 2.],
            DockSide::Bottom => [b.x + b.width * 0.5, b.y + b.height - 2.],
        };
        start(&mut r, &mut ui, "preview");
        let preview = move_to(&mut r, &mut ui, point);
        assert_eq!(
            preview.target,
            DockDropTarget::Split {
                group: main,
                side,
                position: SplitPosition::Fraction(0.5)
            }
        );
        let extent = if matches!(side, DockSide::Left | DockSide::Right) {
            preview.bounds.width
        } else {
            preview.bounds.height
        };
        let expected = if matches!(side, DockSide::Left | DockSide::Right) {
            pane.width
        } else {
            pane.height
        };
        assert!((extent - (expected - 8.) * 0.5).abs() < 0.1);
        ui.pointer(&mut r, PointerEvent::Released(point)).unwrap();
        prepare(&mut r, &mut ui);
        assert_ne!(
            r.update(|cx| e.read(cx).tree.group_for(&key("preview"))),
            Some(main)
        );
        invariant(&r.update(|cx| e.read(cx).tree.clone()));
    }
}
#[test]
fn cancellation_outside_noop_and_unavailable_edges_never_commit() {
    for mode in 0..4 {
        let (mut r, e, mut ui, _, _) = setup();
        let before = r.update(|cx| e.read(cx).tree.clone());
        start(&mut r, &mut ui, "preview");
        let point = middle(body(&ui, "output"));
        move_to(&mut r, &mut ui, point);
        match mode {
            0 => assert!(
                ui.key(
                    &mut r,
                    KeyEvent {
                        physical_key: Default::default(),
                        key: KeyboardKey::Escape,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::default()
                    }
                )
                .unwrap()
                .changed
            ),
            1 => {
                ui.pointer(&mut r, PointerEvent::Cancelled).unwrap();
            }
            2 => {
                ui.pointer(&mut r, PointerEvent::Moved([900., 700.]))
                    .unwrap();
                assert!(ui.dock_drag().unwrap().preview.is_none());
                ui.pointer(&mut r, PointerEvent::Released([900., 700.]))
                    .unwrap();
            }
            _ => {
                ui.pointer(&mut r, PointerEvent::Left).unwrap();
                assert!(ui.dock_drag().unwrap().preview.is_none());
                ui.pointer(&mut r, PointerEvent::Cancelled).unwrap();
            }
        }
        assert!(ui.dock_drag().is_none());
        assert!(ui.captured_pointer().is_none());
        assert!(drops(&mut r, &e).is_empty());
        assert_eq!(r.update(|cx| e.read(cx).tree.clone()), before);
    }
    let (mut r, e, mut ui, _, _) = setup();
    start(&mut r, &mut ui, "output");
    let b = body(&ui, "output");
    let point = [b.x + 2., b.y + b.height * 0.5];
    ui.pointer(&mut r, PointerEvent::Moved(point)).unwrap();
    assert!(ui.dock_drag().unwrap().preview.is_none());
    ui.pointer(&mut r, PointerEvent::Released(point)).unwrap();
    assert!(drops(&mut r, &e).is_empty());
    r.update(|cx| e.update(cx, |s, _| s.minimum = [120., 200.]));
    prepare(&mut r, &mut ui);
    start(&mut r, &mut ui, "preview");
    let b = body(&ui, "editor");
    let point = [b.x + b.width * 0.5, b.y + 2.];
    ui.pointer(&mut r, PointerEvent::Moved(point)).unwrap();
    assert!(ui.dock_drag().unwrap().preview.is_none());
    ui.pointer(&mut r, PointerEvent::Released(point)).unwrap();
    assert!(drops(&mut r, &e).is_empty());
}
#[test]
fn release_rechecks_geometry_and_removed_sources_cancel_without_stale_drop() {
    let (mut r, e, mut ui, main, output) = setup();
    start(&mut r, &mut ui, "preview");
    let point = middle(body(&ui, "output"));
    move_to(&mut r, &mut ui, point);
    let final_point = middle(body(&ui, "files"));
    ui.pointer(&mut r, PointerEvent::Released(final_point))
        .unwrap();
    let files = r.update(|cx| e.read(cx).tree.group_for(&key("files")).unwrap());
    assert!(
        matches!(drops(&mut r,&e).last(),Some(DockEvent::Drop {source,target:DockDropTarget::Tab {group,..},..}) if *source==main && *group==files && *group!=output)
    );
    prepare(&mut r, &mut ui);
    start(&mut r, &mut ui, "preview");
    ui.pointer(&mut r, PointerEvent::Moved(middle(body(&ui, "output"))))
        .unwrap();
    r.update(|cx| {
        e.update(cx, |s, _| {
            s.tree.remove(&key("preview"));
        })
    });
    prepare(&mut r, &mut ui);
    assert!(ui.dock_drag().is_none());
    assert!(ui.captured_pointer().is_none());
    ui.pointer(&mut r, PointerEvent::Released(final_point))
        .unwrap();
    assert_eq!(drops(&mut r, &e).len(), 1);
}
#[test]
fn active_drag_is_window_local_and_deferred_drop_checks_original_membership() {
    let (mut r, e, mut a, main, output) = setup();
    let mut b = Ui::new(&mut r, e.clone()).unwrap();
    prepare(&mut r, &mut b);
    r.update(|cx| e.update(cx, |s, _| s.accept = false));
    prepare(&mut r, &mut a);
    prepare(&mut r, &mut b);
    start(&mut r, &mut a, "preview");
    let point = middle(body(&a, "output"));
    move_to(&mut r, &mut a, point);
    assert!(b.dock_drag().is_none());
    assert!(b.captured_pointer().is_none());
    a.pointer(&mut r, PointerEvent::Released(point)).unwrap();
    let proposal = drops(&mut r, &e).pop().unwrap();
    r.update(|cx| {
        e.update(cx, |s, _| {
            s.tree.move_panel(&key("preview"), output, 0).unwrap();
        })
    });
    assert_eq!(
        r.update(|cx| e.update(cx, |s, _| s.tree.apply(&proposal))),
        Err(DockError::PanelNotFound)
    );
    assert!(r.update(|cx| e.read(cx).tree.node(main).is_some()));
}

struct Policy {
    tree: DockTree,
    events: Vec<DockEvent>,
    listen: bool,
    draggable: bool,
    threshold: f32,
    prevent: usize,
    block: bool,
    two: bool,
}
fn policy_panel(key: &Key) -> DockPanel {
    let content = if key == &Key::from("outer") {
        tabs()
            .selected("inner 1")
            .tab(tab("inner 1", "Inner 1", label("Nested content")))
            .tab(tab("inner 2", "Inner 2", label("Second nested content")))
            .into_element()
    } else {
        label("Other panel").into_element()
    };
    dock_panel(format!("{key:?}"), content)
}
impl View for Policy {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let mut first = dock(&self.tree, policy_panel)
            .min_pane_size(40., 40.)
            .draggable(self.draggable)
            .drag_threshold(self.threshold);
        if self.listen {
            first = first.on_event(cx.listener(|s, e: &DockEvent, _| s.events.push(e.clone())));
        }
        let first = first
            .into_element()
            .on_pointer_down_capture(cx.listener(|s, e: &PointerInput, _| {
                if s.prevent == 1 {
                    e.prevent_default();
                }
            }))
            .on_pointer_move_capture(cx.listener(|s, e: &PointerInput, _| {
                if s.prevent == 2 {
                    e.prevent_default();
                }
            }));
        if self.two {
            let second = dock(&self.tree, policy_panel)
                .size(300., 400.)
                .min_pane_size(40., 40.)
                .on_event(cx.listener(|s, e: &DockEvent, _| s.events.push(e.clone())));
            row()
                .size(600., 400.)
                .child(first.size(300., 400.).key("left"))
                .child(second.key("right"))
        } else {
            let mut root = stack().size(600., 400.).child(first.key("dock"));
            if self.block {
                root = root.child(
                    stack()
                        .key("blocker")
                        .absolute()
                        .left(0.)
                        .top(60.)
                        .size(600., 340.)
                        .pointer_events(PointerEvents::Block),
                );
            }
            root
        }
    }
}
fn policy_setup(
    listen: bool,
    draggable: bool,
    prevent: usize,
    two: bool,
) -> (Runtime, Entity<Policy>, Ui) {
    let mut r = Runtime::new();
    let e = r.update(|cx| {
        cx.new(|_| Policy {
            tree: DockTree::from_panels(["outer", "other"]).unwrap(),
            events: Vec::new(),
            listen,
            draggable,
            threshold: 6.,
            prevent,
            block: false,
            two,
        })
    });
    let mut ui = Ui::new(&mut r, e.clone()).unwrap();
    ui.prepare(&mut r, [600., 400.], &mut Measure).unwrap();
    (r, e, ui)
}
fn policy_header(ui: &Ui) -> ElementId {
    ui.semantics()
        .find(|n| n.role == SemanticRole::Tab && n.label == Some("String(\"outer\")"))
        .unwrap()
        .id
}
#[test]
fn disabled_unhandled_or_prevented_gestures_and_nested_tabs_do_not_start_dock_drags() {
    for (listen, draggable, prevent) in [(true, false, 0), (false, true, 0), (true, true, 1)] {
        let (mut r, e, mut ui) = policy_setup(listen, draggable, prevent, false);
        let point = middle(ui.element(policy_header(&ui)).unwrap().bounds);
        ui.pointer(&mut r, PointerEvent::Pressed(point)).unwrap();
        assert!(ui.captured_pointer().is_none());
        ui.pointer(&mut r, PointerEvent::Moved([2., 200.])).unwrap();
        assert!(ui.dock_drag().is_none());
        assert!(r.update(|cx| e.read(cx).events.is_empty()));
    }
    let (mut r, e, mut ui) = policy_setup(true, true, 0, false);
    let nested = ui
        .semantics()
        .find(|n| n.label == Some("Inner 1") && n.role == SemanticRole::Tab)
        .unwrap()
        .id;
    let point = middle(ui.element(nested).unwrap().bounds);
    ui.pointer(&mut r, PointerEvent::Pressed(point)).unwrap();
    ui.pointer(&mut r, PointerEvent::Moved([2., 200.])).unwrap();
    assert!(ui.captured_pointer().is_none());
    assert!(ui.dock_drag().is_none());
    assert!(r.update(|cx| e.read(cx).events.is_empty()));
    r.update(|cx| e.update(cx, |s, _| s.prevent = 2));
    ui.prepare(&mut r, [600., 400.], &mut Measure).unwrap();
    let point = middle(ui.element(policy_header(&ui)).unwrap().bounds);
    ui.pointer(&mut r, PointerEvent::Pressed(point)).unwrap();
    assert!(ui.captured_pointer().is_some());
    ui.pointer(&mut r, PointerEvent::Moved([2., 200.])).unwrap();
    assert!(ui.dock_drag().is_none());
    assert!(ui.captured_pointer().is_none());
}
#[test]
fn blockers_scope_boundaries_and_disabling_an_active_drag_clear_feedback() {
    let (mut r, e, mut ui) = policy_setup(true, true, 0, false);
    let point = middle(ui.element(policy_header(&ui)).unwrap().bounds);
    ui.pointer(&mut r, PointerEvent::Pressed(point)).unwrap();
    ui.pointer(&mut r, PointerEvent::Moved([2., 200.])).unwrap();
    assert!(ui.dock_drag().unwrap().preview.is_some());
    r.update(|cx| e.update(cx, |s, _| s.block = true));
    ui.prepare(&mut r, [600., 400.], &mut Measure).unwrap();
    assert!(ui.dock_drag().unwrap().preview.is_none());
    ui.pointer(&mut r, PointerEvent::Released([2., 200.]))
        .unwrap();
    assert!(r.update(|cx| e.read(cx).events.is_empty()));
    r.update(|cx| e.update(cx, |s, _| s.block = false));
    ui.prepare(&mut r, [600., 400.], &mut Measure).unwrap();
    let point = middle(ui.element(policy_header(&ui)).unwrap().bounds);
    ui.pointer(&mut r, PointerEvent::Pressed(point)).unwrap();
    ui.pointer(&mut r, PointerEvent::Moved([2., 200.])).unwrap();
    r.update(|cx| e.update(cx, |s, _| s.draggable = false));
    ui.prepare(&mut r, [600., 400.], &mut Measure).unwrap();
    assert!(ui.dock_drag().is_none());
    assert!(ui.captured_pointer().is_none());
    let (mut r, e, mut ui) = policy_setup(true, true, 0, true);
    let point = middle(ui.element(policy_header(&ui)).unwrap().bounds);
    ui.pointer(&mut r, PointerEvent::Pressed(point)).unwrap();
    ui.pointer(&mut r, PointerEvent::Moved([450., 220.]))
        .unwrap();
    assert!(ui.dock_drag().unwrap().preview.is_none());
    ui.pointer(&mut r, PointerEvent::Released([450., 220.]))
        .unwrap();
    assert!(r.update(|cx| e.read(cx).events.is_empty()));
}
#[test]
fn invalid_drag_threshold_is_diagnosed_and_corrected_without_losing_the_tree() {
    let (mut r, e, mut ui) = policy_setup(true, true, 0, false);
    for threshold in [f32::NAN, -1.] {
        r.update(|cx| e.update(cx, |s, _| s.threshold = threshold));
        assert!(matches!(
            ui.prepare(&mut r, [600., 400.], &mut Measure),
            Err(UiError::InvalidDockConfiguration)
        ));
    }
    r.update(|cx| e.update(cx, |s, _| s.threshold = 0.));
    ui.prepare(&mut r, [600., 400.], &mut Measure).unwrap();
    let point = middle(ui.element(policy_header(&ui)).unwrap().bounds);
    ui.pointer(&mut r, PointerEvent::Pressed(point)).unwrap();
    ui.pointer(&mut r, PointerEvent::Moved([2., 200.])).unwrap();
    assert!(ui.dock_drag().unwrap().preview.is_some());
}

#[test]
fn failing_application_callbacks_cannot_leave_header_capture_stuck() {
    struct Foreign {
        tree: DockTree,
        listener: Listener<DockEvent>,
    }
    impl View for Foreign {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            dock(&self.tree, policy_panel)
                .size(600., 400.)
                .min_pane_size(40., 40.)
                .on_event(self.listener.clone())
        }
    }
    let mut other = Runtime::new();
    let (_owner, mount) = other.update(|cx| {
        let e = cx.new(|_| 0_u32);
        let mount = cx.mount(&e).unwrap();
        (e, mount)
    });
    let listener = other
        .evaluate(&mount, |_, cx| cx.listener(|_, _: &DockEvent, _| {}))
        .unwrap();
    let mut r = Runtime::new();
    let e = r.update(|cx| {
        cx.new(|_| Foreign {
            tree: DockTree::from_panels(["outer", "other"]).unwrap(),
            listener,
        })
    });
    let mut ui = Ui::new(&mut r, e).unwrap();
    ui.prepare(&mut r, [600., 400.], &mut Measure).unwrap();
    for active in [false, true] {
        let id = ui
            .semantics()
            .find(|n| n.role == SemanticRole::Tab && n.label == Some("String(\"outer\")"))
            .unwrap()
            .id;
        let point = middle(ui.element(id).unwrap().bounds);
        ui.pointer(&mut r, PointerEvent::Pressed(point)).unwrap();
        let release = if active { [2., 200.] } else { point };
        if active {
            ui.pointer(&mut r, PointerEvent::Moved(release)).unwrap();
            assert!(ui.dock_drag().unwrap().preview.is_some());
        }
        assert!(matches!(
            ui.pointer(&mut r, PointerEvent::Released(release)),
            Err(UiError::Access(AccessError::WrongRuntime))
        ));
        assert!(ui.dock_drag().is_none());
        assert!(ui.captured_pointer().is_none());
    }
}

#[test]
fn drop_policy_suppresses_preview_and_is_checked_again_at_release() {
    let (mut r, e, mut ui, _, output) = setup();
    let target = middle(body(&ui, "output"));
    start(&mut r, &mut ui, "preview");
    move_to(&mut r, &mut ui, target);
    r.update(|cx| e.update(cx, |s, _| s.allow_drop = false));
    prepare(&mut r, &mut ui);
    assert!(ui.dock_drag().unwrap().preview.is_none());
    ui.pointer(&mut r, PointerEvent::Released(target)).unwrap();
    assert!(drops(&mut r, &e).is_empty());
    assert_ne!(
        r.update(|cx| e.read(cx).tree.group_for(&key("preview"))),
        Some(output)
    );

    start(&mut r, &mut ui, "preview");
    ui.pointer(&mut r, PointerEvent::Moved(target)).unwrap();
    assert!(ui.dock_drag().unwrap().preview.is_none());
    ui.pointer(&mut r, PointerEvent::Released(target)).unwrap();
    assert!(drops(&mut r, &e).is_empty());
    assert!(ui.captured_pointer().is_none());
}
#[test]
fn a_dock_below_its_minimum_scrolls_and_keeps_dividers_focus_and_drops_working() {
    // Two rows of 100-unit panes and a divider need 208 units of height.
    const VIEWPORT: [f32; 2] = [400., 150.];
    let (mut r, e, mut ui, main, _) = setup();
    let small = |r: &mut Runtime, ui: &mut Ui| {
        ui.prepare(r, VIEWPORT, &mut Measure).unwrap();
    };
    let offset = |ui: &Ui| {
        let dock = viewport(ui);
        assert_eq!(dock.scroll_range, [0., 58.]);
        assert_eq!([dock.bounds.width, dock.bounds.height], VIEWPORT);
        dock.scroll_offset[1]
    };
    let visible = |b: Bounds| b.y >= 0. && b.y + b.height <= VIEWPORT[1];
    small(&mut r, &mut ui);
    assert_eq!(offset(&ui), 0.);
    // The wheel reaches the lower row.
    let strip = middle(ui.element(header(&ui, "editor")).unwrap().bounds);
    assert!(ui.scroll(strip, [0., 500.]).unwrap());
    small(&mut r, &mut ui);
    assert_eq!(offset(&ui), 58.);
    assert!(visible(body(&ui, "output")));

    // The divider in the axis with room still follows the pointer.
    let splitter = |ui: &Ui| {
        ui.semantics()
            .find(|n| n.role == SemanticRole::Splitter && n.range.is_some_and(|r| !r.read_only))
            .map(|n| ui.element(n.id).unwrap().bounds)
            .unwrap()
    };
    let before = splitter(&ui);
    let from = middle(before);
    let to = [from[0] + 40., from[1]];
    ui.pointer(&mut r, PointerEvent::Pressed(from)).unwrap();
    ui.pointer(&mut r, PointerEvent::Moved(to)).unwrap();
    small(&mut r, &mut ui);
    ui.pointer(&mut r, PointerEvent::Released(to)).unwrap();
    small(&mut r, &mut ui);
    assert!((splitter(&ui).x - before.x - 40.).abs() < 0.1);
    assert_eq!(offset(&ui), 58.);

    // Keyboard focus reveals its target in either direction.
    for name in ["editor", "output"] {
        let target = header(&ui, name);
        for _ in 0..40 {
            if ui.focused_element() == Some(target) {
                break;
            }
            ui.focus_next(false);
        }
        assert_eq!(ui.focused_element(), Some(target));
        assert!(visible(ui.element(target).unwrap().bounds), "{name}");
    }

    // A header drag can scroll to a pane, and only its visible part is a target.
    let strip = middle(ui.element(header(&ui, "files")).unwrap().bounds);
    ui.scroll(strip, [0., 500.]).unwrap();
    small(&mut r, &mut ui);
    start(&mut r, &mut ui, "files");
    let strip = middle(ui.element(header(&ui, "files")).unwrap().bounds);
    ui.pointer(&mut r, PointerEvent::Moved([strip[0] + 20., strip[1]]))
        .unwrap();
    assert!(ui.scroll(strip, [0., -500.]).unwrap());
    small(&mut r, &mut ui);
    assert_eq!(offset(&ui), 0.);
    let below = middle(body(&ui, "output"));
    assert!(below[1] > VIEWPORT[1]);
    ui.pointer(&mut r, PointerEvent::Moved(below)).unwrap();
    assert!(ui.dock_drag().unwrap().preview.is_none());
    let point = middle(body(&ui, "editor"));
    let preview = move_to(&mut r, &mut ui, point);
    assert_eq!(
        preview.target,
        DockDropTarget::Tab {
            group: main,
            index: 2
        }
    );
    ui.pointer(&mut r, PointerEvent::Released(point)).unwrap();
    small(&mut r, &mut ui);
    assert_eq!(
        r.update(|cx| e.read(cx).tree.group_for(&key("files"))),
        Some(main)
    );
    let moved = header(&ui, "files");
    assert_eq!(ui.focused_element(), Some(moved));
    assert!(visible(ui.element(moved).unwrap().bounds));

    // With enough room, the dock fills its viewport and has nothing to scroll.
    prepare(&mut r, &mut ui);
    assert_eq!(viewport(&ui).scroll_range, [0., 0.]);
}
#[test]
fn a_header_held_near_an_edge_scrolls_the_dock_and_retargets_until_the_end() {
    use std::time::Duration;
    const VIEWPORT: [f32; 2] = [800., 150.];
    let (mut r, e, mut ui, _, output) = setup();
    let mut time = 0;
    let mut frame = |r: &mut Runtime, ui: &mut Ui| {
        time += 16;
        r.begin_frame(Duration::from_millis(time));
        ui.prepare(r, VIEWPORT, &mut Measure).unwrap();
    };
    let offset = |ui: &Ui| viewport(ui).scroll_offset[1];
    frame(&mut r, &mut ui);
    let strip = middle(ui.element(header(&ui, "editor")).unwrap().bounds);
    // The held point is over the lower pane's header strip, and over the center of
    // its body once the dock has scrolled. The document there also scrolls, but its
    // content must stay still.
    start(&mut r, &mut ui, "preview");
    let held = [middle(body(&ui, "output"))[0], 125.];
    ui.pointer(&mut r, PointerEvent::Moved([held[0], 70.]))
        .unwrap();
    // Theme transitions of the pressed header end first.
    for _ in 0..30 {
        frame(&mut r, &mut ui);
    }
    assert!(!ui.is_animating(), "nothing scrolls away from the edges");
    ui.pointer(&mut r, PointerEvent::Moved(held)).unwrap();
    assert!(ui.is_animating() && r.animation_frame_requested());
    let target = |ui: &Ui| ui.dock_drag().unwrap().preview.unwrap();
    assert!(target(&ui).insertion);
    for _ in 0..4 {
        frame(&mut r, &mut ui);
    }
    assert!((1. ..58.).contains(&offset(&ui)), "{}", offset(&ui));
    for _ in 0..30 {
        frame(&mut r, &mut ui);
    }
    assert_eq!(offset(&ui), 58.);
    assert!(!ui.is_animating() && !r.animation_frame_requested());
    assert!(!target(&ui).insertion, "the target follows the content");
    assert_eq!(
        target(&ui).target,
        DockDropTarget::Tab {
            group: output,
            index: 1
        }
    );
    assert!(
        ui.elements()
            .all(|e| e.key == Some(&key("viewport")) || e.scroll_offset == [0.; 2])
    );
    // Leaving the window, and Escape, stop scrolling back up.
    let top = [held[0], 4.];
    ui.pointer(&mut r, PointerEvent::Moved(top)).unwrap();
    assert!(ui.is_animating());
    ui.pointer(&mut r, PointerEvent::Left).unwrap();
    assert!(!ui.is_animating() && !r.animation_frame_requested());
    ui.pointer(&mut r, PointerEvent::Moved(top)).unwrap();
    assert!(ui.is_animating());
    escape(&mut r, &mut ui);
    assert!(ui.dock_drag().is_none());
    assert!(!ui.is_animating() && !r.animation_frame_requested());
    frame(&mut r, &mut ui);
    assert_eq!(offset(&ui), 58.);
    // A release ends it too.
    start(&mut r, &mut ui, "output");
    ui.pointer(&mut r, PointerEvent::Moved([strip[0], 4.]))
        .unwrap();
    assert!(ui.is_animating());
    ui.pointer(&mut r, PointerEvent::Released([strip[0], 4.]))
        .unwrap();
    assert!(!ui.is_animating() && !r.animation_frame_requested());
    assert!(r.update(|cx| e.read(cx).tree.group_for(&key("output")).is_some()));
}
#[test]
fn a_header_held_near_the_end_of_an_overflowing_strip_scrolls_it() {
    use std::time::Duration;
    let mut tree = DockTree::from_panels((0..12).map(|i| format!("panel {i}"))).unwrap();
    let group = tree.root().id();
    tree.select(group, &key("panel 0")).unwrap();
    struct Strip(DockTree);
    impl View for Strip {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            dock(&self.0, |key| {
                dock_panel(format!("{key:?}"), label("Content"))
            })
            .on_event(cx.listener(|s, e: &DockEvent, _| {
                s.0.apply(e).unwrap();
            }))
        }
    }
    let mut r = Runtime::new();
    let e = r.update(|cx| cx.new(|_| Strip(tree)));
    let mut ui = Ui::new(&mut r, e.clone()).unwrap();
    let mut time = 0;
    let mut frame = |r: &mut Runtime, ui: &mut Ui| {
        time += 16;
        r.begin_frame(Duration::from_millis(time));
        ui.prepare(r, [400., 300.], &mut Measure).unwrap();
    };
    frame(&mut r, &mut ui);
    let y = middle(ui.element(header(&ui, "panel 0")).unwrap().bounds)[1];
    start(&mut r, &mut ui, "panel 0");
    ui.pointer(&mut r, PointerEvent::Moved([396., y])).unwrap();
    assert!(ui.is_animating());
    for _ in 0..400 {
        frame(&mut r, &mut ui);
    }
    assert!(!ui.is_animating(), "scrolling stops at the end");
    let strip = ui.elements().find(|e| e.scroll_range[0] > 0.).unwrap();
    assert_eq!(strip.scroll_offset, strip.scroll_range);
    assert_eq!(
        ui.dock_drag().unwrap().preview.unwrap().target,
        DockDropTarget::Tab { group, index: 11 }
    );
    ui.pointer(&mut r, PointerEvent::Released([396., y]))
        .unwrap();
    assert_eq!(
        r.update(|cx| e.read(cx).0.root().tabs().unwrap().panels().last().cloned()),
        Some(key("panel 0"))
    );
}
/// Two panes of at least 100 by 80 side by side: 208 by 80 with the divider.
struct Pair {
    tree: DockTree,
    style: ScrollbarStyle,
}
impl View for Pair {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        dock(&self.tree, |key| {
            dock_panel(format!("{key:?}"), label("Content"))
        })
        .min_pane_size(100., 80.)
        .scrollbar_style(self.style)
        .on_event(cx.listener(|s, e: &DockEvent, _| {
            s.tree.apply(e).unwrap();
        }))
    }
}
fn pair(style: ScrollbarStyle) -> (Runtime, Entity<Pair>, Ui, DockNodeId) {
    let mut tree = DockTree::from_panels(["left"]).unwrap();
    let left = tree.root().id();
    tree.split(left, DockSide::Right, "right", SplitPosition::Fraction(0.5))
        .unwrap();
    let mut r = Runtime::new();
    let e = r.update(|cx| cx.new(|_| Pair { tree, style }));
    let ui = Ui::new(&mut r, e.clone()).unwrap();
    (r, e, ui, left)
}
/// Bounds of the vertical and horizontal scrollbar, where shown.
fn bars(ui: &Ui) -> [Option<Bounds>; 2] {
    [Axis::Vertical, Axis::Horizontal].map(|axis| {
        ui.semantics()
            .find(|n| n.role == SemanticRole::Scrollbar && n.range.unwrap().axis == axis)
            .map(|n| ui.element(n.id).unwrap().bounds)
    })
}
fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds {
    Bounds {
        x,
        y,
        width,
        height,
    }
}
#[test]
fn dock_scrollbars_show_only_on_the_axes_that_overflow() {
    let (classic, overlay) = (ScrollbarStyle::Classic, ScrollbarStyle::Overlay);
    for (style, size, content, vertical, horizontal) in [
        (classic, [208., 80.], [208., 80.], None, None),
        (
            classic,
            [220., 60.],
            [208., 60.],
            Some(rect(208., 0., 12., 60.)),
            None,
        ),
        (
            classic,
            [150., 92.],
            [150., 80.],
            None,
            Some(rect(0., 80., 150., 12.)),
        ),
        // The gutter of one bar makes the other axis overflow.
        (
            classic,
            [210., 60.],
            [198., 48.],
            Some(rect(198., 0., 12., 48.)),
            Some(rect(0., 48., 198., 12.)),
        ),
        (
            classic,
            [150., 85.],
            [138., 73.],
            Some(rect(138., 0., 12., 73.)),
            Some(rect(0., 73., 138., 12.)),
        ),
        (overlay, [208., 80.], [208., 80.], None, None),
        (
            overlay,
            [210., 60.],
            [210., 60.],
            Some(rect(202., 0., 8., 60.)),
            None,
        ),
        (
            overlay,
            [150., 60.],
            [150., 60.],
            Some(rect(142., 0., 8., 60.)),
            Some(rect(0., 52., 150., 8.)),
        ),
    ] {
        let (mut r, _, mut ui, _) = pair(style);
        // The same whether the dock starts at this size, shrinks or grows to it.
        for before in [size, [600., 400.], [50., 50.]] {
            ui.prepare(&mut r, before, &mut Measure).unwrap();
            ui.prepare(&mut r, size, &mut Measure).unwrap();
            let bounds = viewport(&ui).bounds;
            assert_eq!([bounds.width, bounds.height], content, "{style:?} {size:?}");
            assert_eq!(bars(&ui), [vertical, horizontal], "{style:?} {size:?}");
            let passes = ui.stats().layout_passes;
            ui.prepare(&mut r, size, &mut Measure).unwrap();
            assert_eq!(ui.stats().layout_passes, passes, "idle");
        }
    }
}
#[test]
fn an_evaluation_of_a_dock_that_fits_lays_out_once() {
    let (mut r, e, mut ui, _) = pair(ScrollbarStyle::Classic);
    ui.prepare(&mut r, [600., 400.], &mut Measure).unwrap();
    let passes = ui.stats().layout_passes;
    r.update(|cx| {
        e.update(cx, |s, _| {
            let split = s.tree.root().id();
            s.tree.resize(split, SplitPosition::Pixels(200.)).unwrap();
        })
    });
    ui.prepare(&mut r, [600., 400.], &mut Measure).unwrap();
    assert_eq!(ui.stats().layout_passes, passes + 1);
}
#[test]
fn dock_scrollbars_leave_dividers_header_drags_and_drop_zones_working() {
    for style in [ScrollbarStyle::Classic, ScrollbarStyle::Overlay] {
        let (mut r, e, mut ui, left) = pair(style);
        const SIZE: [f32; 2] = [640., 60.];
        let show = |r: &mut Runtime, ui: &mut Ui| {
            ui.prepare(r, SIZE, &mut Measure).unwrap();
        };
        show(&mut r, &mut ui);
        let [Some(bar), None] = bars(&ui) else {
            panic!("{:?}", bars(&ui));
        };
        // The divider, up to the edge of the viewport.
        let splitter = |ui: &Ui| {
            let id = (ui.semantics())
                .find(|n| n.role == SemanticRole::Splitter)
                .unwrap()
                .id;
            ui.element(id).unwrap().bounds
        };
        let before = splitter(&ui);
        let from = [before.x + 4., 58.];
        ui.pointer(&mut r, PointerEvent::Pressed(from)).unwrap();
        ui.pointer(&mut r, PointerEvent::Moved([from[0] + 30., 58.]))
            .unwrap();
        show(&mut r, &mut ui);
        ui.pointer(&mut r, PointerEvent::Released([from[0] + 30., 58.]))
            .unwrap();
        show(&mut r, &mut ui);
        assert!((splitter(&ui).x - before.x - 30.).abs() < 0.1);
        // Dragging the bar scrolls, and its keys do.
        let x = bar.x + bar.width * 0.5;
        ui.pointer(&mut r, PointerEvent::Pressed([x, 10.])).unwrap();
        ui.pointer(&mut r, PointerEvent::Moved([x, 59.])).unwrap();
        ui.pointer(&mut r, PointerEvent::Released([x, 59.]))
            .unwrap();
        show(&mut r, &mut ui);
        assert_eq!(viewport(&ui).scroll_offset, [0., 20.]);
        ui.key(
            &mut r,
            KeyEvent {
                key: KeyboardKey::Home,
                physical_key: Default::default(),
                modifiers: Modifiers::default(),
                pressed: true,
                repeat: false,
            },
        )
        .unwrap();
        show(&mut r, &mut ui);
        assert_eq!(viewport(&ui).scroll_offset, [0., 0.]);
        // A header drag reaches the pane under an overlay bar. A classic bar has no
        // pane under it.
        start(&mut r, &mut ui, "left");
        ui.pointer(&mut r, PointerEvent::Moved([x, 50.])).unwrap();
        let preview = ui.dock_drag().unwrap().preview;
        assert_eq!(preview.is_some(), style == ScrollbarStyle::Overlay);
        let beside = [viewport(&ui).bounds.width - 10., 50.];
        let preview = move_to(&mut r, &mut ui, beside);
        let DockDropTarget::Split { group, side, .. } = preview.target else {
            panic!("{preview:?}");
        };
        assert_eq!(side, DockSide::Right);
        assert_ne!(group, left);
        ui.pointer(&mut r, PointerEvent::Released(beside)).unwrap();
        show(&mut r, &mut ui);
        assert_eq!(
            r.update(|cx| e.read(cx).tree.group_for(&key("right"))),
            Some(group)
        );
        // Growing again removes the bar, from focus traversal too.
        ui.prepare(&mut r, [640., 200.], &mut Measure).unwrap();
        assert_eq!(bars(&ui), [None, None]);
        for _ in 0..12 {
            ui.focus_next(false);
            let focused = ui.focused_element().unwrap();
            assert_ne!(ui.element(focused).unwrap().kind, ElementType::Scrollbar);
        }
    }
}
