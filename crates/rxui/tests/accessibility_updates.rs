//! Incremental AccessKit updates against full rebuilds.
#![cfg(feature = "accessibility")]
use accesskit::{NodeId, TreeId};
use rxui::*;

struct Changes;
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

struct Measure;
impl TextMeasure for Measure {
    fn measure(&mut self, _: ElementId, r: TextRequest<'_>) -> Result<[f32; 2], UiError> {
        Ok([r.text.len() as f32 * 8., 20.])
    }
    fn supports_text_geometry(&self) -> bool {
        true
    }
    fn text_range_rects(
        &mut self,
        _: ElementId,
        _: TextRequest<'_>,
        range: std::ops::Range<usize>,
    ) -> Result<Option<Vec<Bounds>>, UiError> {
        Ok(Some(vec![Bounds {
            x: range.start as f32 * 8.,
            y: 0.,
            width: range.len() as f32 * 8.,
            height: 20.,
        }]))
    }
}
#[derive(Default)]
struct Mixed {
    rows: Vec<u32>,
    hidden: u32,
    text: String,
    links: bool,
    modal: bool,
    title: bool,
    handle: AccessibilityHandle,
}
impl View for Mixed {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let open = cx.listener(|_, _: &LinkEvent, _| {});
        let body = if self.links {
            rich_text([span("see "), link("docs", open.clone()), link("code", open)])
        } else {
            rich_text([span("see nothing")])
        };
        column()
            .fill_width()
            .fill_height()
            .children(self.title.then(|| {
                label("Title")
                    .key("title")
                    .accessibility_handle(self.handle.clone())
            }))
            .child(
                text_area(self.text.clone())
                    .key("area")
                    .height(60.)
                    .accessibility_labelled_by(self.handle.clone())
                    .on_change(cx.listener(|this: &mut Self, e: &TextChangeEvent, _| {
                        this.text = e.value.to_string()
                    })),
            )
            .child(body.key("body"))
            .child(
                column()
                    .key("list")
                    .height(90.)
                    .scroll_y()
                    .children(self.rows.iter().map(|i| {
                        row()
                            .key(*i)
                            .height(20.)
                            .accessibility_hidden(self.hidden % 7 == i % 7)
                            .child(label(format!("Row {i}")))
                            .child(button(
                                row().child(label(format!("Open {}", i + self.hidden % 2))),
                            ))
                    })),
            )
            .children(self.modal.then(|| modal(button("Confirm")).key("confirm")))
    }
}
#[test]
fn incremental_trees_match_full_rebuilds_while_elements_change_hide_and_scroll() {
    let mut runtime = Runtime::new();
    let root = runtime.update(|cx| {
        cx.new(|_| Mixed {
            rows: (0..20).collect(),
            text: "one\ntwo".into(),
            links: true,
            ..Default::default()
        })
    });
    let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
    let mut measure = Measure;
    let mut cache = AccessKitTree::new();
    let mut consumer: Option<accesskit_consumer::Tree> = None;
    let mut focus = NodeId(0);
    let (mut width, mut scale) = (300., 1.);
    let mut seed = 7u64;
    for step in 0..600 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let pick = |n: usize, shift: u32| ((seed >> shift) as usize) % n;
        match pick(12, 40) {
            0 => width = 200. + pick(200, 8) as f32,
            1 if step % 5 == 0 => scale = 1. + pick(2, 8) as f32,
            2 | 3 => {
                ui.scroll([20., 100.], [0., pick(90, 8) as f32 - 45.])
                    .unwrap();
            }
            4 => {
                let ids: Vec<_> = ui.elements().map(|e| e.id).collect();
                ui.focus(ids[pick(ids.len(), 8)]);
            }
            action => runtime.update(|cx| {
                root.update(cx, |this, _| match action {
                    5 if !this.rows.is_empty() => {
                        this.rows.remove(pick(this.rows.len(), 8));
                    }
                    6 => {
                        let at = pick(this.rows.len() + 1, 8);
                        this.rows.insert(at, 100 + step);
                    }
                    7 if !this.rows.is_empty() => {
                        let at = pick(this.rows.len(), 8);
                        this.rows.swap(0, at);
                    }
                    8 => this.hidden += 1,
                    9 => this.links = !this.links,
                    10 => this.modal = !this.modal,
                    11 => this.title = !this.title,
                    _ => {
                        let lines = ["a", "\n", "b\nc", ""];
                        this.text = format!("{}{}", this.text, lines[pick(4, 8)]);
                        if this.text.len() > 60 {
                            this.text.clear();
                        }
                    }
                })
            }),
        }
        ui.prepare(&mut runtime, [width, 300.], &mut measure)
            .unwrap();
        if let Some(update) = cache.update(&ui, "Test", scale).unwrap() {
            focus = update.focus;
            match &mut consumer {
                Some(tree) => tree.update_and_process_changes(update, &mut Changes),
                None => consumer = Some(accesskit_consumer::Tree::new(update, true)),
            }
        }
        assert!(cache.update(&ui, "Test", scale).unwrap().is_none());
        // Identities survive a reset, so a full rebuild is directly comparable.
        // Checking only some steps lets incremental state build up between them.
        if step % 4 != 0 {
            continue;
        }
        cache.reset();
        let full = cache.update(&ui, "Test", scale).unwrap().unwrap();
        assert_eq!(full.focus, focus, "step {step}");
        for (id, node) in full.nodes {
            let shown = consumer
                .as_ref()
                .unwrap()
                .state()
                .node_by_tree_local_id(id, TreeId::ROOT);
            assert_eq!(shown.expect("published").data(), &node, "step {step}");
        }
    }
}
#[test]
fn scrolling_and_adding_or_removing_an_element_reuse_unrelated_nodes() {
    struct Rows;
    impl View for Rows {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column().children((0..1000).map(|i| label(format!("Row {i}"))))
        }
    }
    struct Screen(Entity<Rows>, bool);
    impl View for Screen {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .child(
                    column()
                        .key("list")
                        .height(200.)
                        .scroll_y()
                        .child(self.0.clone()),
                )
                .children(self.1.then(|| label("Notice")))
        }
    }
    let mut runtime = Runtime::new();
    let root = runtime.update(|cx| {
        let rows = cx.new(|_| Rows);
        cx.new(|_| Screen(rows, false))
    });
    let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
    let mut cache = AccessKitTree::new();
    let mut built = |ui: &Ui<Screen>| {
        let before = cache.stats().built_nodes;
        assert!(cache.update(ui, "Test", 1.).unwrap().is_some());
        cache.stats().built_nodes - before
    };
    let size = [400.; 2];
    ui.prepare(&mut runtime, size, &mut Measure).unwrap();
    assert!(built(&ui) > 1000);
    for shown in [true, false] {
        runtime.update(|cx| root.update(cx, |this, _| this.1 = shown));
        ui.prepare(&mut runtime, size, &mut Measure).unwrap();
        assert!(built(&ui) < 10);
    }
    // The list, its content, and rows that entered or left the clip.
    ui.scroll([20., 100.], [0., 45.]).unwrap();
    ui.prepare(&mut runtime, size, &mut Measure).unwrap();
    assert!(built(&ui) < 12);
}
