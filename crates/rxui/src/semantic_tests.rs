use crate::*;

use crate::FixedMeasure as Measure;
struct Page {
    value: String,
    label: String,
    clicks: u32,
    readonly: bool,
    disabled: bool,
    hidden: bool,
    items: Vec<u32>,
}
impl View for Page {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column()
            .width(300.)
            .gap(8.)
            .accessibility_role(SemanticRole::Form)
            .accessibility_label("Test form")
            .child(
                label("Heading")
                    .key("heading")
                    .accessibility_role(SemanticRole::Heading),
            )
            .child(
                text_input(self.value.clone())
                    .key("field")
                    .accessibility_label(self.label.clone())
                    .accessibility_description("Name to use")
                    .read_only(self.readonly)
                    .disabled(self.disabled)
                    .on_change(cx.listener(|this, event: &TextChangeEvent, _| {
                        this.value = event.value.to_uppercase()
                    })),
            )
            .child(
                column()
                    .key("list")
                    .height(40.)
                    .scroll_y()
                    .accessibility_role(SemanticRole::List)
                    .children(self.items.iter().map(|id| {
                        button(format!("Item {id}"))
                            .key(*id)
                            .height(30.)
                            .disabled(self.disabled)
                            .on_click(cx.listener(|this, _, _| this.clicks += 1))
                    })),
            )
            .child(
                column()
                    .key("hidden")
                    .accessibility_hidden(self.hidden)
                    .child(
                        button("Decorative action")
                            .key("decorative")
                            .on_click(cx.listener(|this, _, _| this.clicks += 10)),
                    ),
            )
    }
}
fn setup() -> (Runtime, Entity<Page>, Ui, Measure) {
    let mut runtime = Runtime::new();
    let root = runtime.update(|cx| {
        cx.new(|_| Page {
            value: "e\u{301}👩‍👩‍👧‍👦".into(),
            label: "Name".into(),
            clicks: 0,
            readonly: false,
            disabled: false,
            hidden: true,
            items: vec![1, 2, 3],
        })
    });
    let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
    let mut measure = Measure;
    ui.prepare(&mut runtime, [400., 400.], &mut measure)
        .unwrap();
    (runtime, root, ui, measure)
}
fn keyed(ui: &Ui, key: impl Into<Key>) -> ElementId {
    let key = key.into();
    ui.elements().find(|e| e.key == Some(&key)).unwrap().id
}
struct TablePage {
    index: Option<usize>,
}
impl View for TablePage {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let mut cell = label("Cell").accessibility_role(SemanticRole::TableCell);
        let mut row = row().accessibility_role(SemanticRole::TableRow);
        if let Some(index) = self.index {
            row = row.accessibility_row_index(index);
            cell = cell
                .accessibility_row_index(index)
                .accessibility_column_index(0);
        }
        column()
            .accessibility_role(SemanticRole::Table)
            .child(row.child(cell))
    }
}
#[test]
fn table_indices_preserve_zero_and_follow_controlled_updates() {
    let mut runtime = Runtime::new();
    let root = runtime.update(|cx| cx.new(|_| TablePage { index: Some(0) }));
    let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
    for index in [Some(0), Some(42), None] {
        runtime.update(|cx| root.update(cx, |this, _| this.index = index));
        ui.prepare(&mut runtime, [400., 400.], &mut Measure)
            .unwrap();
        let cell = ui
            .semantics()
            .find(|n| n.role == SemanticRole::TableCell)
            .unwrap();
        assert_eq!(cell.row_index, index);
        assert_eq!(cell.column_index, index.map(|_| 0));
        let row = ui
            .semantics()
            .find(|n| n.role == SemanticRole::TableRow)
            .unwrap();
        assert_eq!(row.row_index, index);
        assert_eq!(row.column_index, None);
    }
}
#[test]
fn snapshots_infer_names_roles_values_and_exclude_hidden_subtrees_without_hiding_paint() {
    let (_, _, ui, _) = setup();
    let field = ui.semantic_node(keyed(&ui, "field")).unwrap();
    assert_eq!(field.role, SemanticRole::TextInput);
    assert_eq!(field.label, Some("Name"));
    assert_eq!(field.description, Some("Name to use"));
    assert_eq!(field.value, Some("e\u{301}👩‍👩‍👧‍👦"));
    assert!(field.editable && field.focusable);
    assert_eq!(
        ui.semantic_node(keyed(&ui, 1)).unwrap().label,
        Some("Item 1")
    );
    assert_eq!(
        ui.semantic_node(keyed(&ui, "heading")).unwrap().role,
        SemanticRole::Heading
    );
    assert!(ui.semantic_node(keyed(&ui, "decorative")).is_none());
    assert!(ui.element(keyed(&ui, "decorative")).is_some());
    let offscreen = ui.semantic_node(keyed(&ui, 3)).unwrap();
    assert_eq!(
        offscreen.bounds.intersection(offscreen.clip_bounds).height,
        0.
    );
    assert!(offscreen.focusable);
}
#[test]
fn assistive_focus_reveals_offscreen_controls_and_activation_uses_existing_listener() {
    let (mut runtime, root, mut ui, mut measure) = setup();
    let item = keyed(&ui, 3);
    let stats = ui.stats();
    assert!(
        ui.semantic_action(&mut runtime, SemanticAction::Focus(item), &mut measure)
            .unwrap()
    );
    assert_eq!(ui.focused_element(), Some(item));
    assert!(
        ui.semantic_node(item)
            .unwrap()
            .bounds
            .intersection(ui.semantic_node(item).unwrap().clip_bounds)
            .height
            > 0.
    );
    assert_eq!(ui.stats(), stats);
    assert!(
        ui.semantic_action(&mut runtime, SemanticAction::Activate(item), &mut measure)
            .unwrap()
    );
    assert_eq!(runtime.update(|cx| root.read(cx).clicks), 1);
    assert!(ui.activate_focused(&mut runtime).unwrap());
    assert_eq!(runtime.update(|cx| root.read(cx).clicks), 2);
}
#[test]
fn semantic_values_use_controlled_normalization_and_selection_rejects_stale_utf8_offsets() {
    let (mut runtime, root, mut ui, mut measure) = setup();
    let field = keyed(&ui, "field");
    let revision = ui.semantic_node(field).unwrap().text_revision;
    let selection = TextSelection {
        anchor: TextPosition::new(0),
        focus: TextPosition::new(3),
    };
    assert!(
        ui.semantic_action(
            &mut runtime,
            SemanticAction::SetSelection {
                target: field,
                text_revision: revision,
                selection
            },
            &mut measure
        )
        .unwrap()
    );
    assert_eq!(ui.selected_text(), Some("e\u{301}"));
    assert!(
        !ui.semantic_action(
            &mut runtime,
            SemanticAction::SetSelection {
                target: field,
                text_revision: revision,
                selection: TextSelection::caret(1)
            },
            &mut measure
        )
        .unwrap()
    );
    ui.set_active(false);
    assert!(
        ui.semantic_action(
            &mut runtime,
            SemanticAction::SetValue {
                target: field,
                value: "next".into()
            },
            &mut measure
        )
        .unwrap()
    );
    assert_eq!(runtime.update(|cx| root.read(cx).value.clone()), "NEXT");
    assert!(
        !ui.semantic_action(
            &mut runtime,
            SemanticAction::SetSelection {
                target: field,
                text_revision: revision,
                selection
            },
            &mut measure
        )
        .unwrap()
    );
}
#[test]
fn hidden_disabled_readonly_foreign_and_removed_actions_are_ignored() {
    let (mut runtime, root, mut ui, mut measure) = setup();
    let field = keyed(&ui, "field");
    let hidden = keyed(&ui, "decorative");
    let item = keyed(&ui, 1);
    assert!(
        !ui.semantic_action(&mut runtime, SemanticAction::Activate(hidden), &mut measure)
            .unwrap()
    );
    let mut other = Ui::new(&mut runtime, root.clone()).unwrap();
    other
        .prepare(&mut runtime, [400., 400.], &mut measure)
        .unwrap();
    assert!(
        !ui.semantic_action(
            &mut runtime,
            SemanticAction::Focus(keyed(&other, 1)),
            &mut measure
        )
        .unwrap()
    );
    runtime.update(|cx| root.update(cx, |this, _| this.readonly = true));
    assert!(
        !ui.semantic_action(
            &mut runtime,
            SemanticAction::SetValue {
                target: field,
                value: "x".into()
            },
            &mut measure
        )
        .unwrap()
    );
    ui.prepare(&mut runtime, [400., 400.], &mut measure)
        .unwrap();
    assert!(ui.semantic_node(field).unwrap().read_only);
    runtime.update(|cx| root.update(cx, |this, _| this.disabled = true));
    assert!(
        !ui.semantic_action(&mut runtime, SemanticAction::Activate(item), &mut measure)
            .unwrap()
    );
    runtime.update(|cx| {
        root.update(cx, |this, _| {
            this.items.remove(0);
        })
    });
    assert!(
        !ui.semantic_action(&mut runtime, SemanticAction::Activate(item), &mut measure)
            .unwrap()
    );
    assert_eq!(runtime.update(|cx| root.read(cx).clicks), 0);
}
#[test]
fn semantic_scroll_clamps_offsets_and_preserves_text_layout_counters() {
    let (mut runtime, _, mut ui, mut measure) = setup();
    let list = keyed(&ui, "list");
    let stats = ui.stats();
    assert!(
        ui.semantic_action(
            &mut runtime,
            SemanticAction::Scroll {
                target: list,
                offset: [0., 999.]
            },
            &mut measure
        )
        .unwrap()
    );
    let snapshot = ui.semantic_node(list).unwrap();
    assert_eq!(snapshot.scroll_offset, snapshot.scroll_range);
    assert_eq!(ui.stats(), stats);
    assert!(
        !ui.semantic_action(
            &mut runtime,
            SemanticAction::Scroll {
                target: list,
                offset: [0., f32::NAN]
            },
            &mut measure
        )
        .unwrap()
    );
}

/// A custom check box and slider built from plain containers.
struct Widgets {
    checked: Checked,
    volume: f32,
    expanded: bool,
}
impl View for Widgets {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column()
            .width(300.)
            .child(
                row()
                    .key("check")
                    .size(20., 20.)
                    .accessibility_role(SemanticRole::CheckBox)
                    .accessibility_label("Notify")
                    .accessibility_checked(self.checked)
                    .on_semantic_action(cx.listener(|this, action: &SemanticAction, _| {
                        if let SemanticAction::Activate(_) = action {
                            this.checked = (this.checked != Checked::True).into();
                        }
                    })),
            )
            .child(
                row()
                    .key("volume")
                    .size(100., 20.)
                    .accessibility_role(SemanticRole::Slider)
                    .accessibility_label("Volume")
                    .accessibility_value(format!("{}%", self.volume))
                    .accessibility_numeric_value(NumericValue {
                        value: self.volume,
                        min: 0.,
                        max: 100.,
                        step: Some(5.),
                    })
                    .on_semantic_action(cx.listener(|this, action: &SemanticAction, _| {
                        if let SemanticAction::SetNumericValue { value, .. } = action {
                            this.volume = value.clamp(0., 100.);
                        }
                    })),
            )
            .child(
                column()
                    .key("tree")
                    .accessibility_role(SemanticRole::Tree)
                    .child(
                        label("Root")
                            .key("item")
                            .accessibility_role(SemanticRole::TreeItem)
                            .accessibility_level(1)
                            .accessibility_expanded(self.expanded),
                    ),
            )
            .child(
                column()
                    .key("progress")
                    .accessibility_role(SemanticRole::ProgressIndicator)
                    .accessibility_numeric_value(NumericValue {
                        value: 0.25,
                        min: 0.,
                        max: 1.,
                        step: None,
                    }),
            )
    }
}
fn widgets() -> (Runtime, Entity<Widgets>, Ui) {
    let mut runtime = Runtime::new();
    let root = runtime.update(|cx| {
        cx.new(|_| Widgets {
            checked: Checked::Mixed,
            volume: 40.,
            expanded: true,
        })
    });
    let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
    ui.prepare(&mut runtime, [400., 400.], &mut Measure)
        .unwrap();
    (runtime, root, ui)
}
fn widget(ui: &Ui, key: &str) -> ElementId {
    ui.elements()
        .find(|e| e.key == Some(&Key::from(key)))
        .unwrap()
        .id
}
#[test]
fn custom_widget_semantics_expose_state_and_route_assistive_actions() {
    let (mut runtime, root, mut ui) = widgets();
    let check = ui.semantic_node(widget(&ui, "check")).unwrap();
    assert_eq!(check.role, SemanticRole::CheckBox);
    assert_eq!(check.checked, Some(Checked::Mixed));
    assert!(check.activatable && !check.adjustable);
    let volume = ui.semantic_node(widget(&ui, "volume")).unwrap();
    assert_eq!(volume.value, Some("40%"));
    assert_eq!(volume.numeric_value.unwrap().step, Some(5.));
    assert!(volume.adjustable);
    let item = ui.semantic_node(widget(&ui, "item")).unwrap();
    assert_eq!((item.level, item.expanded), (Some(1), Some(true)));
    let progress = ui.semantic_node(widget(&ui, "progress")).unwrap();
    assert!(!progress.adjustable && !progress.activatable);

    let check = widget(&ui, "check");
    assert!(
        ui.semantic_action(&mut runtime, SemanticAction::Activate(check), &mut Measure)
            .unwrap()
    );
    let volume = widget(&ui, "volume");
    assert!(
        ui.semantic_action(
            &mut runtime,
            SemanticAction::SetNumericValue {
                target: volume,
                value: 70.,
            },
            &mut Measure,
        )
        .unwrap()
    );
    assert!(
        !ui.semantic_action(
            &mut runtime,
            SemanticAction::SetNumericValue {
                target: volume,
                value: f32::NAN,
            },
            &mut Measure,
        )
        .unwrap()
    );
    let state = runtime.update(|cx| {
        let w = root.read(cx);
        (w.checked, w.volume)
    });
    assert_eq!(state, (Checked::True, 70.));
    ui.prepare(&mut runtime, [400., 400.], &mut Measure)
        .unwrap();
    assert_eq!(
        ui.semantic_node(check).unwrap().checked,
        Some(Checked::True)
    );
    for value in [
        NumericValue {
            value: f32::NAN,
            min: 0.,
            max: 1.,
            step: None,
        },
        NumericValue {
            value: 0.,
            min: 2.,
            max: 1.,
            step: None,
        },
        NumericValue {
            value: 0.,
            min: 0.,
            max: 1.,
            step: Some(0.),
        },
    ] {
        assert!(matches!(
            column().accessibility_numeric_value(value).validate(),
            Err(UiError::InvalidStyle)
        ));
    }
}
#[cfg(feature = "accessibility")]
mod accesskit_tests {
    use super::*;
    use accesskit::{Action, ActionData, ActionRequest, NodeId, TreeId};
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };
    #[test]
    fn changed_leaf_reuses_unrelated_accesskit_nodes_and_matches_a_fresh_tree() {
        struct Rows;
        impl View for Rows {
            fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
                column().children((0..1000).map(|i| label(format!("Row {i}"))))
            }
        }
        struct Screen {
            rows: Entity<Rows>,
            value: String,
        }
        impl View for Screen {
            fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
                column()
                    .child(label(self.value.clone()))
                    .child(self.rows.clone())
            }
        }
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| {
            let rows = cx.new(|_| Rows);
            cx.new(|_| Screen {
                rows,
                value: "Before".into(),
            })
        });
        let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
        ui.prepare(&mut runtime, [400., 400.], &mut Measure)
            .unwrap();
        let mut cache = AccessKitTree::new();
        let initial = cache.update(&ui, "Test", 1.).unwrap().unwrap();
        let mut consumer = accesskit_consumer::Tree::new(initial, true);
        let built = cache.stats().built_nodes;
        runtime.update(|cx| root.update(cx, |this, _| this.value = "After".into()));
        ui.prepare(&mut runtime, [400., 400.], &mut Measure)
            .unwrap();
        let delta = cache.update(&ui, "Test", 1.).unwrap().unwrap();
        assert!(cache.stats().built_nodes - built < 10);
        consumer.update_and_process_changes(delta, &mut Changes);
        let fresh = AccessKitTree::new()
            .update(&ui, "Test", 1.)
            .unwrap()
            .unwrap();
        for (id, node) in fresh.nodes {
            assert_eq!(
                consumer
                    .state()
                    .node_by_tree_local_id(id, TreeId::ROOT)
                    .unwrap()
                    .data(),
                &node
            );
        }
    }
    #[test]
    fn table_indices_reach_accesskit_and_clear_after_update() {
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| cx.new(|_| TablePage { index: Some(0) }));
        let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
        let mut cache = AccessKitTree::new();
        for index in [Some(0), Some(42), None] {
            runtime.update(|cx| root.update(cx, |this, _| this.index = index));
            ui.prepare(&mut runtime, [400., 400.], &mut Measure)
                .unwrap();
            let update = cache.update(&ui, "Table", 1.).unwrap().unwrap();
            let cell = update
                .nodes
                .iter()
                .find(|(_, n)| n.role() == accesskit::Role::Cell)
                .unwrap();
            assert_eq!(cell.1.row_index(), index);
            assert_eq!(cell.1.column_index(), index.map(|_| 0));
            let row = update
                .nodes
                .iter()
                .find(|(_, n)| n.role() == accesskit::Role::Row)
                .unwrap();
            assert_eq!(row.1.row_index(), index);
            assert_eq!(row.1.column_index(), None);
        }
    }
    /// A document whose lines count how often they are read.
    struct Source {
        text: Vec<String>,
        revision: u64,
        lines: std::ops::Range<usize>,
        selection: Option<[LinePosition; 2]>,
        read_only: bool,
        reads: Rc<Cell<usize>>,
    }
    impl AccessibleText for Source {
        fn revision(&self) -> u64 {
            self.revision
        }
        fn lines(&self) -> std::ops::Range<usize> {
            self.lines.clone()
        }
        fn line(&self, index: usize) -> std::borrow::Cow<'_, str> {
            self.reads.set(self.reads.get() + 1);
            self.text[index].as_str().into()
        }
        fn selection(&self) -> Option<[LinePosition; 2]> {
            self.selection
        }
        fn read_only(&self) -> bool {
            self.read_only
        }
        fn line_geometry(&self, index: usize) -> Option<LineGeometry> {
            use unicode_segmentation::UnicodeSegmentation;
            // Eight units per grapheme, from the first line in view.
            let characters = self.text[index].graphemes(true).count();
            let line = index - self.lines.start;
            Some(LineGeometry {
                bounds: Bounds {
                    x: 10.,
                    y: line as f32 * 20.,
                    width: characters as f32 * 8.,
                    height: 20.,
                },
                boundaries: (0..=characters).map(|i| i as f32 * 8.).collect(),
            })
        }
    }
    struct Editor {
        source: Rc<RefCell<Source>>,
        actions: Vec<SemanticAction>,
        listens: bool,
    }
    struct Shared(Rc<RefCell<Source>>);
    impl AccessibleText for Shared {
        fn revision(&self) -> u64 {
            self.0.borrow().revision()
        }
        fn lines(&self) -> std::ops::Range<usize> {
            self.0.borrow().lines()
        }
        fn line(&self, index: usize) -> std::borrow::Cow<'_, str> {
            self.0.borrow().line(index).into_owned().into()
        }
        fn selection(&self) -> Option<[LinePosition; 2]> {
            self.0.borrow().selection()
        }
        fn read_only(&self) -> bool {
            self.0.borrow().read_only()
        }
        fn line_geometry(&self, index: usize) -> Option<LineGeometry> {
            self.0.borrow().line_geometry(index)
        }
    }
    impl View for Editor {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            let mut editor = column()
                .size(200., 100.)
                .focusable(true)
                .accessibility_label("Source")
                .accessibility_text(Rc::new(Shared(self.source.clone())));
            if self.listens {
                editor = editor.on_semantic_action(cx.listener(|s, action, _| {
                    s.actions.push(SemanticAction::clone(action));
                }));
            }
            column().padding(5.).child(editor)
        }
    }
    #[test]
    fn an_accessible_text_publishes_its_lines_selection_and_actions() {
        let reads = Rc::new(Cell::new(0));
        let mut text: Vec<String> = (0..10_000).map(|i| format!("line {i}")).collect();
        text[100] = "naïve 日本".into();
        text[101] = String::new();
        text[102] = String::new();
        text[103] = "e\u{301}ok".into();
        let source = Rc::new(RefCell::new(Source {
            text,
            revision: 1,
            lines: 100..105,
            selection: None,
            read_only: false,
            reads: reads.clone(),
        }));
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| {
            cx.new(|_| Editor {
                source: source.clone(),
                actions: Vec::new(),
                listens: true,
            })
        });
        let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
        let prepare = |ui: &mut Ui, runtime: &mut Runtime| {
            runtime.update(|cx| root.update(cx, |_, _| {}));
            ui.prepare(runtime, [400., 400.], &mut Measure).unwrap();
        };
        prepare(&mut ui, &mut runtime);
        assert_eq!(reads.get(), 0, "inactive accessibility reads nothing");

        let mut cache = AccessKitTree::new();
        let first = cache.update(&ui, "Test", 2.).unwrap().unwrap();
        assert_eq!(reads.get(), 5);
        let editor = named(&first, "Source");
        let mut consumer = accesskit_consumer::Tree::new(first, true);
        fn node(tree: &accesskit_consumer::Tree, id: NodeId) -> accesskit_consumer::NodeRef<'_> {
            tree.state()
                .node_by_tree_local_id(id, TreeId::ROOT)
                .unwrap()
        }
        let data = node(&consumer, editor);
        assert_eq!(data.role(), accesskit::Role::MultilineTextInput);
        assert!(data.supports_text_ranges() && data.text_selection().is_none());
        assert_eq!(
            data.document_range().text(),
            "naïve 日本\n\n\ne\u{301}ok\nline 104"
        );
        let runs = data.data().children().to_vec();
        assert_eq!(runs.len(), 5);
        assert!(data.data().supports_action(Action::SetTextSelection));
        assert!(data.data().supports_action(Action::SetValue));

        // Both directions, over multi-byte text and empty lines. Nothing is read again.
        let (a, b) = (LinePosition::new(100, 7), LinePosition::new(103, 3));
        for (anchor, focus) in [(a, b), (b, a)] {
            source.borrow_mut().selection = Some([anchor, focus]);
            prepare(&mut ui, &mut runtime);
            let delta = cache.update(&ui, "Test", 2.).unwrap().unwrap();
            assert_eq!(delta.nodes.len(), 1);
            consumer.update_and_process_changes(delta, &mut Changes);
            let data = node(&consumer, editor);
            assert_eq!(data.text_selection().unwrap().text(), "日本\n\n\ne\u{301}");
            let ends = data.data().text_selection().unwrap();
            let expect = [(runs[0], 6), (runs[3], 1)];
            let ends = [ends.anchor, ends.focus].map(|p| (p.node, p.character_index));
            assert_eq!(ends == expect, anchor == a);
            assert_eq!(ends[1] == expect[0], anchor == b);
        }
        assert_eq!(reads.get(), 5);
        // 5 of padding, then the geometry of the lines, at two pixels per unit.
        let boxes = node(&consumer, editor)
            .text_selection()
            .unwrap()
            .bounding_boxes();
        let first = boxes[0];
        assert_eq!(
            [first.x0, first.y0, first.x1, first.y1],
            [15. + 6. * 8., 5., 15. + 8. * 8., 25.].map(|v: f64| v * 2.)
        );
        assert_eq!(boxes.len(), 4);

        // Requests come back as lines and bytes, in both directions.
        let select = |a: (NodeId, usize), b: (NodeId, usize)| {
            let at = |(node, character_index)| accesskit::TextPosition {
                node,
                character_index,
            };
            let selection = accesskit::TextSelection {
                anchor: at(a),
                focus: at(b),
            };
            let data = ActionData::SetTextSelection(selection);
            request(editor, Action::SetTextSelection, Some(data))
        };
        let target = ui
            .semantics()
            .find(|n| n.label == Some("Source"))
            .unwrap()
            .id;
        let selection = |anchor, focus| SemanticAction::SetLineSelection {
            target,
            text_revision: 1,
            anchor,
            focus,
        };
        let forward = cache.action(select((runs[0], 7), (runs[2], 0))).unwrap();
        assert_eq!(
            forward,
            selection(LinePosition::new(100, 10), LinePosition::new(102, 0))
        );
        // Behind a line break, which is the start of the next line.
        let backward = cache.action(select((runs[4], 8), (runs[1], 1))).unwrap();
        assert_eq!(
            backward,
            selection(LinePosition::new(104, 8), LinePosition::new(102, 0))
        );
        let value = Some(ActionData::Value("new".into()));
        let replace = cache
            .action(request(editor, Action::SetValue, value))
            .unwrap();
        let all = [forward.clone(), backward, replace];
        for action in all.clone() {
            assert!(
                ui.semantic_action(&mut runtime, action, &mut Measure)
                    .unwrap()
            );
        }
        runtime.update(|cx| assert_eq!(root.read(cx).actions, all));
        assert_eq!(ui.focused_element(), Some(target));
        for invalid in [
            selection(LinePosition::new(100, 3), LinePosition::new(100, 0)),
            selection(LinePosition::new(99, 0), LinePosition::new(100, 0)),
        ] {
            assert!(
                !ui.semantic_action(&mut runtime, invalid, &mut Measure)
                    .unwrap()
            );
        }

        // An inserted line and a scroll encode only what is new.
        let encoded = cache.stats().prepared_text_runs;
        {
            let mut source = source.borrow_mut();
            source.text.insert(102, "new".into());
            source.revision = 2;
            source.lines = 101..107;
            source.selection = Some([LinePosition::new(90, 2), LinePosition::new(102, 1)]);
        }
        assert!(
            !ui.semantic_action(&mut runtime, forward, &mut Measure)
                .unwrap()
        );
        prepare(&mut ui, &mut runtime);
        let delta = cache.update(&ui, "Test", 2.).unwrap().unwrap();
        consumer.update_and_process_changes(delta, &mut Changes);
        let data = node(&consumer, editor);
        assert_eq!(
            data.document_range().text(),
            "\nnew\n\ne\u{301}ok\nline 104\nline 105"
        );
        let next = data.data().children();
        assert_eq!([next[0], next[2], next[3]], [runs[1], runs[2], runs[3]]);
        // The new line, the former last line with its break, and the new last line.
        assert_eq!(cache.stats().prepared_text_runs - encoded, 3);
        // The part above the lines is cut off.
        assert_eq!(data.text_selection().unwrap().text(), "\nn");

        // A selection elsewhere is left out, and a viewer cannot be edited.
        source.borrow_mut().selection = Some([LinePosition::new(5, 0); 2]);
        source.borrow_mut().read_only = true;
        prepare(&mut ui, &mut runtime);
        let delta = cache.update(&ui, "Test", 2.).unwrap().unwrap();
        consumer.update_and_process_changes(delta, &mut Changes);
        let data = node(&consumer, editor).data();
        assert!(data.text_selection().is_none() && data.is_read_only());
        assert!(!data.supports_action(Action::SetValue));
        assert!(data.supports_action(Action::SetTextSelection));
        runtime.update(|cx| root.update(cx, |s, _| s.listens = false));
        prepare(&mut ui, &mut runtime);
        let delta = cache.update(&ui, "Test", 2.).unwrap().unwrap();
        consumer.update_and_process_changes(delta, &mut Changes);
        let data = node(&consumer, editor).data();
        assert!(!data.supports_action(Action::SetTextSelection));

        // Off again: nothing is read.
        cache.deactivate();
        let before = reads.get();
        prepare(&mut ui, &mut runtime);
        assert_eq!(reads.get(), before);
    }
    #[test]
    fn line_geometry_measures_a_right_to_left_line_from_its_right_edge() {
        let source = Source {
            text: vec!["אבג".into()],
            revision: 1,
            lines: 0..1,
            selection: Some([LinePosition::new(0, 0), LinePosition::new(0, 2)]),
            read_only: true,
            reads: Rc::default(),
        };
        struct Hebrew(Source);
        impl AccessibleText for Hebrew {
            fn revision(&self) -> u64 {
                1
            }
            fn lines(&self) -> std::ops::Range<usize> {
                0..1
            }
            fn line(&self, index: usize) -> std::borrow::Cow<'_, str> {
                self.0.line(index)
            }
            fn selection(&self) -> Option<[LinePosition; 2]> {
                self.0.selection
            }
            fn line_geometry(&self, index: usize) -> Option<LineGeometry> {
                let mut geometry = self.0.line_geometry(index)?;
                geometry.boundaries.reverse();
                Some(geometry)
            }
        }
        struct Page(Rc<Hebrew>);
        impl View for Page {
            fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
                let text = self.0.clone();
                column()
                    .accessibility_label("Source")
                    .accessibility_text(text)
            }
        }
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| cx.new(|_| Page(Rc::new(Hebrew(source)))));
        let mut ui = Ui::new(&mut runtime, root).unwrap();
        ui.prepare(&mut runtime, [400., 400.], &mut Measure)
            .unwrap();
        let tree = AccessKitTree::new()
            .update(&ui, "Test", 1.)
            .unwrap()
            .unwrap();
        let id = named(&tree, "Source");
        let consumer = accesskit_consumer::Tree::new(tree, true);
        let node = consumer
            .state()
            .node_by_tree_local_id(id, TreeId::ROOT)
            .unwrap();
        let boxes = node.text_selection().unwrap().bounding_boxes();
        assert_eq!([boxes[0].x0, boxes[0].x1], [26., 34.]);
    }
    struct Changes;
    impl accesskit_consumer::TreeChangeHandler for Changes {
        fn node_added(&mut self, _: &accesskit_consumer::NodeRef) {}
        fn node_updated(
            &mut self,
            _: &accesskit_consumer::NodeRef,
            _: &accesskit_consumer::NodeRef,
        ) {
        }
        fn focus_moved(
            &mut self,
            _: Option<&accesskit_consumer::NodeRef>,
            _: Option<&accesskit_consumer::NodeRef>,
        ) {
        }
        fn node_removed(&mut self, _: &accesskit_consumer::NodeRef) {}
    }
    fn request(target: NodeId, action: Action, data: Option<ActionData>) -> ActionRequest {
        ActionRequest {
            target_tree: TreeId::ROOT,
            target_node: target,
            action,
            data,
        }
    }
    fn named(update: &accesskit::TreeUpdate, name: &str) -> NodeId {
        update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(name))
            .unwrap()
            .0
    }
    #[test]
    fn consumer_accepts_initial_delta_reorder_removal_and_reactivation_trees() {
        let (mut runtime, root, mut ui, mut measure) = setup();
        let mut cache = AccessKitTree::new();
        let first = cache.update(&ui, "Test", 2.).unwrap().unwrap();
        let button = named(&first, "Item 1");
        let field = named(&first, "Name");
        let field_bounds = ui.semantic_node(keyed(&ui, "field")).unwrap().bounds;
        let mut consumer = accesskit_consumer::Tree::new(first, true);
        assert_eq!(
            consumer
                .state()
                .node_by_tree_local_id(field, TreeId::ROOT)
                .unwrap()
                .bounding_box()
                .unwrap()
                .x0,
            field_bounds.x as f64 * 2.,
        );
        assert_eq!(
            consumer
                .state()
                .node_by_tree_local_id(field, TreeId::ROOT)
                .unwrap()
                .value()
                .as_deref(),
            Some("e\u{301}👩‍👩‍👧‍👦")
        );
        runtime.update(|cx| root.update(cx, |this, _| this.items.reverse()));
        ui.prepare(&mut runtime, [400., 400.], &mut measure)
            .unwrap();
        let delta = cache.update(&ui, "Test", 2.).unwrap().unwrap();
        assert!(delta.tree.is_none());
        assert!(cache.action(request(button, Action::Click, None)).is_some());
        consumer.update_and_process_changes(delta, &mut Changes);
        runtime.update(|cx| root.update(cx, |this, _| this.items.retain(|id| *id != 1)));
        ui.prepare(&mut runtime, [400., 400.], &mut measure)
            .unwrap();
        let delta = cache.update(&ui, "Test", 2.).unwrap().unwrap();
        consumer.update_and_process_changes(delta, &mut Changes);
        assert!(
            consumer
                .state()
                .node_by_tree_local_id(button, TreeId::ROOT)
                .is_none()
        );
        assert!(cache.action(request(button, Action::Click, None)).is_none());
        cache.reset();
        let full = cache.update(&ui, "Test", 2.).unwrap().unwrap();
        assert!(full.tree.is_some());
        accesskit_consumer::Tree::new(full, true);
    }
    #[test]
    fn hover_capture_and_blink_do_no_publication_work_while_selection_sends_only_parent() {
        let (mut runtime, _, mut ui, mut measure) = setup();
        let mut cache = AccessKitTree::new();
        let first = cache.update(&ui, "Test", 1.).unwrap().unwrap();
        let field = named(&first, "Name");
        let stats = cache.stats();
        for _ in 0..10 {
            ui.set_caret_visible(false);
            ui.pointer(&mut runtime, PointerEvent::Moved([10., 10.]))
                .unwrap();
            assert!(cache.update(&ui, "Test", 1.).unwrap().is_none());
        }
        assert_eq!(cache.stats(), stats);
        let target = keyed(&ui, "field");
        ui.semantic_action(&mut runtime, SemanticAction::Focus(target), &mut measure)
            .unwrap();
        let focused = cache.update(&ui, "Test", 1.).unwrap().unwrap();
        assert_eq!(focused.focus, field);
        ui.text_input(&mut runtime, TextInputEvent::SelectAll, &mut measure)
            .unwrap();
        let delta = cache.update(&ui, "Test", 1.).unwrap().unwrap();
        assert_eq!(delta.nodes.len(), 1);
        assert_eq!(delta.nodes[0].0, field);
        assert_eq!(cache.stats().prepared_text_runs, stats.prepared_text_runs);
    }
    #[test]
    fn native_grapheme_selection_round_trips_and_old_runs_cannot_select_new_values() {
        let (mut runtime, root, mut ui, mut measure) = setup();
        let mut cache = AccessKitTree::new();
        let first = cache.update(&ui, "Test", 1.).unwrap().unwrap();
        let field = named(&first, "Name");
        let node = &first.nodes.iter().find(|(id, _)| *id == field).unwrap().1;
        let run = node.children()[0];
        let selection = accesskit::TextSelection {
            anchor: accesskit::TextPosition {
                node: run,
                character_index: 0,
            },
            focus: accesskit::TextPosition {
                node: run,
                character_index: 1,
            },
        };
        let action = cache
            .action(request(
                field,
                Action::SetTextSelection,
                Some(ActionData::SetTextSelection(selection)),
            ))
            .unwrap();
        assert!(
            ui.semantic_action(&mut runtime, action.clone(), &mut measure)
                .unwrap()
        );
        assert_eq!(ui.selected_text(), Some("e\u{301}"));
        runtime.update(|cx| root.update(cx, |this, _| this.value = "new".into()));
        assert!(
            !ui.semantic_action(&mut runtime, action, &mut measure)
                .unwrap()
        );
        ui.prepare(&mut runtime, [400., 400.], &mut measure)
            .unwrap();
        cache.update(&ui, "Test", 1.).unwrap();
        assert!(
            cache
                .action(request(
                    field,
                    Action::SetTextSelection,
                    Some(ActionData::SetTextSelection(selection))
                ))
                .is_none()
        );
    }
    #[test]
    fn composition_suppresses_native_selection_and_empty_values_have_valid_text_ranges() {
        let (mut runtime, root, mut ui, mut measure) = setup();
        let mut cache = AccessKitTree::new();
        let first = cache.update(&ui, "Test", 1.).unwrap().unwrap();
        let field = named(&first, "Name");
        ui.semantic_action(
            &mut runtime,
            SemanticAction::Focus(keyed(&ui, "field")),
            &mut measure,
        )
        .unwrap();
        ui.text_input(
            &mut runtime,
            TextInputEvent::Preedit {
                text: "你".into(),
                cursor: Some((3, 3)),
            },
            &mut measure,
        )
        .unwrap();
        ui.prepare(&mut runtime, [400., 400.], &mut measure)
            .unwrap();
        let delta = cache.update(&ui, "Test", 1.).unwrap().unwrap();
        let node = &delta.nodes.iter().find(|(id, _)| *id == field).unwrap().1;
        assert!(!node.supports_action(Action::SetTextSelection));
        runtime.update(|cx| root.update(cx, |this, _| this.value.clear()));
        ui.prepare(&mut runtime, [400., 400.], &mut measure)
            .unwrap();
        cache.reset();
        let full = cache.update(&ui, "Test", 1.).unwrap().unwrap();
        let consumer = accesskit_consumer::Tree::new(full, true);
        assert_eq!(
            consumer
                .state()
                .node_by_tree_local_id(field, TreeId::ROOT)
                .unwrap()
                .value()
                .as_deref(),
            Some("")
        );
    }
    #[test]
    fn fractional_scroll_publishes_container_motion_without_republishing_descendant_positions() {
        struct Rows;
        impl View for Rows {
            fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
                column().size(400., 300.).padding(12.).child(
                    scroll_area(column().width(800.).children((0..1000).map(|i| {
                        label(format!("Row {i}"))
                            .key(i)
                            .height(24.)
                            .accessibility_label(format!("Row {i}"))
                    })))
                    .axes(ScrollAxes::Both)
                    .size(300., 200.),
                )
            }
        }
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| cx.new(|_| Rows));
        let mut ui = Ui::new(&mut runtime, root).unwrap();
        let mut measure = Measure;
        ui.prepare(&mut runtime, [400., 300.], &mut measure)
            .unwrap();
        let mut cache = AccessKitTree::new();
        let first = cache.update(&ui, "Rows", 2.).unwrap().unwrap();
        let ids: Vec<_> = first
            .nodes
            .iter()
            .filter_map(|(id, node)| {
                node.label()
                    .filter(|label| label.starts_with("Row "))
                    .map(|label| (*id, label.to_owned()))
            })
            .collect();
        assert_eq!(ids.len(), 1000);
        let mut consumer = accesskit_consumer::Tree::new(first, true);
        let stats = ui.stats();
        for delta in [[0.125, 0.23], [3.13, 24.375], [1.75, 128.03125]] {
            assert!(
                ui.scroll([24., 24.], delta).unwrap(),
                "scrollable: {:?}",
                ui.elements()
                    .filter(|n| n.scroll_range != [0.; 2])
                    .map(|n| (n.bounds, n.scroll_range))
                    .collect::<Vec<_>>()
            );
            let update = cache.update(&ui, "Rows", 2.).unwrap().unwrap();
            assert!(
                update.nodes.len() <= 8,
                "scroll republishes {} nodes",
                update.nodes.len()
            );
            consumer.update_and_process_changes(update, &mut Changes);
            let expected_bounds: std::collections::HashMap<_, _> = ui
                .semantics()
                .filter_map(|n| n.label.map(|label| (label.to_owned(), n.bounds)))
                .collect();
            for (id, label) in &ids {
                let expected = expected_bounds[label];
                let actual = consumer
                    .state()
                    .node_by_tree_local_id(*id, TreeId::ROOT)
                    .unwrap()
                    .bounding_box()
                    .unwrap();
                assert!((actual.x0 - f64::from(expected.x) * 2.).abs() < 0.02);
                assert!((actual.y0 - f64::from(expected.y) * 2.).abs() < 0.02);
                assert_eq!(actual.width(), f64::from(expected.width) * 2.);
                assert_eq!(actual.height(), f64::from(expected.height) * 2.);
            }
            assert_eq!(ui.stats(), stats);
        }
        assert!(cache.update(&ui, "Rows", 2.).unwrap().is_none());
        // DPI changes still produce a coherent transformed tree.
        let update = cache.update(&ui, "Rows", 1.25).unwrap().unwrap();
        consumer.update_and_process_changes(update, &mut Changes);
        let last = ids.last().unwrap();
        let expected = ui
            .semantics()
            .find(|n| n.label == Some(last.1.as_str()))
            .unwrap()
            .bounds;
        let actual = consumer
            .state()
            .node_by_tree_local_id(last.0, TreeId::ROOT)
            .unwrap()
            .bounding_box()
            .unwrap();
        assert!((actual.y0 - f64::from(expected.y) * 1.25).abs() < 0.02);
    }
    #[test]
    fn native_scroll_units_are_converted_from_physical_to_logical_coordinates() {
        let (mut runtime, _, mut ui, mut measure) = setup();
        let mut cache = AccessKitTree::new();
        let first = cache.update(&ui, "Test", 2.).unwrap().unwrap();
        let scroll = first
            .nodes
            .iter()
            .find(|(_, n)| n.supports_action(Action::SetScrollOffset))
            .unwrap()
            .0;
        assert!(
            cache
                .action(request(
                    scroll,
                    Action::ScrollDown,
                    Some(ActionData::Value("invalid".into())),
                ))
                .is_none()
        );
        let action = cache
            .action(request(
                scroll,
                Action::SetScrollOffset,
                Some(ActionData::SetScrollOffset(accesskit::Point::new(0., 40.))),
            ))
            .unwrap();
        ui.semantic_action(&mut runtime, action, &mut measure)
            .unwrap();
        assert_eq!(
            ui.semantic_node(keyed(&ui, "list")).unwrap().scroll_offset,
            [0., 20.]
        );
    }
    #[test]
    fn oversized_graphemes_publish_values_without_invalid_text_selection_units() {
        let (mut runtime, root, mut ui, mut measure) = setup();
        let value = format!("a{}", "\u{301}".repeat(200));
        runtime.update(|cx| root.update(cx, |this, _| this.value = value.clone()));
        ui.prepare(&mut runtime, [400., 400.], &mut measure)
            .unwrap();
        let mut cache = AccessKitTree::new();
        let full = cache.update(&ui, "Test", 1.).unwrap().unwrap();
        let field = named(&full, "Name");
        let node = &full.nodes.iter().find(|(id, _)| *id == field).unwrap().1;
        assert!(node.children().is_empty());
        assert!(!node.supports_action(Action::SetTextSelection));
        assert!(node.supports_action(Action::SetValue));
        let consumer = accesskit_consumer::Tree::new(full, true);
        assert_eq!(
            consumer
                .state()
                .node_by_tree_local_id(field, TreeId::ROOT)
                .unwrap()
                .value()
                .as_deref(),
            Some(value.as_str())
        );
        runtime.update(|cx| root.update(cx, |this, _| this.value = "short".into()));
        ui.prepare(&mut runtime, [400., 400.], &mut measure)
            .unwrap();
        let delta = cache.update(&ui, "Test", 1.).unwrap().unwrap();
        let node = &delta.nodes.iter().find(|(id, _)| *id == field).unwrap().1;
        assert!(node.supports_action(Action::SetTextSelection));
    }
    #[test]
    fn custom_widget_roles_states_and_numeric_actions_reach_accesskit() {
        let (mut runtime, root, mut ui) = widgets();
        let mut cache = AccessKitTree::new();
        let update = cache.update(&ui, "Widgets", 1.).unwrap().unwrap();
        let node = |name: &str| {
            update
                .nodes
                .iter()
                .find(|(_, n)| n.label() == Some(name))
                .unwrap()
                .clone()
        };
        let (check, node_check) = node("Notify");
        assert_eq!(node_check.role(), accesskit::Role::CheckBox);
        assert_eq!(node_check.toggled(), Some(accesskit::Toggled::Mixed));
        assert!(node_check.supports_action(Action::Click));
        let (volume, node_volume) = node("Volume");
        assert_eq!(node_volume.role(), accesskit::Role::Slider);
        assert_eq!(node_volume.numeric_value(), Some(40.));
        assert_eq!(node_volume.max_numeric_value(), Some(100.));
        assert_eq!(node_volume.value(), Some("40%"));
        assert!(node_volume.supports_action(Action::Increment));
        let item = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::TreeItem)
            .unwrap();
        assert_eq!(
            (item.1.level(), item.1.is_expanded()),
            (Some(1), Some(true))
        );
        let progress = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::ProgressIndicator)
            .unwrap();
        assert!(!progress.1.supports_action(Action::SetValue));
        let increment = cache
            .action(request(volume, Action::Increment, None))
            .unwrap();
        assert!(matches!(
            increment,
            SemanticAction::SetNumericValue { value, .. } if value == 45.
        ));
        ui.semantic_action(&mut runtime, increment, &mut Measure)
            .unwrap();
        let click = cache.action(request(check, Action::Click, None)).unwrap();
        ui.semantic_action(&mut runtime, click, &mut Measure)
            .unwrap();
        assert_eq!(
            runtime.update(|cx| {
                let w = root.read(cx);
                (w.checked, w.volume)
            }),
            (Checked::True, 45.)
        );
    }
    #[test]
    fn different_placements_require_separate_translation_caches() {
        let (mut runtime, root, ui, mut measure) = setup();
        let mut other = Ui::new(&mut runtime, root).unwrap();
        other
            .prepare(&mut runtime, [400., 400.], &mut measure)
            .unwrap();
        let mut cache = AccessKitTree::new();
        cache.update(&ui, "Test", 1.).unwrap();
        assert!(matches!(
            cache.update(&other, "Test", 1.),
            Err(UiError::InvalidGeometry)
        ));
    }
    struct Fields {
        notes: String,
        secret: String,
    }
    impl View for Fields {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .width(300.)
                .child(
                    text_area(self.notes.clone())
                        .key("notes")
                        .accessibility_label("Notes")
                        .placeholder("Write notes")
                        .on_change(
                            cx.listener(|this, e: &TextChangeEvent, _| {
                                this.notes = e.value.clone()
                            }),
                        ),
                )
                .child(
                    text_input(self.secret.clone())
                        .key("secret")
                        .password(true)
                        .accessibility_label("Secret")
                        .on_change(cx.listener(|this, e: &TextChangeEvent, _| {
                            this.secret = e.value.clone()
                        })),
                )
                .child(label("Copy me").key("static").selectable(true))
        }
    }
    #[test]
    fn text_areas_publish_paragraph_runs_and_passwords_publish_masked_protected_values() {
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| {
            cx.new(|_| Fields {
                notes: "ab\ncd\n".into(),
                secret: "pw".into(),
            })
        });
        let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
        ui.prepare(&mut runtime, [400., 400.], &mut Measure)
            .unwrap();
        let mut cache = AccessKitTree::new();
        let first = cache.update(&ui, "Test", 1.).unwrap().unwrap();
        let node = |update: &accesskit::TreeUpdate, id: NodeId| {
            update
                .nodes
                .iter()
                .find(|(n, _)| *n == id)
                .unwrap()
                .1
                .clone()
        };
        let notes = named(&first, "Notes");
        let field = node(&first, notes);
        assert_eq!(field.role(), accesskit::Role::MultilineTextInput);
        assert_eq!(field.placeholder(), Some("Write notes"));
        let runs = field.children().to_vec();
        let values: Vec<_> = runs
            .iter()
            .map(|id| node(&first, *id).value().map(str::to_owned))
            .collect();
        assert_eq!(
            values,
            [
                Some("ab\n".into()),
                Some("cd\n".into()),
                Some(String::new())
            ]
        );
        let secret = named(&first, "Secret");
        let password = node(&first, secret);
        assert_eq!(password.role(), accesskit::Role::PasswordInput);
        let consumer = accesskit_consumer::Tree::new(first.clone(), true);
        let state = consumer.state();
        let notes_node = state.node_by_tree_local_id(notes, TreeId::ROOT).unwrap();
        // Multiline values come from text ranges rather than a single value.
        assert!(notes_node.supports_text_ranges());
        assert_eq!(notes_node.document_range().text(), "ab\ncd\n");
        assert_eq!(
            state
                .node_by_tree_local_id(secret, TreeId::ROOT)
                .unwrap()
                .value()
                .as_deref(),
            Some("••")
        );
        // Selection in the second paragraph addresses the second run.
        let target = ui
            .semantics()
            .find(|n| n.label == Some("Notes"))
            .unwrap()
            .id;
        let revision = ui.semantic_node(target).unwrap().text_revision;
        ui.semantic_action(
            &mut runtime,
            SemanticAction::SetSelection {
                target,
                text_revision: revision,
                selection: TextSelection {
                    anchor: TextPosition::new(3),
                    focus: TextPosition::new(6),
                },
            },
            &mut Measure,
        )
        .unwrap();
        let delta = cache.update(&ui, "Test", 1.).unwrap().unwrap();
        let selection = *node(&delta, notes).text_selection().unwrap();
        assert_eq!(
            (selection.anchor.node, selection.anchor.character_index),
            (runs[1], 0)
        );
        assert_eq!(
            (selection.focus.node, selection.focus.character_index),
            (runs[2], 0)
        );
        // A native request on the second run decodes to whole-value offsets.
        let action = cache
            .action(request(
                notes,
                Action::SetTextSelection,
                Some(ActionData::SetTextSelection(accesskit::TextSelection {
                    anchor: accesskit::TextPosition {
                        node: runs[1],
                        character_index: 1,
                    },
                    focus: accesskit::TextPosition {
                        node: runs[1],
                        character_index: 2,
                    },
                })),
            ))
            .unwrap();
        assert!(matches!(
            action,
            SemanticAction::SetSelection { selection, .. }
                if selection.range() == (4..5)
        ));
        ui.semantic_action(&mut runtime, action, &mut Measure)
            .unwrap();
        assert_eq!(ui.selected_text(), Some("d"));
        // A selectable label publishes its selection through a text run.
        let label = ui
            .semantics()
            .find(|n| n.value == Some("Copy me"))
            .unwrap()
            .id;
        assert!(ui.focus(label));
        ui.text_input(&mut runtime, TextInputEvent::SelectAll, &mut Measure)
            .unwrap();
        let delta = cache.update(&ui, "Test", 1.).unwrap().unwrap();
        let mut consumer = consumer;
        consumer.update_and_process_changes(delta.clone(), &mut Changes);
        let published = delta
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::Label)
            .unwrap();
        assert!(published.1.text_selection().is_some());
        assert!(!published.1.supports_action(Action::SetValue));
    }
}

#[test]
fn live_regions_and_label_references_follow_updates_visibility_and_placement() {
    struct Relationships {
        label: AccessibilityHandle,
        status: String,
        present: bool,
        hidden: bool,
        duplicate: bool,
    }
    impl View for Relationships {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            let mut root = column()
                .child(
                    text_input("")
                        .key("input")
                        .accessibility_labelled_by(self.label.clone()),
                )
                .child(
                    label(self.status.clone())
                        .key("status")
                        .accessibility_live(LivePoliteness::Polite),
                );
            if self.present {
                root = root.child(
                    label("Account name")
                        .key("caption")
                        .accessibility_handle(self.label.clone())
                        .accessibility_hidden(self.hidden),
                );
            }
            if self.duplicate {
                root = root.child(label("Other").accessibility_handle(self.label.clone()));
            }
            root
        }
    }
    let mut runtime = Runtime::new();
    let entity = runtime.update(|cx| {
        cx.new(|_| Relationships {
            label: AccessibilityHandle::new(),
            status: "Ready".into(),
            present: true,
            hidden: false,
            duplicate: false,
        })
    });
    let mut ui = Ui::new(&mut runtime, entity.clone()).unwrap();
    ui.prepare(&mut runtime, [400., 400.], &mut Measure)
        .unwrap();
    let id = |ui: &Ui, key: &str| {
        ui.elements()
            .find(|e| e.key == Some(&Key::from(key)))
            .unwrap()
            .id
    };
    let input = id(&ui, "input");
    let caption = id(&ui, "caption");
    assert_eq!(ui.semantic_node(input).unwrap().labelled_by, Some(caption));
    let mut second = Ui::new(&mut runtime, entity.clone()).unwrap();
    second
        .prepare(&mut runtime, [400., 400.], &mut Measure)
        .unwrap();
    assert_ne!(caption, id(&second, "caption"));
    assert_eq!(
        second
            .semantic_node(id(&second, "input"))
            .unwrap()
            .labelled_by,
        Some(id(&second, "caption"))
    );

    #[cfg(feature = "accessibility")]
    let mut tree = AccessKitTree::new();
    #[cfg(feature = "accessibility")]
    let (native_input, native_status) = {
        let first = tree.update(&ui, "Test", 1.).unwrap().unwrap();
        let native_input = first
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::TextInput)
            .unwrap();
        assert_eq!(native_input.1.labelled_by().len(), 1);
        let native_label = native_input.1.labelled_by()[0];
        assert_eq!(
            first
                .nodes
                .iter()
                .find(|(id, _)| *id == native_label)
                .unwrap()
                .1
                .value(),
            Some("Account name")
        );
        let status = first
            .nodes
            .iter()
            .find(|(_, n)| n.live() == Some(accesskit::Live::Polite))
            .unwrap();
        assert!(status.1.is_live_atomic());
        assert_eq!(status.1.value(), Some("Ready"));
        let result = (native_input.0, status.0);
        let consumer = accesskit_consumer::Tree::new(first, true);
        assert_eq!(
            consumer
                .state()
                .node_by_tree_local_id(result.0, accesskit::TreeId::ROOT)
                .unwrap()
                .label()
                .as_deref(),
            Some("Account name")
        );
        result
    };
    runtime.update(|cx| {
        entity.update(cx, |s, _| {
            s.status = "Saved".into();
            s.hidden = true;
        })
    });
    ui.prepare(&mut runtime, [400., 400.], &mut Measure)
        .unwrap();
    assert_eq!(ui.semantic_node(input).unwrap().labelled_by, None);
    assert_eq!(ui.focused_element(), None);
    #[cfg(feature = "accessibility")]
    {
        let delta = tree.update(&ui, "Test", 1.).unwrap().unwrap();
        assert!(
            delta
                .nodes
                .iter()
                .find(|(id, _)| *id == native_input)
                .unwrap()
                .1
                .labelled_by()
                .is_empty()
        );
        let status = &delta
            .nodes
            .iter()
            .find(|(id, _)| *id == native_status)
            .unwrap()
            .1;
        assert_eq!(status.value(), Some("Saved"));
        assert_eq!(status.live(), Some(accesskit::Live::Polite));
        assert!(tree.update(&ui, "Test", 1.).unwrap().is_none());
    }
    for (present, duplicate) in [(false, false), (true, true), (true, false)] {
        runtime.update(|cx| {
            entity.update(cx, |s, _| {
                s.present = present;
                s.hidden = false;
                s.duplicate = duplicate;
            })
        });
        ui.prepare(&mut runtime, [400., 400.], &mut Measure)
            .unwrap();
        assert_eq!(
            ui.semantic_node(input).unwrap().labelled_by,
            (present && !duplicate).then(|| id(&ui, "caption"))
        );
    }
}

#[test]
fn custom_disabled_semantics_reject_assistive_actions_until_enabled() {
    struct Widget {
        disabled: bool,
        activations: usize,
    }
    impl View for Widget {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .accessibility_role(SemanticRole::ListBoxOption)
                .accessibility_disabled(self.disabled)
                .on_semantic_action(cx.listener(|s, _, _| s.activations += 1))
        }
    }
    let mut runtime = Runtime::new();
    let owner = runtime.update(|cx| {
        cx.new(|_| Widget {
            disabled: true,
            activations: 0,
        })
    });
    let mut ui = Ui::new(&mut runtime, owner.clone()).unwrap();
    ui.prepare(&mut runtime, [200., 200.], &mut Measure)
        .unwrap();
    let target = ui.elements().next().unwrap().id;
    assert!(ui.semantic_node(target).unwrap().disabled);
    assert!(
        !ui.semantic_action(&mut runtime, SemanticAction::Activate(target), &mut Measure)
            .unwrap()
    );
    runtime.update(|cx| assert_eq!(owner.read(cx).activations, 0));
    runtime.update(|cx| owner.update(cx, |s, _| s.disabled = false));
    ui.prepare(&mut runtime, [200., 200.], &mut Measure)
        .unwrap();
    assert!(
        ui.semantic_action(&mut runtime, SemanticAction::Activate(target), &mut Measure)
            .unwrap()
    );
    runtime.update(|cx| assert_eq!(owner.read(cx).activations, 1));
}

#[test]
fn relationship_index_checks_live_visibility_and_recovers_after_partial_preparation() {
    struct Relations {
        handle: AccessibilityHandle,
        mode: u8,
    }
    impl View for Relations {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            let input = text_input("")
                .key("input")
                .accessibility_labelled_by(self.handle.clone());
            let mut binding = column()
                .key("ancestor")
                .inert(self.mode == 1)
                .accessibility_hidden(self.mode == 2)
                .child(
                    label("Caption")
                        .key("caption")
                        .accessibility_handle(self.handle.clone()),
                );
            if self.mode == 3 {
                binding.0.style.display = taffy::Display::None;
            }
            let mut root = column().child(binding).child(
                column().inert(true).child(
                    label("Unavailable duplicate")
                        .key("other")
                        .accessibility_handle(self.handle.clone()),
                ),
            );
            if self.mode == 4 {
                root = root.child(modal(input).key("modal"));
            } else {
                root = root.child(input);
            }
            if self.mode == 5 {
                // Error after a part of the tree has already reconciled.
                root = root.child(
                    column()
                        .key("bad")
                        .child(label("a").key("duplicate"))
                        .child(label("b").key("duplicate")),
                );
            }
            root
        }
    }
    let mut runtime = Runtime::new();
    let entity = runtime.update(|cx| {
        cx.new(|_| Relations {
            handle: AccessibilityHandle::new(),
            mode: 0,
        })
    });
    let mut ui = Ui::new(&mut runtime, entity.clone()).unwrap();
    let id = |ui: &Ui, key: &str| {
        ui.elements()
            .find(|e| e.key == Some(&Key::from(key)))
            .unwrap()
            .id
    };
    ui.prepare(&mut runtime, [400., 400.], &mut Measure)
        .unwrap();
    let input = id(&ui, "input");
    let caption = id(&ui, "caption");
    assert_eq!(ui.semantic_node(input).unwrap().labelled_by, Some(caption));
    // Input/geometry paths can update availability without a new description.
    ui.nodes.get_mut(&caption).unwrap().visible = false;
    assert_eq!(ui.semantic_node(input).unwrap().labelled_by, None);
    ui.nodes.get_mut(&caption).unwrap().visible = true;
    assert_eq!(ui.semantic_node(input).unwrap().labelled_by, Some(caption));
    // Text input synchronizes descriptions before ordinary preparation. A new
    // handle must resolve even when layout and the retained IDs did not change.
    runtime.update(|cx| entity.update(cx, |s, _| s.handle = AccessibilityHandle::new()));
    ui.text_input(&mut runtime, TextInputEvent::SelectAll, &mut Measure)
        .unwrap();
    assert_eq!(ui.semantic_node(input).unwrap().labelled_by, Some(caption));
    for mode in [1, 0, 2, 0, 3, 0, 4, 0, 5, 0] {
        runtime.update(|cx| entity.update(cx, |s, _| s.mode = mode));
        let result = ui.prepare(&mut runtime, [400., 400.], &mut Measure);
        if mode == 5 {
            assert!(matches!(result, Err(UiError::DuplicateKey(_))));
            assert_eq!(ui.semantics().count(), 0);
            continue;
        }
        result.unwrap();
        assert_eq!(
            ui.semantic_node(id(&ui, "input")).unwrap().labelled_by,
            (mode == 0).then(|| id(&ui, "caption"))
        );
    }
}
#[test]
fn set_selection_and_orientation_builders_reach_the_semantic_node() {
    struct Lists;
    impl View for Lists {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .child(
                    column()
                        .key("list")
                        .accessibility_role(SemanticRole::ListBox)
                        .accessibility_multiselectable(true)
                        .accessibility_orientation(Axis::Vertical)
                        .child(
                            label("Last")
                                .key("last")
                                .accessibility_role(SemanticRole::ListBoxOption)
                                .accessibility_position_in_set(8)
                                .accessibility_set_size(9),
                        ),
                )
                .child(row().key("tools").roving_focus(Axis::Horizontal))
                .child(
                    row()
                        .key("explicit")
                        .roving_focus(Axis::Horizontal)
                        .accessibility_orientation(Axis::Vertical),
                )
        }
    }
    let mut test = TestUi::with_measure([300, 200], Lists, Measure).unwrap();
    let list = test.semantics("list").unwrap().unwrap();
    assert!(list.multiselectable);
    assert_eq!(list.orientation, Some(Axis::Vertical));
    let last = test.semantics("last").unwrap().unwrap();
    assert!(!last.multiselectable);
    assert_eq!((last.position_in_set, last.set_size), (Some(8), Some(9)));
    for (key, axis) in [("tools", Axis::Horizontal), ("explicit", Axis::Vertical)] {
        let node = test.semantics(key).unwrap().unwrap();
        assert_eq!(node.orientation, Some(axis));
    }
}
