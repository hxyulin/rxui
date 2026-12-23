//! Placement regressions for the adapter, above RXUI drawing's direct-raster tests.
use super::image_gpu_tests::{Page, pixels, read_pixel};
use super::*;
use crate::*;
use rxui_draw::{FramebufferOptions, wgpu};

fn target(graphics: &GraphicsContext) -> rxui_draw::Framebuffer {
    graphics
        .create_framebuffer(
            FramebufferOptions::new(64, 64)
                .format(wgpu::TextureFormat::Rgba8Unorm)
                .usage(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC),
        )
        .unwrap()
}
fn painter(graphics: &GraphicsContext) -> UiPainter {
    let mut painter = UiPainter::with_graphics(graphics);
    painter
        .fonts_mut()
        .load_font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf"))
        .unwrap();
    painter.set_sans_serif_family(Some(Arc::from("Source Sans 3")));
    painter
}
fn scene(origin: [f32; 2], opacity: f32) -> Element {
    stack().size(64., 64.).child(
        stack()
            .absolute()
            .left(origin[0])
            .top(origin[1])
            .size(56., 32.)
            .opacity(opacity)
            .child(
                label("ill MW")
                    .key("text")
                    .font_size(13.13)
                    .color([1.; 4])
                    .width(56.)
                    .height(32.),
            ),
    )
}
fn render(
    graphics: &GraphicsContext,
    target: &mut rxui_draw::Framebuffer,
    painter: &mut UiPainter,
    ui: &Ui<Page>,
    scale: f32,
) -> Vec<u8> {
    let texture = target.color_texture().unwrap().clone();
    let mut frame = target.begin_frame().unwrap();
    painter
        .compose(ui, &mut frame, scale, |frame, composed| {
            let mut pass = frame
                .render_pass()
                .clear_color(wgpu::Color::TRANSPARENT)
                .begin()?;
            composed.paint(&mut pass)
        })
        .unwrap();
    let read = read_pixel(graphics, &mut frame, &texture);
    pixels(graphics, &read, frame.finish().unwrap())
}
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn phased_ui_coverage_matches_placed_astrelis_and_reuses_integer_moves() {
    pollster::block_on(async {
        let graphics = GraphicsContext::headless().await.unwrap();
        let errors = graphics
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut target = target(&graphics);
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| cx.new(|_| Page(scene([4.125, 3.375], 1.))));
        let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
        let mut painter = painter(&graphics);
        let mut layout = None;
        for (scale, origin, changed) in [
            (1., [4.125, 3.375], true),
            (1., [5.125, 4.375], false),
            (1., [5.375, 4.625], true),
            (2., [5.375, 4.625], true),
            (2., [5.875, 5.125], false),
        ] {
            runtime.update(|cx| root.update(cx, |s, _| s.0 = scene(origin, 1.)));
            ui.prepare(&mut runtime, [64.; 2], &mut painter).unwrap();
            let id = ui
                .elements()
                .find(|e| e.key == Some(&Key::from("text")))
                .unwrap()
                .id;
            let before = painter.painter.text().stats().geometry_bytes;
            painter
                .prepare(&ui, &target.render_format(), scale)
                .unwrap();
            assert_eq!(
                painter.painter.text().stats().geometry_bytes > before,
                changed
            );
            let resource = &painter.texts[&id];
            let current = resource.prepared_layout.as_ref().unwrap().clone();
            if let Some(previous) = layout {
                assert!(Arc::ptr_eq(&previous, &current));
            }
            layout = Some(current.clone());
            assert_eq!(resource.raster_phase, Some(raster_phase(origin, scale)));
            let actual = render(&graphics, &mut target, &mut painter, &ui, scale);
            let reference = painter
                .painter
                .prepare_text(
                    &current,
                    TextRasterOptions::new()
                        .raster_scale(scale)
                        .physical_origin(origin.map(|v| v * scale)),
                )
                .unwrap();
            let texture = target.color_texture().unwrap().clone();
            let mut frame = target.begin_frame().unwrap();
            {
                let mut pass = frame
                    .render_pass()
                    .clear_color(wgpu::Color::TRANSPARENT)
                    .begin()
                    .unwrap();
                let mut paint = painter.painter.begin(&mut pass).unwrap();
                paint
                    .transformed(Transform2D::scale(scale, scale))
                    .unwrap()
                    .draw_text(&reference, TextDraw::new(origin).color([1.; 4]))
                    .unwrap();
            }
            let read = read_pixel(&graphics, &mut frame, &texture);
            let expected = pixels(&graphics, &read, frame.finish().unwrap());
            assert_eq!(actual, expected, "origin={origin:?}, scale={scale}");
        }
        assert!(errors.pop().await.is_none());
    });
}
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn phased_coverage_keeps_alignment_in_cropped_opacity_layers() {
    pollster::block_on(async {
        let graphics = GraphicsContext::headless().await.unwrap();
        let errors = graphics
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut target = target(&graphics);
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| cx.new(|_| Page(scene([4.375, 3.625], 1.))));
        let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
        let mut painter = painter(&graphics);
        for scale in [1., 2.] {
            runtime.update(|cx| root.update(cx, |s, _| s.0 = scene([4.375, 3.625], 1.)));
            ui.prepare(&mut runtime, [64.; 2], &mut painter).unwrap();
            painter
                .prepare(&ui, &target.render_format(), scale)
                .unwrap();
            let solid = render(&graphics, &mut target, &mut painter, &ui, scale);
            let before = painter.painter.text().stats().geometry_bytes;
            runtime.update(|cx| root.update(cx, |s, _| s.0 = scene([4.375, 3.625], 0.5)));
            ui.prepare(&mut runtime, [64.; 2], &mut painter).unwrap();
            painter
                .prepare(&ui, &target.render_format(), scale)
                .unwrap();
            let faded = render(&graphics, &mut target, &mut painter, &ui, scale);
            assert_eq!(painter.painter.text().stats().geometry_bytes, before);
            assert!(solid.iter().any(|v| *v > 128));
            assert!(
                solid
                    .iter()
                    .zip(faded)
                    .all(|(&a, b)| b.abs_diff((f32::from(a) * 0.5).round() as u8) <= 1)
            );
        }
        assert!(errors.pop().await.is_none());
    });
}
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn phased_chunks_placeholders_and_input_scroll_use_their_own_origins() {
    pollster::block_on(async {
        let graphics = GraphicsContext::headless().await.unwrap();
        let target = target(&graphics);
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| {
            cx.new(|_| {
                Page(
                    stack().size(64., 64.).child(
                        label("row\n".repeat(32))
                            .key("chunks")
                            .absolute()
                            .left(2.375)
                            .top(1.625)
                            .width(56.)
                            .height(700.)
                            .font_size(13.13),
                    ),
                )
            })
        });
        let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
        let mut painter = painter(&graphics);
        ui.prepare(&mut runtime, [64.; 2], &mut painter).unwrap();
        painter.prepare(&ui, &target.render_format(), 2.).unwrap();
        let id = ui
            .elements()
            .find(|e| e.key == Some(&Key::from("chunks")))
            .unwrap()
            .id;
        let origin = ui.text_origin(id, false).unwrap();
        let chunks = painter.texts[&id].chunks.as_ref().unwrap();
        assert!(chunks.list.len() > 1);
        for chunk in &chunks.list {
            // Chunks below the viewport wait for geometry until they approach it.
            assert_eq!(
                chunk.resource.raster_phase,
                (!chunk.resource.deferred)
                    .then(|| raster_phase([origin[0], origin[1] + chunk.top], 2.))
            );
        }
        // The second move preserves the base phase but reveals different chunks.
        // Their deferred phase preparation must still run.
        for top in [-200.125, -400.125] {
            runtime.update(|cx| {
                root.update(cx, |s, _| {
                    s.0 = stack().size(64., 64.).child(
                        label("row\n".repeat(32))
                            .key("chunks")
                            .absolute()
                            .left(2.375)
                            .top(top)
                            .width(56.)
                            .height(700.)
                            .font_size(13.13),
                    )
                })
            });
            ui.prepare(&mut runtime, [64.; 2], &mut painter).unwrap();
            painter.prepare(&ui, &target.render_format(), 2.).unwrap();
            let list = &painter.texts[&id].chunks.as_ref().unwrap().list;
            assert!(list.iter().any(|chunk| chunk.resource.deferred));
            let origin = ui.text_origin(id, false).unwrap();
            let clip = ui.ink_extent(id).unwrap().clip;
            for chunk in &painter.texts[&id].chunks.as_ref().unwrap().list {
                let origin = [origin[0], origin[1] + chunk.top];
                if chunk
                    .resource
                    .ink_bounds()
                    .is_some_and(|ink| ink_intersects(ink, origin, clip, 2.))
                {
                    assert_eq!(chunk.resource.raster_phase, Some(raster_phase(origin, 2.)));
                }
            }
        }
        runtime.update(|cx| {
            root.update(cx, |s, _| {
                s.0 = text_input("")
                    .key("input")
                    .placeholder("ill MW")
                    .absolute()
                    .left(2.375)
                    .top(1.625)
                    .width(32.)
                    .font_size(13.13)
            })
        });
        ui.prepare(&mut runtime, [64.; 2], &mut painter).unwrap();
        painter.prepare(&ui, &target.render_format(), 2.).unwrap();
        let id = ui
            .elements()
            .find(|e| e.key == Some(&Key::from("input")))
            .unwrap()
            .id;
        assert_eq!(
            painter.placeholders[&id].resource.raster_phase,
            Some(raster_phase(ui.text_origin(id, true).unwrap(), 2.))
        );
        runtime.update(|cx| {
            root.update(cx, |s, _| {
                s.0 = text_input("lots of fractional glyph advances here")
                    .key("input")
                    .width(32.)
                    .font_size(13.13)
            })
        });
        ui.prepare(&mut runtime, [64.; 2], &mut painter).unwrap();
        painter.prepare(&ui, &target.render_format(), 2.).unwrap();
        assert!(ui.focus(id));
        let key = ui.composition_key();
        let layout = painter.texts[&id].prepared_layout.as_ref().unwrap().clone();
        ui.text_input(
            &mut runtime,
            TextInputEvent::Move {
                movement: TextMovement::End,
                extend: false,
            },
            &mut painter,
        )
        .unwrap();
        assert_ne!(
            ui.composition_key(),
            key,
            "caret scrolling must invalidate the retained pass"
        );
        painter.prepare(&ui, &target.render_format(), 2.).unwrap();
        assert_eq!(
            painter.texts[&id].raster_phase,
            Some(raster_phase(ui.text_origin(id, false).unwrap(), 2.))
        );
        assert!(Arc::ptr_eq(
            &layout,
            painter.texts[&id].prepared_layout.as_ref().unwrap()
        ));
    });
}

#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn text_without_geometry_never_has_ink_in_its_clip_while_resizing_and_scrolling() {
    pollster::block_on(async {
        let graphics = GraphicsContext::headless().await.unwrap();
        let target = graphics
            .create_framebuffer(FramebufferOptions::new(64, 64))
            .unwrap();
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| {
            cx.new(|_| {
                Page(
                    column()
                        .fill_width()
                        .fill_height()
                        .scroll_y()
                        .children((0..200).map(|i| {
                            let text = label(format!("Áj Áj wrapped row {i}")).key(i);
                            match i % 5 {
                                // Ink reaches far outside these boxes.
                                0 => text.height(2.),
                                1 => text
                                    .height(1.)
                                    .text_shadow(TextShadow::new([0., 0., 0., 1.]).offset(0., 40.)),
                                2 => text.padding_y(60.),
                                _ => text,
                            }
                        }))
                        .child(label("chunked row\n".repeat(60)).key("chunks")),
                )
            })
        });
        let mut ui = Ui::new(&mut runtime, root).unwrap();
        let mut painter = painter(&graphics);
        let format = target.render_format();
        ui.prepare(&mut runtime, [64.; 2], &mut painter).unwrap();
        painter.prepare(&ui, &format, 2.).unwrap();
        let bytes = |painter: &mut UiPainter| painter.painter().text().stats().geometry_bytes;
        let first = bytes(&mut painter);
        let mut withheld = 0;
        for step in 0..60 {
            let width = 64. + (step % 7) as f32;
            ui.prepare(&mut runtime, [width, 64.], &mut painter)
                .unwrap();
            ui.scroll([8., 8.], [0., if step < 50 { 37.3 } else { 900. }])
                .unwrap();
            painter.prepare(&ui, &format, 2.).unwrap();
            painter.validate_resources(&ui, 2.).unwrap();
            let mut hidden = Vec::new();
            for (&id, text) in &painter.texts {
                let origin = ui.text_origin(id, false).unwrap();
                let clip = ui.ink_extent(id).unwrap().clip;
                let shadow = ui.text_shadow(id).map(|(shadow, _)| shadow);
                let mut check = |resource: &TextResource, top: f32| {
                    let origin = [origin[0], origin[1] + top];
                    if resource.deferred {
                        assert!(resource.prepared.is_none());
                        hidden.push((id, resource.prepared_layout.clone(), origin, clip, shadow));
                    } else {
                        assert!(resource.prepared.is_some());
                    }
                };
                match &text.chunks {
                    Some(chunks) => {
                        for chunk in &chunks.list {
                            check(&chunk.resource, chunk.top);
                        }
                    }
                    None => check(text, 0.),
                }
            }
            withheld += hidden.len();
            // Preparing every row here is slow, so check the geometry of some steps.
            if step % 6 != 0 {
                continue;
            }
            for (id, layout, origin, clip, shadow) in hidden {
                let layout = layout.unwrap_or_else(|| {
                    let Some(VisibleContent::Text(text)) = ui.visible_content(id) else {
                        panic!("text without a request")
                    };
                    match painter.interaction_layout(id, text.request).unwrap() {
                        Query::Single(layout, _) => layout,
                        Query::Chunked(_) => panic!("chunks keep their layouts"),
                    }
                });
                let text = painter
                    .painter()
                    .prepare_text(&layout, raster_options(origin, 2.))
                    .unwrap();
                let ink = text.ink_bounds().unwrap();
                assert!(!ink_intersects(ink, origin, clip, 2.));
                assert!(shadow.is_none_or(|s| !ink_intersects(ink, s.origin(origin), clip, 2.)));
            }
        }
        assert!(withheld > 60 * 150, "most rows are off screen: {withheld}");
        // A new width re-prepares the few visible rows, not all of them.
        let before = bytes(&mut painter);
        ui.prepare(&mut runtime, [90., 64.], &mut painter).unwrap();
        painter.prepare(&ui, &format, 2.).unwrap();
        assert!(bytes(&mut painter) - before <= first);
    });
}
