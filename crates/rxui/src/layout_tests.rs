use crate::*;
use taffy::prelude::*;
struct Page(Element);
impl View for Page {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        self.0.clone()
    }
}
use crate::FixedMeasure as Measure;
fn setup(element: Element) -> (Runtime, Entity<Page>, Ui) {
    let mut runtime = Runtime::new();
    let root = runtime.update(|cx| cx.new(|_| Page(element)));
    let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
    ui.prepare(&mut runtime, [800., 600.], &mut Measure)
        .unwrap();
    (runtime, root, ui)
}
fn keyed<'a>(ui: &'a Ui, key: &str) -> ElementInfo<'a> {
    ui.elements()
        .find(|e| e.key == Some(&Key::from(key)))
        .unwrap()
}
fn control(key: &str) -> Element {
    button(key)
        .key(key)
        .padding(0.)
        .border(0., [0.; 4])
        .size(80., 30.)
}
#[test]
fn stack_intrinsic_size_is_maximum_in_flow_extent_and_alignment_is_two_dimensional() {
    let (_, _, ui) = setup(
        stack()
            .key("stack")
            .padding(10.)
            .child(column().key("wide").size(120., 20.))
            .child(column().key("tall").size(40., 70.))
            .child(
                column()
                    .key("absolute")
                    .absolute()
                    .size(300., 400.)
                    .left(0.)
                    .top(0.),
            ),
    );
    assert_eq!(keyed(&ui, "stack").bounds.width, 140.);
    assert_eq!(keyed(&ui, "stack").bounds.height, 90.);
    assert_eq!(keyed(&ui, "wide").bounds.x, keyed(&ui, "tall").bounds.x);
    assert_eq!(keyed(&ui, "wide").bounds.y, keyed(&ui, "tall").bounds.y);
    let (_, _, centered) = setup(
        stack()
            .size(200., 100.)
            .align_items(AlignItems::CENTER)
            .justify_items(AlignItems::CENTER)
            .child(column().key("center").size(40., 20.))
            .child(
                column()
                    .key("corner")
                    .size(10., 10.)
                    .align_self(AlignSelf::END)
                    .justify_self(AlignSelf::END),
            ),
    );
    assert_eq!(
        keyed(&centered, "center").bounds,
        Bounds {
            x: 80.,
            y: 40.,
            width: 40.,
            height: 20.
        }
    );
    assert_eq!(keyed(&centered, "corner").bounds.x, 190.);
    assert_eq!(keyed(&centered, "corner").bounds.y, 90.);
}
#[test]
fn stack_places_component_wrappers_in_one_cell_and_live_children_reflow() {
    let mut runtime = Runtime::new();
    let child = runtime.update(|cx| cx.new(|_| Page(column().key("child").size(80., 40.))));
    let root = runtime.update(|cx| {
        cx.new(|_| {
            Page(
                stack()
                    .key("stack")
                    .child(child.clone())
                    .child(column().size(20., 60.)),
            )
        })
    });
    let mut ui = Ui::new(&mut runtime, root).unwrap();
    ui.prepare(&mut runtime, [800., 600.], &mut Measure)
        .unwrap();
    assert_eq!(keyed(&ui, "stack").bounds.width, 80.);
    assert_eq!(keyed(&ui, "stack").bounds.height, 60.);
    let id = keyed(&ui, "child").id;
    runtime.update(|cx| child.update(cx, |s, _| s.0 = column().key("child").size(100., 100.)));
    ui.prepare(&mut runtime, [800., 600.], &mut Measure)
        .unwrap();
    assert_eq!(keyed(&ui, "stack").bounds.width, 100.);
    assert_eq!(keyed(&ui, "stack").bounds.height, 100.);
    assert_eq!(keyed(&ui, "child").id, id);
}
#[test]
fn flex_percent_constraints_and_axis_spacing_forward_to_taffy() {
    let (_, _, ui) = setup(
        row()
            .size(300., 100.)
            .gap(10.)
            .child(column().key("sidebar").width(80.).fill_height())
            .child(
                column()
                    .key("body")
                    .flex_basis(0.)
                    .flex_grow(1.)
                    .min_width(0.)
                    .fill_height(),
            )
            .child(column().key("right").width_percent(0.2).fill_height()),
    );
    assert_eq!(keyed(&ui, "sidebar").bounds.width, 80.);
    assert_eq!(keyed(&ui, "right").bounds.width, 60.);
    assert_eq!(keyed(&ui, "body").bounds.width, 140.);
    let (_, _, ui) = setup(
        row().size(100., 100.).child(
            column()
                .key("shrink")
                .width(200.)
                .flex_shrink(1.)
                .min_width(0.)
                .max_height(40.)
                .height(100.),
        ),
    );
    assert_eq!(keyed(&ui, "shrink").bounds.width, 100.);
    assert_eq!(keyed(&ui, "shrink").bounds.height, 40.);
    let (_, _, ui) = setup(
        column()
            .key("box")
            .width(200.)
            .min_height(80.)
            .padding_x(12.)
            .padding_y(8.)
            .child(
                column()
                    .key("child")
                    .size(50., 20.)
                    .margin_x(3.)
                    .margin_y(4.),
            ),
    );
    assert_eq!(keyed(&ui, "child").bounds.x, 15.);
    assert_eq!(keyed(&ui, "child").bounds.y, 12.);
    assert_eq!(keyed(&ui, "box").bounds.height, 80.);
}
#[test]
fn positioned_children_anchor_and_stretch_without_claiming_flow_space() {
    let (_, _, ui) = setup(
        column()
            .size(200., 100.)
            .child(column().key("flow").size(30., 20.))
            .child(
                column()
                    .key("corner")
                    .absolute()
                    .size(40., 20.)
                    .top(8.)
                    .right(12.),
            )
            .child(column().key("stretch").absolute().inset(10.))
            .child(
                column()
                    .key("relative")
                    .relative()
                    .size(20., 20.)
                    .left(5.)
                    .top(4.),
            ),
    );
    assert_eq!(
        keyed(&ui, "corner").bounds,
        Bounds {
            x: 148.,
            y: 8.,
            width: 40.,
            height: 20.
        }
    );
    assert_eq!(
        keyed(&ui, "stretch").bounds,
        Bounds {
            x: 10.,
            y: 10.,
            width: 180.,
            height: 80.
        }
    );
    assert_eq!(keyed(&ui, "relative").bounds.y, 24.);
    assert_eq!(keyed(&ui, "relative").bounds.x, 5.);
}
#[test]
fn paint_z_changes_preserve_identity_geometry_tab_and_semantic_order_without_layout() {
    let description = |z| {
        stack()
            .size(100., 100.)
            .child(control("first").z_index(z))
            .child(control("second"))
    };
    let (mut runtime, root, mut ui) = setup(description(0));
    let first = keyed(&ui, "first").id;
    let second = keyed(&ui, "second").id;
    let geometry = keyed(&ui, "first").bounds;
    assert_eq!(ui.hit_test([10., 10.]), Some(second));
    assert!(ui.focus_next(false));
    assert_eq!(ui.focused_element(), Some(first));
    let stats = ui.stats();
    runtime.update(|cx| root.update(cx, |s, _| s.0 = description(5)));
    ui.prepare(&mut runtime, [800., 600.], &mut Measure)
        .unwrap();
    assert_eq!(ui.hit_test([10., 10.]), Some(first));
    assert_eq!(keyed(&ui, "first").bounds, geometry);
    assert_eq!(
        ui.elements()
            .filter(|e| e.key.is_some())
            .map(|e| e.id)
            .collect::<Vec<_>>(),
        [second, first]
    );
    assert_eq!(
        ui.semantics()
            .filter(|e| e.role == SemanticRole::Button)
            .map(|e| e.id)
            .collect::<Vec<_>>(),
        [first, second]
    );
    assert!(ui.focus_next(false));
    assert_eq!(ui.focused_element(), Some(second));
    assert_eq!(ui.stats().measurements, stats.measurements);
    assert_eq!(ui.stats().layout_passes, stats.layout_passes);
    assert_eq!(ui.stats().style_resolutions, stats.style_resolutions);
    runtime.update(|cx| root.update(cx, |s, _| s.0 = description(0)));
    ui.prepare(&mut runtime, [800., 600.], &mut Measure)
        .unwrap();
    assert_eq!(ui.hit_test([10., 10.]), Some(second));
}
#[test]
fn sibling_z_scopes_keep_subtrees_atomic_and_equal_z_uses_description_order() {
    let (_, _, ui) = setup(
        stack()
            .size(100., 100.)
            .child(stack().child(control("deep").z_index(100)).z_index(-1))
            .child(control("top")),
    );
    assert_eq!(ui.hit_test([5., 5.]), Some(keyed(&ui, "top").id));
}
#[test]
fn pointer_block_ignore_disabled_controls_and_clips_follow_paint_order() {
    let (_, _, blocked) = setup(
        stack()
            .size(100., 100.)
            .child(control("under"))
            .child(column().size(40., 30.).pointer_events(PointerEvents::Block)),
    );
    assert_eq!(blocked.hit_test([5., 5.]), None);
    assert_eq!(
        blocked.hit_test([50., 5.]),
        Some(keyed(&blocked, "under").id)
    );
    let (_, _, ignored) = setup(
        stack().size(100., 100.).child(control("under")).child(
            stack()
                .pointer_events(PointerEvents::None)
                .child(control("ignored")),
        ),
    );
    assert_eq!(
        ignored.hit_test([5., 5.]),
        Some(keyed(&ignored, "under").id)
    );
    let (_, _, disabled) = setup(
        stack()
            .size(100., 100.)
            .child(control("under"))
            .child(control("disabled").disabled(true)),
    );
    assert_eq!(disabled.hit_test([5., 5.]), None);
    let (_, _, clipped) = setup(
        stack().size(100., 100.).child(control("under")).child(
            column().size(20., 20.).clip().child(
                column()
                    .size(100., 100.)
                    .pointer_events(PointerEvents::Block),
            ),
        ),
    );
    assert_eq!(clipped.hit_test([10., 10.]), None);
    assert_eq!(
        clipped.hit_test([30., 10.]),
        Some(keyed(&clipped, "under").id)
    );
}
#[test]
fn inert_background_preserves_paint_and_geometry_but_releases_focus_capture_and_semantics() {
    let description = |inert| {
        stack()
            .size(200., 100.)
            .child(column().inert(inert).child(control("background")))
            .child(control("overlay").absolute().left(100.))
    };
    let (mut runtime, root, mut ui) = setup(description(false));
    let background = keyed(&ui, "background").id;
    let bounds = keyed(&ui, "background").bounds;
    ui.pointer(&mut runtime, PointerEvent::Pressed([5., 5.]))
        .unwrap();
    assert_eq!(ui.focused_element(), Some(background));
    runtime.update(|cx| root.update(cx, |s, _| s.0 = description(true)));
    ui.prepare(&mut runtime, [800., 600.], &mut Measure)
        .unwrap();
    assert_eq!(keyed(&ui, "background").id, background);
    assert_eq!(keyed(&ui, "background").bounds, bounds);
    assert!(keyed(&ui, "background").inert);
    assert!(!keyed(&ui, "background").pressed);
    assert_eq!(ui.focused_element(), None);
    assert!(!ui.semantics().any(|n| n.id == background));
    assert_eq!(ui.hit_test([5., 5.]), None);
    assert!(ui.focus_next(false));
    assert_eq!(ui.focused_element(), Some(keyed(&ui, "overlay").id));
    runtime.update(|cx| root.update(cx, |s, _| s.0 = description(false)));
    ui.prepare(&mut runtime, [800., 600.], &mut Measure)
        .unwrap();
    assert_eq!(ui.hit_test([5., 5.]), Some(background));
}
#[test]
fn inert_cancels_preedit_before_layout_and_rejects_later_edits() {
    struct Form {
        value: String,
        inert: bool,
    }
    impl View for Form {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column().inert(self.inert).child(
                text_input(self.value.clone())
                    .key("input")
                    .on_change(cx.listener(|s, e: &TextChangeEvent, _| s.value = e.value.clone())),
            )
        }
    }
    let mut runtime = Runtime::new();
    let root = runtime.update(|cx| {
        cx.new(|_| Form {
            value: "committed".into(),
            inert: false,
        })
    });
    let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
    ui.prepare(&mut runtime, [800., 600.], &mut Measure)
        .unwrap();
    ui.focus_next(false);
    let id = keyed(&ui, "input").id;
    ui.text_input(
        &mut runtime,
        TextInputEvent::Preedit {
            text: "long preedit".into(),
            cursor: Some((0, 0)),
        },
        &mut Measure,
    )
    .unwrap();
    runtime.update(|cx| root.update(cx, |s, _| s.inert = true));
    ui.prepare(&mut runtime, [800., 600.], &mut Measure)
        .unwrap();
    assert_eq!(keyed(&ui, "input").text, Some("committed"));
    assert_eq!(ui.focused_element(), None);
    assert!(
        !ui.text_input(
            &mut runtime,
            TextInputEvent::Insert("ignored".into()),
            &mut Measure
        )
        .unwrap()
    );
    assert_eq!(keyed(&ui, "input").id, id);
    assert!(ui.is_prepared());
}
#[test]
fn invalid_new_layout_values_fail_and_retry_without_discarding_working_nodes() {
    let (mut runtime, root, mut ui) = setup(column().key("root"));
    for invalid in [
        column().min_width(-1.),
        column().max_height(f32::NAN),
        column().flex_grow(-1.),
        column().left(f32::INFINITY),
        stack().layout(|s| s.grid_auto_rows = vec![taffy::prelude::length(f32::NAN)]),
    ] {
        runtime.update(|cx| root.update(cx, |s, _| s.0 = invalid));
        assert!(matches!(
            ui.prepare(&mut runtime, [800., 600.], &mut Measure),
            Err(UiError::InvalidStyle)
        ));
    }
    runtime.update(|cx| root.update(cx, |s, _| s.0 = column().key("root")));
    ui.prepare(&mut runtime, [800., 600.], &mut Measure)
        .unwrap();
}

#[test]
fn inertness_belongs_to_a_placement_even_when_child_state_is_shared() {
    let mut runtime = Runtime::new();
    let child = runtime.update(|cx| cx.new(|_| Page(control("shared"))));
    let blocked_root =
        runtime.update(|cx| cx.new(|_| Page(column().inert(true).child(child.clone()))));
    let live_root = runtime.update(|cx| cx.new(|_| Page(column().child(child.clone()))));
    let mut blocked = Ui::new(&mut runtime, blocked_root).unwrap();
    let mut live = Ui::new(&mut runtime, live_root).unwrap();
    blocked
        .prepare(&mut runtime, [800., 600.], &mut Measure)
        .unwrap();
    live.prepare(&mut runtime, [800., 600.], &mut Measure)
        .unwrap();
    assert_eq!(blocked.hit_test([5., 5.]), None);
    assert_eq!(live.hit_test([5., 5.]), Some(keyed(&live, "shared").id));
    assert!(!blocked.focus_next(false));
    assert!(live.focus_next(false));
    assert!(!blocked.semantics().any(|n| n.role == SemanticRole::Button));
    assert!(live.semantics().any(|n| n.role == SemanticRole::Button));
}

#[test]
fn natural_stack_in_a_column_centers_content_when_cross_axis_stretch_is_disabled() {
    let (_, _, ui) = setup(
        column().width(600.).child(
            stack()
                .key("stack")
                .align_self(AlignSelf::START)
                .padding(12.)
                .border(1., ThemeColor::Border)
                .child(column().key("background").size(280., 80.))
                .child(
                    label("Centered over content")
                        .key("caption")
                        .align_self(AlignSelf::CENTER)
                        .justify_self(AlignSelf::CENTER),
                ),
        ),
    );
    let background = keyed(&ui, "background").bounds;
    let caption = keyed(&ui, "caption").bounds;
    assert_eq!(keyed(&ui, "stack").bounds.width, 306.);
    assert_eq!(
        caption.x + caption.width / 2.,
        background.x + background.width / 2.
    );
    assert_eq!(
        caption.y + caption.height / 2.,
        background.y + background.height / 2.
    );
}

#[test]
fn opacity_is_local_paint_state_and_retains_geometry_measurement_and_interaction() {
    let description = |alpha| {
        column().key("group").opacity(alpha).child(
            button(label("Save").opacity(0.5))
                .key("button")
                .size(80., 30.),
        )
    };
    let (mut runtime, root, mut ui) = setup(description(0.5));
    let group = keyed(&ui, "group").id;
    let control = keyed(&ui, "button").id;
    assert!(ui.needs_composition());
    assert_eq!(keyed(&ui, "button").opacity, 1.);
    assert_eq!(keyed(&ui, "button").parent, Some(group));
    assert!(
        ui.elements()
            .any(|e| e.kind == ElementType::Label && e.opacity == 0.5 && e.parent == Some(control)),
        "button captions with opacity must retain their child group"
    );
    let stats = ui.stats();
    let bounds = keyed(&ui, "button").bounds;
    for alpha in [0., 0.75, 1.] {
        runtime.update(|cx| root.update(cx, |s, _| s.0 = description(alpha)));
        ui.prepare(&mut runtime, [800., 600.], &mut Measure)
            .unwrap();
        assert_eq!(keyed(&ui, "group").id, group);
        assert_eq!(keyed(&ui, "group").opacity, alpha);
        assert_eq!(keyed(&ui, "button").bounds, bounds);
        assert_eq!(ui.stats().layout_passes, stats.layout_passes);
        assert_eq!(ui.stats().measurements, stats.measurements);
        assert_eq!(ui.hit_test([5., 5.]), Some(control));
        assert!(ui.semantics().any(|e| e.id == control));
    }
    runtime.update(|cx| root.update(cx, |s, _| s.0 = column()));
    ui.prepare(&mut runtime, [800., 600.], &mut Measure)
        .unwrap();
    assert!(!ui.needs_composition());
}
#[test]
fn invalid_opacity_is_rejected_and_can_be_corrected() {
    let (mut runtime, root, mut ui) = setup(column());
    for opacity in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.01, 1.01] {
        runtime.update(|cx| root.update(cx, |s, _| s.0 = column().opacity(opacity)));
        assert!(matches!(
            ui.prepare(&mut runtime, [800., 600.], &mut Measure),
            Err(UiError::InvalidOpacity)
        ));
        runtime.update(|cx| root.update(cx, |s, _| s.0 = column().opacity(0.5)));
        ui.prepare(&mut runtime, [800., 600.], &mut Measure)
            .unwrap();
        assert!(ui.needs_composition());
    }
}

#[test]
fn overflow_inherits_updates_text_revision_and_preserves_editing_geometry() {
    let content = |overflow| {
        column()
            .text_overflow(overflow)
            .child(
                button("long caption")
                    .key("caption")
                    .padding_left(28.)
                    .padding_right(4.),
            )
            .child(text_input("editable").key("input"))
            .child(label("selectable").key("selectable").selectable(true))
    };
    let (mut runtime, root, mut ui) = setup(content(TextOverflow::Ellipsis));
    let caption = keyed(&ui, "caption");
    let revision = caption.text_revision;
    assert_eq!(caption.text_style.overflow, TextOverflow::Ellipsis);
    assert_eq!(
        caption.content_bounds.x - caption.bounds.x - caption.border[0],
        28.
    );
    assert_eq!(
        caption.bounds.width
            - caption.content_bounds.width
            - 28.
            - caption.border[0]
            - caption.border[2],
        4.
    );
    assert_eq!(keyed(&ui, "input").text_style.overflow, TextOverflow::Wrap);
    assert_eq!(
        keyed(&ui, "selectable").text_style.overflow,
        TextOverflow::Wrap
    );
    runtime.update(|cx| root.update(cx, |s, _| s.0 = content(TextOverflow::Wrap)));
    ui.prepare(&mut runtime, [800., 600.], &mut Measure)
        .unwrap();
    assert_eq!(
        keyed(&ui, "caption").text_style.overflow,
        TextOverflow::Wrap
    );
    assert!(keyed(&ui, "caption").text_revision > revision);
}
#[test]
fn font_features_inherit_per_tag_and_invalid_text_styles_are_rejected() {
    let content = |tabular| {
        column()
            .font_feature(*b"liga", 0)
            .font_feature(*b"zero", 1)
            .child(
                rich_text([
                    crate::span("took "),
                    crate::span("42").font_feature(*b"tnum", tabular),
                ])
                .key("text")
                .font_feature(*b"liga", 1),
            )
    };
    let (mut runtime, root, mut ui) = setup(content(1));
    let text = keyed(&ui, "text");
    let revision = text.text_revision;
    assert_eq!(text.text_style.features, [(*b"liga", 1), (*b"zero", 1)]);
    runtime.update(|cx| root.update(cx, |s, _| s.0 = content(0)));
    ui.prepare(&mut runtime, [800., 600.], &mut Measure)
        .unwrap();
    assert!(keyed(&ui, "text").text_revision > revision);
    for invalid in [
        label("a").font_feature([0; 4], 1),
        rich_text([crate::span("a").font_feature([0; 4], 1)]),
        label("a").text_overflow(TextOverflow::Lines(0)),
    ] {
        runtime.update(|cx| root.update(cx, |s, _| s.0 = column().child(invalid)));
        assert!(matches!(
            ui.prepare(&mut runtime, [800., 600.], &mut Measure),
            Err(UiError::InvalidStyle)
        ));
    }
}
#[test]
fn padded_scroll_container_clips_at_padding_box_and_scrolls_through_end_padding() {
    let handle = ScrollHandle::new();
    let (_, _, mut ui) = setup(
        row()
            .child(scrollbar(handle.clone(), Axis::Vertical).size(12., 100.))
            .child(
                column()
                    .key("viewport")
                    .size(200., 100.)
                    .padding(24.)
                    .border(2., [0.; 4])
                    .scroll_y()
                    .scroll_handle(handle)
                    .children(
                        (0..10)
                            .map(|i| column().key(format!("row{i}")).height(20.).focusable(true)),
                    ),
            ),
    );
    let viewport = keyed(&ui, "viewport");
    // Like a CSS scroll container, the end padding is reachable: 200 of rows plus
    // both paddings and borders, less the 100-unit box.
    assert_eq!(viewport.scroll_range[1], 200. + 48. + 4. - 100.);
    let scrollport = Bounds {
        x: 14.,
        y: 2.,
        width: 196.,
        height: 96.,
    };
    // Rows pass under the padding instead of vanishing at the content edge.
    assert_eq!(keyed(&ui, "row0").clip_bounds, scrollport);
    // The thumb spans the scrollport's share of the rows and both paddings.
    let bar = ui
        .elements()
        .find(|e| e.kind == ElementType::Scrollbar)
        .unwrap();
    let thumb = bar.range.unwrap().thumb_bounds.unwrap();
    assert!((thumb.height - 96. * 96. / 248.).abs() < 0.01, "{thumb:?}");
    assert!(ui.scroll([100., 50.], [0., 30.]).unwrap());
    let row = keyed(&ui, "row3");
    assert_eq!(row.bounds.y, 2. + 24. + 60. - 30.);
    assert_eq!(row.clip_bounds, scrollport);
    // Focus reveal keeps the padding between a revealed row and the edge.
    assert!(ui.focus_next(true));
    let last = keyed(&ui, "row9");
    assert_eq!(ui.focused_element(), Some(last.id));
    assert_eq!(last.bounds.y + last.bounds.height, 100. - 2. - 24.);
    for _ in 0..9 {
        assert!(ui.focus_next(true));
    }
    let first = keyed(&ui, "row0");
    assert_eq!(ui.focused_element(), Some(first.id));
    assert_eq!(first.bounds.y, 2. + 24.);
}
#[test]
fn clipping_elements_clip_descendants_but_not_their_own_shadow_or_ring() {
    let (_, _, ui) = setup(
        column().padding(40.).child(
            column()
                .key("surface")
                .size(100., 60.)
                .padding(8.)
                .clip()
                .shadow(BoxShadow::new([0., 0., 0., 0.5]).offset(0., 8.).blur(24.))
                .child(column().key("child").size(200., 200.)),
        ),
    );
    let surface = keyed(&ui, "surface");
    // The surface's own painting is clipped only by its ancestors, so the shadow
    // outside its box stays visible.
    let viewport = Bounds {
        x: 0.,
        y: 0.,
        width: 800.,
        height: 600.,
    };
    assert_eq!(surface.clip_bounds, viewport);
    let shadow = surface.paint.shadow.unwrap().extent(surface.bounds);
    assert_eq!(shadow.intersection(surface.clip_bounds), shadow);
    assert_eq!(keyed(&ui, "child").clip_bounds, surface.content_bounds);
}
#[test]
fn scroll_containers_shrink_along_their_scrolling_axis() {
    let tall = || column().key("content").size(100., 900.);
    let page = |scroll: Element| {
        column()
            .size(400., 300.)
            .child(column().key("header").height(50.))
            .child(scroll.key("scroll"))
    };
    let height = |scroll: Element| {
        let (_, _, ui) = setup(page(scroll));
        assert_eq!(keyed(&ui, "header").bounds.height, 50.);
        assert_eq!(keyed(&ui, "content").bounds.height, 900.);
        let e = keyed(&ui, "scroll");
        (e.bounds.height, e.scroll_range[1])
    };
    let scroll = || column().child(tall()).scroll_y();
    assert_eq!(height(scroll()), (250., 650.));
    assert_eq!(height(scroll().flex_grow(1.)), (250., 650.));
    assert_eq!(height(scroll().fill_height()), (250., 650.));
    // A stated size or factor stays, in either order of the builders.
    assert_eq!(height(scroll().height(280.)), (280., 620.));
    assert_eq!(height(scroll().flex_shrink(0.)), (900., 0.));
    assert_eq!(
        height(column().child(tall()).flex_shrink(0.).scroll_y()),
        (900., 0.)
    );
    assert_eq!(
        height(scroll().layout(|s| s.flex_shrink = 2.)),
        (250., 650.)
    );
}
#[test]
fn a_scroll_container_shrinks_only_in_a_parent_of_its_direction() {
    let page = |parent: Element| {
        parent
            .size(400., 300.)
            .child(column().key("other").size(300., 100.))
            .child(
                row()
                    .key("scroll")
                    .child(column().size(250., 400.))
                    .scroll_x(),
            )
    };
    let (mut runtime, root, mut ui) = setup(page(column()));
    assert_eq!(keyed(&ui, "scroll").bounds.height, 400.);
    for (parent, size) in [(row(), [100., 300.]), (column(), [400., 400.])] {
        runtime.update(|cx| root.update(cx, |p, _| p.0 = page(parent)));
        ui.prepare(&mut runtime, [800., 600.], &mut Measure)
            .unwrap();
        let b = keyed(&ui, "scroll").bounds;
        assert_eq!([b.width, b.height], size);
    }
}

/// Position and size of each keyed element, relative to nothing but the window.
fn placed<const N: usize>(root: Element, keys: [&str; N]) -> [[f32; 4]; N] {
    let (_, _, ui) = setup(root);
    keys.map(|key| {
        let b = keyed(&ui, key).bounds;
        [b.x, b.y, b.width, b.height]
    })
}
fn cell(key: &str) -> Element {
    column().key(key).size(40., 20.)
}

#[test]
fn a_wrapped_row_continues_on_the_next_line_with_its_own_gaps() {
    let tags = |container: Element| {
        placed(
            column()
                .align_items(AlignItems::START)
                .child(container.width(100.).children(["a", "b", "c"].map(cell))),
            ["a", "b", "c"],
        )
        .map(|[x, y, ..]| [x, y])
    };
    // Without wrapping, the last cell overflows the row.
    assert_eq!(tags(row()), [[0., 0.], [40., 0.], [80., 0.]]);
    assert_eq!(tags(row().wrap()), [[0., 0.], [40., 0.], [0., 20.]]);
    assert_eq!(tags(row().wrap().gap(4.)), [[0., 0.], [44., 0.], [0., 24.]]);
    assert_eq!(
        tags(row().wrap().column_gap(10.).row_gap(3.)),
        [[0., 0.], [50., 0.], [0., 23.]]
    );
    // Each one replaces only its half of an earlier gap.
    assert_eq!(
        tags(row().wrap().gap(4.).row_gap(9.)),
        [[0., 0.], [44., 0.], [0., 29.]]
    );
}

#[test]
fn a_wrapped_column_continues_beside_itself() {
    let cells = placed(
        row().align_items(AlignItems::START).child(
            column()
                .wrap()
                .height(50.)
                .row_gap(2.)
                .column_gap(7.)
                .children(["a", "b", "c"].map(cell)),
        ),
        ["a", "b", "c"],
    );
    assert_eq!(
        cells.map(|[x, y, ..]| [x, y]),
        [[0., 0.], [0., 22.], [47., 0.]]
    );
}

#[test]
fn one_sided_margins_and_paddings_leave_the_other_sides_unchanged() {
    // The bounds of `a` inside a box with `outer`, and those of its box.
    let inside = |outer: fn(Element) -> Element, inner: fn(Element) -> Element| {
        let [a, frame] = placed(
            column().align_items(AlignItems::START).child(
                outer(column().key("frame").align_items(AlignItems::START)).child(inner(cell("a"))),
            ),
            ["a", "frame"],
        );
        [a[0], a[1], frame[2], frame[3]]
    };
    let same: fn(Element) -> Element = |e| e;
    assert_eq!(inside(same, |e| e.margin_left(5.)), [5., 0., 45., 20.]);
    assert_eq!(inside(same, |e| e.margin_right(5.)), [0., 0., 45., 20.]);
    assert_eq!(inside(same, |e| e.margin_top(5.)), [0., 5., 40., 25.]);
    assert_eq!(inside(same, |e| e.margin_bottom(5.)), [0., 0., 40., 25.]);
    assert_eq!(
        inside(same, |e| e.margin(2.).margin_top(5.)),
        [2., 5., 44., 27.]
    );
    assert_eq!(inside(same, |e| e.margin_left(-6.)), [-6., 0., 34., 20.]);
    assert_eq!(inside(same, |e| e.margin_top(-6.)), [0., -6., 40., 14.]);
    assert_eq!(inside(|e| e.padding_top(5.), same), [0., 5., 40., 25.]);
    assert_eq!(inside(|e| e.padding_bottom(5.), same), [0., 0., 40., 25.]);
    assert_eq!(
        inside(|e| e.padding(2.).padding_bottom(5.), same),
        [2., 2., 44., 27.]
    );
}

#[test]
fn automatic_margins_take_the_free_space() {
    let in_row = |cell: Element| {
        placed(
            row()
                .size(200., 100.)
                .child(cell)
                .child(column().key("b").size(10., 10.)),
            ["a", "b"],
        )
        .map(|[x, y, ..]| [x, y])
    };
    assert_eq!(in_row(cell("a")), [[0., 0.], [40., 0.]]);
    assert_eq!(
        in_row(cell("a").margin_left_auto()),
        [[150., 0.], [190., 0.]]
    );
    assert_eq!(
        in_row(cell("a").margin_right_auto()),
        [[0., 0.], [190., 0.]]
    );
    assert_eq!(in_row(cell("a").margin_x_auto()), [[75., 0.], [190., 0.]]);
    assert_eq!(in_row(cell("a").margin_top_auto()), [[0., 80.], [40., 0.]]);
    assert_eq!(
        in_row(cell("a").margin_bottom_auto()),
        [[0., 0.], [40., 0.]]
    );
    assert_eq!(in_row(cell("a").margin_y_auto()), [[0., 40.], [40., 0.]]);
    // A later length replaces the automatic margin.
    assert_eq!(
        in_row(cell("a").margin_left_auto().margin_left(3.)),
        [[3., 0.], [43., 0.]]
    );

    let in_column = |cell: Element| {
        placed(
            column()
                .size(200., 100.)
                .child(cell)
                .child(column().key("b").size(10., 10.)),
            ["a", "b"],
        )
        .map(|[x, y, ..]| [x, y])
    };
    assert_eq!(
        in_column(cell("a").margin_top_auto()),
        [[0., 70.], [0., 90.]]
    );
    assert_eq!(
        in_column(cell("a").margin_bottom_auto()),
        [[0., 0.], [0., 90.]]
    );
    assert_eq!(in_column(cell("a").margin_x_auto()), [[80., 0.], [0., 20.]]);
}

#[test]
fn automatic_margins_replace_stretching() {
    let [stretched, centered] = placed(
        column()
            .width(200.)
            .child(column().key("stretched").child(cell("a")))
            .child(column().key("centered").margin_x_auto().child(cell("b"))),
        ["stretched", "centered"],
    );
    assert_eq!([stretched[0], stretched[2]], [0., 200.]);
    assert_eq!([centered[0], centered[2]], [80., 40.]);
}

#[test]
fn percentage_maximum_sizes_follow_the_containing_block() {
    let [a] = placed(
        column().size(200., 100.).child(
            cell("a")
                .size(400., 400.)
                .max_width_percent(0.5)
                .max_height_percent(0.25),
        ),
        ["a"],
    );
    assert_eq!(a, [0., 0., 100., 25.]);
    // A parent sized by its content has no height to take a fraction of.
    let [a] = placed(
        column().child(column().child(cell("a").max_height_percent(0.25))),
        ["a"],
    );
    assert_eq!(a[3], 20.);
}

#[test]
fn automatic_sizes_undo_earlier_ones() {
    let [a] = placed(
        column().width(200.).child(
            column()
                .key("a")
                .size(70., 70.)
                .width_auto()
                .height_auto()
                .child(cell("b")),
        ),
        ["a"],
    );
    assert_eq!(a, [0., 0., 200., 20.]);
    // They also replace the default size that the theme gives a control.
    let [default, content] = placed(
        column()
            .align_items(AlignItems::START)
            .child(text_input("a").key("default"))
            .child(text_input("a").key("content").width_auto().height_auto()),
        ["default", "content"],
    );
    let theme = Theme::default();
    let metrics = theme.sizes();
    assert_eq!(default[2..], [metrics.input_width, metrics.input_height]);
    assert_ne!(content[2], metrics.input_width);
    assert_ne!(content[3], metrics.input_height);
}

#[test]
fn controls_forward_their_layout_builders() {
    let bounds = |build: fn(ProgressBar) -> ProgressBar| {
        placed(
            row()
                .size(200., 100.)
                .child(build(progress_bar(Some(0.5)).key("bar").width(50.))),
            ["bar"],
        )[0]
    };
    let [x, y, _, height] = bounds(|b| b);
    assert_eq!([x, y], [0., 0.]);
    assert_eq!(bounds(|b| b.margin(3.))[..2], [3., 3.]);
    assert_eq!(bounds(|b| b.margin_x(3.))[..2], [3., 0.]);
    assert_eq!(bounds(|b| b.margin_y(3.))[..2], [0., 3.]);
    assert_eq!(bounds(|b| b.margin_left(-3.))[..2], [-3., 0.]);
    assert_eq!(bounds(|b| b.margin_top(3.))[..2], [0., 3.]);
    assert_eq!(bounds(|b| b.margin_left_auto())[0], 150.);
    assert_eq!(bounds(|b| b.margin_left_auto().margin_right(4.))[0], 146.);
    assert_eq!(bounds(|b| b.margin_right_auto())[0], 0.);
    assert_eq!(bounds(|b| b.margin_x_auto())[0], 75.);
    assert_eq!(bounds(|b| b.margin_top_auto())[1], 100. - height);
    assert_eq!(
        bounds(|b| b.margin_top_auto().margin_bottom(4.))[1],
        96. - height
    );
    assert_eq!(bounds(|b| b.margin_bottom_auto())[1], 0.);
    assert_eq!(bounds(|b| b.margin_y_auto())[1], (100. - height) / 2.);
    assert_eq!(bounds(|b| b.align_self(AlignSelf::END))[1], 100. - height);
    assert_eq!(bounds(|b| b.max_width(30.))[2], 30.);
    assert_eq!(bounds(|b| b.width_percent(0.75))[2], 150.);
    assert_eq!(
        bounds(|b| b.width(400.).min_width(0.).flex_shrink(1.))[2],
        200.
    );
}

/// A label whose text changes, in containers that measure it and ones that need not.
struct Changing {
    text: &'static str,
    parent: fn() -> Element,
    style: fn(Element) -> Element,
}
impl View for Changing {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let label = (self.style)(label(self.text).key("label"));
        row()
            .key("outer")
            .align_items(AlignItems::BASELINE)
            .child(
                (self.parent)()
                    .key("parent")
                    .children([label, column().key("next").size(30., 10.)]),
            )
            .child(crate::label("after").key("after"))
    }
}
/// Bounds and scroll ranges of all elements.
fn changing_bounds<M: TextMeasure>(test: &mut TestUi<Changing, M>) -> Vec<(Bounds, [f32; 2])> {
    test.prepare().unwrap();
    test.ui()
        .elements()
        .map(|e| (e.bounds, e.scroll_range))
        .collect()
}
#[test]
fn a_changed_text_gives_the_layout_of_a_new_tree() {
    let parents: [fn() -> Element; 5] = [
        row,
        column,
        || row().align_items(AlignItems::BASELINE),
        || row().width(50.),
        || row().layout(|s| s.display = taffy::Display::Grid),
    ];
    let styles: [fn(Element) -> Element; 7] = [
        |e| e,
        |e| e.size(52., 20.),
        |e| e.size(52., 20.).padding(4.),
        |e| e.size(52., 20.).flex_shrink(1.),
        |e| e.size(52., 20.).flex_grow(1.),
        |e| e.width(52.),
        |e| e.size(52., 20.).align_self(AlignItems::BASELINE),
    ];
    for (p, &parent) in parents.iter().enumerate() {
        for (s, &style) in styles.iter().enumerate() {
            for texts in [
                ["1", "a long text"],
                ["a long text", "1"],
                ["1", "1\n2\n3"],
                // As wide on one line, but not once wrapped, and the other way round.
                ["aa bb cc dd", "aaaaaaaa bb"],
                ["12.50", "73.18"],
            ] {
                let changing = |text| Changing {
                    text,
                    parent,
                    style,
                };
                let mut test =
                    TestUi::with_measure([400, 200], changing(texts[0]), Measure).unwrap();
                changing_bounds(&mut test);
                let root = test.entity().clone();
                test.runtime()
                    .update(|cx| root.update(cx, |view, _| view.text = texts[1]));
                let changed = changing_bounds(&mut test);
                let mut fresh =
                    TestUi::with_measure([400, 200], changing(texts[1]), Measure).unwrap();
                assert_eq!(
                    changed,
                    changing_bounds(&mut fresh),
                    "parent {p}, style {s}, {texts:?}"
                );
                // The label keeps what it measured for the old text, if anything.
                let grid = parents[4];
                for test in [&mut test, &mut fresh] {
                    let root = test.entity().clone();
                    test.runtime()
                        .update(|cx| root.update(cx, |view, _| view.parent = grid));
                }
                assert_eq!(
                    changing_bounds(&mut test),
                    changing_bounds(&mut fresh),
                    "to a grid, from parent {p}, style {s}, {texts:?}"
                );
            }
        }
    }
}
#[test]
fn a_new_text_that_fits_a_fixed_size_needs_no_layout() {
    let style: fn(Element) -> Element = |e| e.size(52., 20.);
    let view = Changing {
        text: "1",
        parent: row,
        style,
    };
    let mut test = TestUi::with_measure([400, 200], view, Measure).unwrap();
    test.prepare().unwrap();
    let before = test.ui().stats();
    let root = test.entity().clone();
    test.runtime()
        .update(|cx| root.update(cx, |view, _| view.text = "123456"));
    test.prepare().unwrap();
    let after = test.ui().stats();
    assert_eq!(after.layout_passes, before.layout_passes);
    assert!(after.component_evaluations > before.component_evaluations);
}

fn change<M: TextMeasure>(test: &mut TestUi<Changing, M>, change: impl FnOnce(&mut Changing)) {
    let root = test.entity().clone();
    test.runtime()
        .update(|cx| root.update(cx, |view, _| change(view)));
}
#[test]
fn a_new_text_with_the_old_size_needs_no_layout() {
    let parents: [fn() -> Element; 4] = [
        row,
        column,
        || row().align_items(AlignItems::BASELINE),
        || row().layout(|s| s.display = taffy::Display::Grid),
    ];
    for (p, &parent) in parents.iter().enumerate() {
        let view = Changing {
            text: "12.50",
            parent,
            style: |e| e,
        };
        let mut test = TestUi::with_measure([400, 200], view, Measure).unwrap();
        test.prepare().unwrap();
        for text in ["73.18", "20.04"] {
            let before = test.ui().stats();
            change(&mut test, |view| view.text = text);
            test.prepare().unwrap();
            let after = test.ui().stats();
            assert_eq!(after.layout_passes, before.layout_passes, "parent {p}");
        }
        let before = test.ui().stats();
        change(&mut test, |view| view.text = "120.04");
        test.prepare().unwrap();
        assert!(test.ui().stats().layout_passes > before.layout_passes);
    }
}
#[test]
fn a_stretched_label_needs_layout_only_for_a_new_height() {
    let view = Changing {
        text: "1",
        parent: || column().width(50.),
        style: |e| e,
    };
    let mut test = TestUi::with_measure([400, 200], view, Measure).unwrap();
    test.prepare().unwrap();
    // Several equal answers in a row must not lose what layout depends on.
    for text in ["2", "3", "4"] {
        change(&mut test, |view| view.text = text);
        test.prepare().unwrap();
    }
    change(&mut test, |view| view.text = "a text of some lines");
    let changed = changing_bounds(&mut test);
    let view = Changing {
        text: "a text of some lines",
        parent: || column().width(50.),
        style: |e| e,
    };
    let mut fresh = TestUi::with_measure([400, 200], view, Measure).unwrap();
    assert_eq!(changed, changing_bounds(&mut fresh));
}
#[test]
fn a_new_text_in_a_given_width_needs_layout_only_for_a_new_height() {
    let view = Changing {
        text: "1",
        parent: row,
        style: |e| e.width(52.),
    };
    let mut test = TestUi::with_measure([400, 200], view, Measure).unwrap();
    test.prepare().unwrap();
    let before = test.ui().stats().layout_passes;
    change(&mut test, |view| view.text = "12.50");
    test.prepare().unwrap();
    assert_eq!(test.ui().stats().layout_passes, before);
    change(&mut test, |view| view.text = "1\n2");
    test.prepare().unwrap();
    assert!(test.ui().stats().layout_passes > before);
}
/// Baselines and wrapping that depend on the text, which `FixedMeasure` does not have.
struct Uneven;
impl TextMeasure for Uneven {
    fn measure(&mut self, _: ElementId, request: TextRequest<'_>) -> Result<[f32; 2], UiError> {
        let columns = match request.width {
            crate::TextWidth::MinContent => 1,
            crate::TextWidth::MaxContent => usize::MAX,
            crate::TextWidth::Available(width) => ((width / 8.) as usize).max(1),
        };
        let (mut width, mut lines) = (0, 0);
        for line in request.text.split('\n') {
            let mut used = 0;
            lines += 1;
            for word in line.split(' ') {
                let next = if used == 0 {
                    word.len()
                } else {
                    used + 1 + word.len()
                };
                if used > 0 && next > columns {
                    lines += 1;
                    used = word.len();
                } else {
                    used = next;
                }
                width = width.max(used);
            }
        }
        Ok([width as f32 * 8., lines as f32 * request.font_size])
    }
    fn text_baseline(
        &mut self,
        _: ElementId,
        request: TextRequest<'_>,
    ) -> Result<Option<f32>, UiError> {
        let descender = if request.text.contains('g') { 6. } else { 3. };
        Ok(Some(request.font_size - descender))
    }
}
#[test]
fn a_new_text_changes_the_scroll_range_and_baseline_of_a_fixed_label() {
    let scroll: fn() -> Element = || column().size(100., 50.).scroll();
    let baseline: fn() -> Element = || row().align_items(AlignItems::BASELINE);
    let fixed: fn(Element) -> Element = |e| e.size(52., 20.);
    let width: fn(Element) -> Element = |e| e.width(52.);
    for (parent, style, texts) in [
        (scroll, fixed, ["1", "1\n2\n3\n4\n5\n6"]),
        (scroll, fixed, ["1\n2\n3\n4\n5\n6", "1"]),
        (scroll, width, ["1", "a_word_wider_than_its_label"]),
        (baseline, fixed, ["a", "g"]),
    ] {
        let view = |text| Changing {
            text,
            parent,
            style,
        };
        let mut test = TestUi::with_measure([400, 200], view(texts[0]), Uneven).unwrap();
        let before = changing_bounds(&mut test);
        change(&mut test, |view| view.text = texts[1]);
        let mut fresh = TestUi::with_measure([400, 200], view(texts[1]), Uneven).unwrap();
        let after = changing_bounds(&mut fresh);
        assert_ne!(before, after, "{texts:?}");
        assert_eq!(changing_bounds(&mut test), after, "{texts:?}");
    }
}
#[test]
fn an_invalid_size_of_a_new_text_is_an_error_in_a_fixed_size() {
    struct Invalid(f32);
    impl TextMeasure for Invalid {
        fn measure(&mut self, _: ElementId, _: TextRequest<'_>) -> Result<[f32; 2], UiError> {
            Ok([self.0, 8.])
        }
    }
    for invalid in [f32::NAN, -5.] {
        let view = Changing {
            text: "1",
            parent: row,
            style: |e| e.size(52., 20.),
        };
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| cx.new(|_| view));
        let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
        ui.prepare(&mut runtime, [400., 200.], &mut Measure)
            .unwrap();
        runtime.update(|cx| root.update(cx, |view, _| view.text = "2"));
        let result = ui.prepare(&mut runtime, [400., 200.], &mut Invalid(invalid));
        assert!(matches!(result, Err(UiError::InvalidGeometry)));
    }
}
/// Fails or unwinds once.
struct Faulty(Option<bool>);
impl TextMeasure for Faulty {
    fn measure(&mut self, id: ElementId, request: TextRequest<'_>) -> Result<[f32; 2], UiError> {
        match self.0 {
            Some(true) => {
                self.0 = None;
                panic!("measurer")
            }
            Some(false) => Err(UiError::InvalidGeometry),
            None => Measure.measure(id, request),
        }
    }
}
#[test]
fn a_text_change_survives_a_measurer_that_fails_or_unwinds() {
    let view = |text| Changing {
        text,
        parent: row,
        style: |e| e,
    };
    let mut fresh = TestUi::with_measure([400, 200], view("a long text"), Measure).unwrap();
    let expected = changing_bounds(&mut fresh);
    for unwinds in [true, false] {
        for prepared in [true, false] {
            let mut runtime = Runtime::new();
            let root = runtime.update(|cx| cx.new(|_| view("1")));
            let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
            if prepared {
                ui.prepare(&mut runtime, [400., 200.], &mut Measure)
                    .unwrap();
            }
            runtime.update(|cx| root.update(cx, |view, _| view.text = "a long text"));
            let mut faulty = Faulty(Some(unwinds));
            let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                ui.prepare(&mut runtime, [400., 200.], &mut faulty)
            }));
            assert!(!matches!(failed, Ok(Ok(_))));
            ui.prepare(&mut runtime, [400., 200.], &mut Measure)
                .unwrap();
            let actual: Vec<_> = ui.elements().map(|e| (e.bounds, e.scroll_range)).collect();
            // `FixedMeasure` has the baseline that `Faulty` lacks.
            assert_eq!(actual.len(), expected.len());
            assert_eq!(actual, expected, "unwinds {unwinds}, prepared {prepared}");
        }
    }
}
/// Changes that reach layout in different ways, in a fixed pseudorandom order.
#[test]
fn mixed_changes_give_the_layout_of_a_new_tree() {
    let texts = [
        "12.50",
        "73.18",
        "a b c",
        "aaa bb c d",
        "1",
        "1\n2",
        "aa bb cc",
        "g",
        "a_long_word g",
        "",
    ];
    let parents: [fn() -> Element; 10] = [
        row,
        column,
        || column().size(60., 40.).scroll(),
        || row().size(60., 40.).scroll(),
        || row().width(70.).wrap(),
        || column().fill_width().height(30.),
        || row().layout(|s| s.display = taffy::Display::None),
        || column().width(50.),
        || row().align_items(AlignItems::BASELINE),
        || row().layout(|s| s.display = taffy::Display::Grid),
    ];
    let styles: [fn(Element) -> Element; 14] = [
        |e| e.size(52., 20.).padding(4.),
        |e| e.size(52., 20.).max_width(30.),
        |e| e.width_percent(0.5),
        |e| e.max_width(40.),
        |e| e.size(20., 20.).absolute(),
        |e| e.size(52., 20.).align_self(AlignItems::BASELINE),
        |e| e.size(52., 40.).flex_grow(1.),
        |e| e,
        |e| e.size(52., 20.),
        |e| e.width(52.),
        |e| e.width(52.).flex_shrink(1.),
        |e| e.height(24.),
        |e| e.font_size(20.),
        |e| e.flex_shrink(1.).flex_basis(30.),
    ];
    let mut seed = 7_u32;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) as usize % n
    };
    let mut now = [0; 4];
    let view = |now: [usize; 4]| Changing {
        text: texts[now[0]],
        parent: parents[now[1]],
        style: styles[now[2]],
    };
    let size = |now: [usize; 4]| [400 - 45 * now[3] as u32, 200];
    let mut test = TestUi::with_measure(size(now), view(now), Uneven).unwrap();
    changing_bounds(&mut test);
    for step in 0..4_000 {
        // Mostly texts, and several changes at once now and then.
        for _ in 0..=next(3) / 2 {
            match next(8) {
                0 => now[1] = next(parents.len()),
                1 => now[2] = next(styles.len()),
                2 | 3 => now[3] = next(9),
                _ => now[0] = next(texts.len()),
            }
        }
        change(&mut test, |v| *v = view(now));
        test.resize(size(now));
        let changed = changing_bounds(&mut test);
        let mut fresh = TestUi::with_measure(size(now), view(now), Uneven).unwrap();
        assert_eq!(changed, changing_bounds(&mut fresh), "step {step}, {now:?}");
    }
}
