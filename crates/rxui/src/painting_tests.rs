#[test]
fn a_custom_element_measures_and_lays_text_out_as_a_label() {
    use crate::*;
    const TEXT: &str = "a caption that wraps over a few lines";
    #[derive(PartialEq)]
    struct Caption;
    impl CustomElement for Caption {
        type State = ();
        fn measure(&self, mut request: CustomMeasure<'_>) -> [f32; 2] {
            let title = request.measure_text(TEXT, request.text_width()).size;
            let unit =
                request.measure_text_with("ms", TextWidth::MaxContent, 9., &TextStyle::default());
            assert!(unit.size[0] > 0. && unit.size[1] < title[1]);
            title
        }
        fn baseline(&self, size: [f32; 2], mut request: CustomMeasure<'_>) -> Option<f32> {
            request
                .measure_text(TEXT, TextWidth::Available(size[0]))
                .baseline
        }
    }
    struct Page {
        size: f32,
        overflow: TextOverflow,
    }
    impl View for Page {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .width(130.)
                .font_size(self.size)
                .font_family("Alias")
                .line_height(1.7)
                .text_overflow(self.overflow)
                .text_align(TextAlign::Center)
                .child(label(TEXT).key("label"))
                .child(custom(Caption).key("custom"))
        }
    }
    let font = include_bytes!("../tests/fonts/SourceSans3-Regular.otf").as_slice();
    let page = Page {
        size: 17.,
        overflow: TextOverflow::Wrap,
    };
    let mut test = TestUi::with_fonts([400, 400], page, &[font]).unwrap();
    test.painter_mut().map_family("Alias", "Source Sans 3");
    for (size, overflow) in [
        (17., TextOverflow::Wrap),
        (21., TextOverflow::Wrap),
        (21., TextOverflow::Lines(2)),
        (21., TextOverflow::EllipsisMiddle),
    ] {
        let page = test.entity().clone();
        test.runtime().update(|cx| {
            page.update(cx, |page, _| *page = Page { size, overflow });
        });
        let label = test.element("label").unwrap().unwrap().bounds;
        let bounds = test.element("custom").unwrap().unwrap().bounds;
        assert_eq!([bounds.width, bounds.height], [label.width, label.height]);
        let (_, ui, painter) = test.parts();
        let element = ui
            .elements()
            .find(|e| e.key == Some(&"custom".into()))
            .unwrap();
        let format = RenderFormat::color(wgpu::TextureFormat::Rgba8Unorm, 1);
        let mut cx = CustomPrepare {
            device: painter.graphics.device(),
            queue: painter.graphics.queue(),
            painter: &mut painter.painter,
            fonts: &mut painter.fonts,
            format: &format,
            raster_scale: 1.,
            families: &painter.families,
        };
        let width = TextWidth::Available(element.content_bounds.width);
        let layout = cx
            .layout_text(TEXT, width, element.font_size, element.text_style)
            .unwrap();
        assert!((layout.size()[1] - bounds.height).abs() <= 1.);
        let style = cx.text_style(element.font_size, element.text_style);
        assert_eq!(
            style.family,
            rxui_draw::FontFamily::Named("Source Sans 3".into())
        );
        assert_eq!(layout.style(), &style);
    }
}
#[test]
fn a_baseline_row_aligns_the_text_that_is_painted() {
    use crate::*;
    struct Row;
    impl View for Row {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            let rows = (0..40).map(|i| format!("row {i}")).collect::<Vec<_>>();
            row()
                .align_items(taffy::AlignItems::BASELINE)
                .child(label("Large").font_size(32.))
                .child(label("small").font_size(12.).line_height(2.))
                .child(label("framed").padding(9.).border(2., ThemeColor::Accent))
                .child(label("two lines of text").font_size(15.).width(60.))
                .child(rich_text([span("rich "), span("big").font_size(24.)]))
                .child(button("Tall").height(70.))
                .child(text_input("value").width(60.))
                .child(
                    text_area(rows.join("\n"))
                        .font_size(18.)
                        .width(80.)
                        .height(90.),
                )
                .child(text_input("").placeholder("Empty").width(60.))
                .child(column().padding(5.).child(label("nested").font_size(9.)))
        }
    }
    let font = include_bytes!("../tests/fonts/SourceSans3-Regular.otf").as_slice();
    let mut test = TestUi::with_fonts([900, 300], Row, &[font]).unwrap();
    test.prepare().unwrap();
    let (_, ui, painter) = test.parts();
    let mut baselines = Vec::new();
    for id in ui.painting_ids().to_vec() {
        let (request, placeholder) = match ui.placeholder_request(id) {
            Some(request) => (request, true),
            None => match ui.visible_content(id) {
                Some(VisibleContent::Text(text)) => (text.request, false),
                _ => continue,
            },
        };
        let mut resource = super::TextResource::default();
        let layout = resource
            .layout(&mut painter.fonts, &painter.families, request)
            .unwrap();
        let top = ui.text_origin(id, placeholder).unwrap()[1];
        baselines.push((request.text, top + layout.lines()[0].baseline));
    }
    assert_eq!(baselines.len(), 10);
    for (text, baseline) in &baselines {
        // Layout rounds boxes to whole units.
        assert!(
            (baseline - baselines[0].1).abs() <= 1.,
            "{text}: {baselines:?}"
        );
    }
}
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn narrow_tree_paints_one_line_and_clips_fractional_scroll_at_both_edges() {
    use super::image_gpu_tests::pixels;
    use crate::*;
    struct Tree(ScrollHandle);
    impl View for Tree {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column().fill_width().fill_height().padding(7.).child(
                virtual_list(100, 24., &self.0, cx, |index| {
                    button(format!("▾ {index}: a long undo history description"))
                        .font_size(12.5)
                        .padding_y(0.)
                        .padding_left(48.)
                        .padding_right(12.)
                        .text_overflow(TextOverflow::Ellipsis)
                })
                .fill_width()
                .fill_height(),
            )
        }
    }
    pollster::block_on(async {
        let graphics = GraphicsContext::headless().await.unwrap();
        let mut painter = UiPainter::with_graphics(&graphics);
        painter
            .register_font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf").as_slice())
            .unwrap();
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| cx.new(|_| Tree(ScrollHandle::new())));
        let mut ui = Ui::new(&mut runtime, root).unwrap();
        for [width, height] in [[180, 116], [320, 164], [100, 92]] {
            let mut target =
                graphics
                    .create_framebuffer(FramebufferOptions::new(width, height).usage(
                        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                    ))
                    .unwrap();
            let size = [width as f32, height as f32];
            ui.prepare(&mut runtime, size, &mut painter).unwrap();
            let viewport = ui.semantics().find(|n| n.scroll_range[1] > 0.).unwrap().id;
            for y in [0., 11.5, 100_000.] {
                ui.semantic_action(
                    &mut runtime,
                    SemanticAction::Scroll {
                        target: viewport,
                        offset: [0., y],
                    },
                    &mut painter,
                )
                .unwrap();
                ui.prepare(&mut runtime, size, &mut painter).unwrap();
                painter.prepare(&ui, &target.render_format(), 1.).unwrap();
                for e in ui.elements().filter(|e| e.kind == ElementType::Button) {
                    let shown = e.bounds.intersection(e.clip_bounds);
                    let Some(layout) = &painter.texts[&e.id].prepared_layout else {
                        assert!(shown.height <= 0., "a visible row has no layout");
                        continue;
                    };
                    assert_eq!(layout.lines().len(), 1);
                    assert!(
                        layout.text().ends_with('…')
                            || layout.text() == e.text.unwrap()
                            || layout.text().is_empty()
                    );
                    assert!(layout.size()[0] <= e.content_bounds.width + 0.01);
                    assert!(layout.size()[1] <= e.content_bounds.height);
                }
                let texture = target.color_texture().unwrap().clone();
                let mut frame = target.begin_frame().unwrap();
                {
                    let mut pass = frame
                        .render_pass()
                        .clear_color(wgpu::Color::BLACK)
                        .begin()
                        .unwrap();
                    painter.paint(&ui, &mut pass, 1.).unwrap();
                }
                let stride = (width * 4).div_ceil(256) * 256;
                let buffer = graphics.device().create_buffer(&wgpu::BufferDescriptor {
                    label: Some("tree readback"),
                    size: u64::from(stride * height),
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                });
                frame.encoder().copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo {
                        texture: &texture,
                        mip_level: 0,
                        origin: Default::default(),
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyBufferInfo {
                        buffer: &buffer,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(stride),
                            rows_per_image: Some(height),
                        },
                    },
                    texture.size(),
                );
                let bytes = pixels(&graphics, &buffer, frame.finish().unwrap());
                for py in 0..height {
                    for px in 0..width {
                        if py < 7 || py >= height - 7 || px < 7 || px >= width - 7 {
                            let at = (py * stride + px * 4) as usize;
                            assert_eq!(
                                &bytes[at..at + 4],
                                &[0, 0, 0, 255],
                                "outside viewport at {px},{py}"
                            );
                        }
                    }
                }
            }
        }
    });
}
#[test]
fn ellipsis_uses_one_grapheme_safe_line_and_matching_measurement() {
    use unicode_segmentation::UnicodeSegmentation;
    let mut fonts = TextSystem::new();
    fonts
        .load_font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf"))
        .unwrap();
    let families = FamilyMap::default();
    let style = crate::TextStyle {
        overflow: crate::TextOverflow::Ellipsis,
        ..Default::default()
    };
    let mut resource = TextResource::default();
    for text in [
        "long undo history with many words",
        "e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}",
        "first\nsecond",
        "first\r\nsecond",
    ] {
        for width in [0., 5., 24., 60., 300.] {
            let request = TextRequest {
                text,
                font_size: 14.,
                width: TextWidth::Available(width),
                single_line: false,
                style: &style,
                spans: &[],
                revision: 1,
            };
            let size = resource.measure(&mut fonts, &families, request).unwrap();
            let layout = resource.layout(&mut fonts, &families, request).unwrap();
            assert_eq!(size, layout.size());
            assert!(layout.lines().len() <= 1, "{:?}", layout.text());
            assert!(size[0] <= width + 0.01, "{size:?} at {width}");
            let shown = layout.text();
            if shown != text && !shown.is_empty() {
                assert!(shown.ends_with('…'));
                let prefix = shown.strip_suffix('…').unwrap();
                assert!(
                    text.grapheme_indices(true)
                        .map(|(i, _)| i)
                        .chain(std::iter::once(text.len()))
                        .any(|i| i == prefix.len())
                );
            }
        }
    }
    let text = "e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}";
    let spans = [crate::ResolvedSpan {
        range: 0..text.len(),
        family: None,
        weight: Some(crate::FontWeight::BOLD),
        style: None,
        font_size: Some(16.),
        features: Vec::new(),
        color: None,
        underline: false,
        strikethrough: false,
    }];
    let request = TextRequest {
        text,
        font_size: 14.,
        width: TextWidth::Available(30.),
        single_line: false,
        style: &style,
        spans: &spans,
        revision: 1,
    };
    let layout = resource.layout(&mut fonts, &families, request).unwrap();
    assert!(layout.text().ends_with('…'));
    assert!(layout.size()[0] <= 30.);
    let request = TextRequest {
        text: "a long wrapped caption",
        font_size: 14.,
        width: TextWidth::Available(40.),
        single_line: false,
        style: &style,
        spans: &[],
        revision: 1,
    };
    let short = resource.layout(&mut fonts, &families, request).unwrap();
    assert!(short.text().ends_with('…'));
    let wide = resource
        .layout(
            &mut fonts,
            &families,
            TextRequest {
                width: TextWidth::Available(400.),
                ..request
            },
        )
        .unwrap();
    assert_eq!(wide.text(), request.text);
    let wrapped = crate::TextStyle::default();
    let layout = resource
        .layout(
            &mut fonts,
            &families,
            TextRequest {
                style: &wrapped,
                ..request
            },
        )
        .unwrap();
    assert!(layout.lines().len() > 1);
}

use super::*;
use crate::View;
use crate::{IntoElement, Runtime, ViewContext, column, label};
use rxui_draw::{FramebufferOptions, wgpu};

struct TextView {
    text: String,
    color: crate::Color,
}
impl View for TextView {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        label(self.text.clone()).color(self.color).padding(10.)
    }
}
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn resilience_atlas_pressure_retries_retained_text_placeholders_and_chunks() {
    struct Pressure {
        kind: u8,
        text: String,
    }
    impl View for Pressure {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            match self.kind {
                0 => label(self.text.clone()).into_element(),
                1 => crate::text_input("")
                    .placeholder(self.text.clone())
                    .into_element(),
                _ => crate::text_area(self.text.clone()).into_element(),
            }
        }
    }
    pollster::block_on(async {
        let graphics = GraphicsContext::headless().await.unwrap();
        let errors = graphics
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut target = graphics
            .create_framebuffer(FramebufferOptions::new(1000, 600))
            .unwrap();
        for kind in 0..3 {
            let text: String = ('!'..='~').collect();
            let text = if kind == 2 {
                format!("{text}\n").repeat(20)
            } else {
                text
            };
            let mut runtime = Runtime::new();
            let root = runtime.update(|cx| cx.new(|_| Pressure { kind, text }));
            let mut ui = Ui::new(&mut runtime, root).unwrap();
            let mut painter = UiPainter::with_graphics(&graphics);
            *painter.painter().text() = rxui_draw::TextRenderer::with_options(
                &graphics,
                rxui_draw::TextRendererOptions {
                    page_size: 32,
                    max_pages: 1,
                    ..Default::default()
                },
            )
            .unwrap();
            painter
                .fonts_mut()
                .load_font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf"))
                .unwrap();
            ui.prepare(&mut runtime, [1000., 600.], &mut painter)
                .unwrap();
            painter.prepare(&ui, &target.render_format(), 1.).unwrap();
            assert!(painter.text_atlas_full(&ui), "kind {kind}");
            // Omitted glyphs still paint; readiness must not reject partial text.
            {
                let mut frame = target.begin_frame().unwrap();
                {
                    let mut pass = frame.render_pass().begin().unwrap();
                    painter.paint(&ui, &mut pass, 1.).unwrap();
                }
                frame.finish().unwrap();
            }
            let key = ui.composition_key();
            let before = painter.painter().text().stats().geometry_bytes;
            painter.prepare(&ui, &target.render_format(), 1.).unwrap();
            assert!(painter.text_atlas_full(&ui));
            assert!(painter.painter().text().stats().geometry_bytes > before);
            // Make space without changing the UI or invalidating its pass key.
            painter.painter().text().set_max_pages(128).unwrap();
            painter.prepare(&ui, &target.render_format(), 1.).unwrap();
            assert_eq!(ui.composition_key(), key);
            assert!(!painter.text_atlas_full(&ui), "kind {kind}");
            let recovered = painter.painter().text().stats().geometry_bytes;
            painter.prepare(&ui, &target.render_format(), 1.).unwrap();
            assert_eq!(painter.painter().text().stats().geometry_bytes, recovered);
            if kind == 2 {
                assert!(painter.texts.values().any(|r| r.chunks.is_some()));
            }
        }
        assert!(errors.pop().await.is_none());
    });
}
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn editing_selection_reuses_prepared_text_and_ime_draws_same_layout() {
    use crate::{TextChangeEvent, TextInputEvent, TextMovement, text_input};
    struct Input(String);
    impl View for Input {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            text_input(self.0.clone()).width(160.).on_change(
                cx.listener(|this, event: &TextChangeEvent, _| this.0 = event.value.clone()),
            )
        }
    }
    pollster::block_on(async {
        let graphics = GraphicsContext::headless().await.unwrap();
        let errors = graphics
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut target = graphics
            .create_framebuffer(FramebufferOptions::new(320, 120))
            .unwrap();
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| cx.new(|_| Input("abc שלום def".into())));
        let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
        let mut painter = UiPainter::with_graphics(&graphics);
        painter
            .fonts_mut()
            .load_font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf"))
            .unwrap();
        ui.prepare(&mut runtime, [320., 120.], &mut painter)
            .unwrap();
        painter.prepare(&ui, &target.render_format(), 1.).unwrap();
        ui.focus_next(false);
        let id = ui.focused_element().unwrap();
        let layout = painter.texts[&id].prepared_layout.as_ref().unwrap().clone();
        let interaction_bytes = layout.interaction_bytes();
        assert!(interaction_bytes > 0);
        let first = painter.painter().text().stats();
        let stats = ui.stats();
        for _ in 0..30 {
            ui.text_input(&mut runtime, TextInputEvent::SelectAll, &mut painter)
                .unwrap();
            ui.text_input(
                &mut runtime,
                TextInputEvent::Move {
                    movement: TextMovement::Left,
                    extend: false,
                },
                &mut painter,
            )
            .unwrap();
            for _ in 0..20 {
                ui.text_input(
                    &mut runtime,
                    TextInputEvent::Move {
                        movement: TextMovement::Right,
                        extend: true,
                    },
                    &mut painter,
                )
                .unwrap();
            }
            ui.set_caret_visible(false);
            painter.prepare(&ui, &target.render_format(), 1.).unwrap();
        }
        assert_eq!(ui.stats(), stats);
        assert!(Arc::ptr_eq(
            &layout,
            painter.texts[&id].prepared_layout.as_ref().unwrap()
        ));
        assert_eq!(layout.interaction_bytes(), interaction_bytes);
        let unchanged = painter.painter().text().stats();
        assert_eq!(first.geometry_bytes, unchanged.geometry_bytes);
        assert_eq!(first.uploaded_bytes, unchanged.uploaded_bytes);
        assert_eq!(first.cache_misses, unchanged.cache_misses);
        ui.set_theme(crate::Theme::light()).unwrap();
        ui.prepare(&mut runtime, [320., 120.], &mut painter)
            .unwrap();
        painter.prepare(&ui, &target.render_format(), 1.).unwrap();
        assert_eq!(
            ui.stats().component_evaluations,
            stats.component_evaluations
        );
        assert_eq!(ui.stats().measurements, stats.measurements);
        assert_eq!(ui.stats().layout_passes, stats.layout_passes);
        assert!(Arc::ptr_eq(
            &layout,
            painter.texts[&id].prepared_layout.as_ref().unwrap()
        ));
        let themed = painter.painter().text().stats();
        assert_eq!(themed.geometry_bytes, first.geometry_bytes);
        assert_eq!(themed.uploaded_bytes, first.uploaded_bytes);
        assert_eq!(themed.cache_misses, first.cache_misses);
        ui.set_theme(crate::Theme::light().metrics(|m| m.font_size = 18.))
            .unwrap();
        ui.prepare(&mut runtime, [320., 120.], &mut painter)
            .unwrap();
        {
            let mut frame = target.begin_frame().unwrap();
            {
                let mut pass = frame.render_pass().begin().unwrap();
                assert!(matches!(
                    painter.paint(&ui, &mut pass, 1.),
                    Err(UiError::InvalidGeometry)
                ));
            }
            frame.finish().unwrap();
        }
        painter.prepare(&ui, &target.render_format(), 1.).unwrap();
        assert!(!Arc::ptr_eq(
            &layout,
            painter.texts[&id].prepared_layout.as_ref().unwrap()
        ));
        ui.text_input(&mut runtime, TextInputEvent::SelectAll, &mut painter)
            .unwrap();
        ui.text_input(
            &mut runtime,
            TextInputEvent::Preedit {
                text: "e\u{301}".into(),
                cursor: Some((1, 3)),
            },
            &mut painter,
        )
        .unwrap();
        assert_eq!(runtime.update(|cx| root.read(cx).0.clone()), "abc שלום def");
        ui.prepare(&mut runtime, [320., 120.], &mut painter)
            .unwrap();
        painter.prepare(&ui, &target.render_format(), 1.).unwrap();
        {
            let mut frame = target.begin_frame().unwrap();
            {
                let mut pass = frame.render_pass().begin().unwrap();
                painter.paint(&ui, &mut pass, 1.).unwrap();
            }
            frame.finish().unwrap();
        }
        // No preedit caret still yields a valid native candidate rectangle.
        ui.text_input(
            &mut runtime,
            TextInputEvent::Preedit {
                text: "".into(),
                cursor: None,
            },
            &mut painter,
        )
        .unwrap();
        assert!(ui.ime_cursor_area(&mut painter).unwrap().is_some());
        ui.text_input(
            &mut runtime,
            TextInputEvent::Commit("".into()),
            &mut painter,
        )
        .unwrap();
        ui.prepare(&mut runtime, [320., 120.], &mut painter)
            .unwrap();
        painter.prepare(&ui, &target.render_format(), 1.).unwrap();
        assert!(ui.ime_cursor_area(&mut painter).unwrap().is_some());
        assert!(errors.pop().await.is_none());
    });
}
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn text_areas_wrap_and_move_by_visual_lines_and_placeholders_paint_only_when_set() {
    use crate::{TextChangeEvent, TextInputEvent, TextMovement, text_area, text_input};
    struct Fields {
        notes: String,
        hint: bool,
    }
    impl View for Fields {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            let empty = text_input("").key("empty").width(160.);
            column()
                .child(
                    text_area(self.notes.clone())
                        .key("notes")
                        .width(140.)
                        .on_change(
                            cx.listener(|this, e: &TextChangeEvent, _| {
                                this.notes = e.value.clone()
                            }),
                        ),
                )
                .child(
                    text_input("secret")
                        .key("secret")
                        .width(160.)
                        .password(true),
                )
                .child(if self.hint {
                    empty.placeholder("Search")
                } else {
                    empty
                })
        }
    }
    fn ink(
        graphics: &GraphicsContext,
        target: &mut rxui_draw::Framebuffer,
        painter: &mut UiPainter,
        ui: &Ui,
        area: Bounds,
    ) -> usize {
        let texture = target.color_texture().unwrap().clone();
        let buffer = graphics.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("RXUI placeholder readback"),
            size: 256 * 4 * 320,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut frame = target.begin_frame().unwrap();
        {
            let mut pass = frame
                .render_pass()
                .clear_color(wgpu::Color::BLACK)
                .begin()
                .unwrap();
            painter.paint(ui, &mut pass, 1.).unwrap();
        }
        frame.encoder().copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: Default::default(),
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256 * 4),
                    rows_per_image: Some(320),
                },
            },
            texture.size(),
        );
        let submission = frame.finish().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
        graphics
            .device()
            .poll(wgpu::PollType::Wait {
                submission_index: submission,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .unwrap();
        rx.recv_timeout(std::time::Duration::from_secs(10))
            .unwrap()
            .unwrap();
        let pixels = buffer.slice(..).get_mapped_range().unwrap();
        let pixel = |x: usize, y: usize| &pixels[y * 1024 + x * 4..y * 1024 + x * 4 + 4];
        let background = pixel(area.x as usize + 1, area.y as usize + 1).to_vec();
        let mut count = 0;
        for y in area.y as usize..(area.y + area.height) as usize {
            for x in area.x as usize..(area.x + area.width) as usize {
                count += usize::from(pixel(x, y) != background.as_slice());
            }
        }
        count
    }
    pollster::block_on(async {
        let graphics = GraphicsContext::headless().await.unwrap();
        let errors = graphics
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut target = graphics
            .create_framebuffer(
                FramebufferOptions::new(256, 320)
                    .usage(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC),
            )
            .unwrap();
        let format = target.render_format();
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| {
            cx.new(|_| Fields {
                notes: "alpha beta gamma delta epsilon zeta eta theta".into(),
                hint: true,
            })
        });
        let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
        let mut painter = UiPainter::with_graphics(&graphics);
        painter
            .fonts_mut()
            .load_font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf"))
            .unwrap();
        ui.prepare(&mut runtime, [256., 320.], &mut painter)
            .unwrap();
        painter.prepare(&ui, &format, 1.).unwrap();
        let id = |ui: &Ui, key: &str| {
            let key = crate::Key::from(key);
            ui.elements().find(|e| e.key == Some(&key)).unwrap().id
        };
        let notes = id(&ui, "notes");
        let lines = painter.texts[&notes]
            .prepared_layout
            .as_ref()
            .unwrap()
            .lines()
            .len();
        assert!(lines >= 3, "the area wraps: {lines} lines");
        assert!(ui.focus(notes));
        let mut send = |ui: &mut Ui, movement| {
            ui.text_input(
                &mut runtime,
                TextInputEvent::Move {
                    movement,
                    extend: false,
                },
                &mut painter,
            )
            .unwrap();
            let caret = ui.ime_cursor_area(&mut painter).unwrap().unwrap();
            let offset = ui.text_input_info(notes).unwrap().selection.focus;
            (caret, offset)
        };
        let (start, _) = send(&mut ui, TextMovement::Start);
        for _ in 0..8 {
            send(&mut ui, TextMovement::Right);
        }
        let (first, at) = send(&mut ui, TextMovement::Right);
        let (second, below) = send(&mut ui, TextMovement::Down);
        assert!(second.y > first.y && below.byte_offset > at.byte_offset);
        // The goal X survives a move to a line whose caret stops differ.
        assert!((second.x - first.x).abs() < 8.);
        let (back, above) = send(&mut ui, TextMovement::Up);
        assert_eq!((back.x, back.y, above), (first.x, first.y, at));
        // Line end stays on the soft-wrapped visual line instead of the next one.
        let (end, wrap) = send(&mut ui, TextMovement::LineEnd);
        assert_eq!(end.y, start.y);
        assert!(end.x > first.x);
        assert_eq!(wrap.affinity, crate::TextAffinity::Upstream);
        let (line_start, _) = send(&mut ui, TextMovement::LineStart);
        assert_eq!((line_start.x, line_start.y), (start.x, start.y));
        // The whole area is visible: a page reaches the last line, and paging
        // past it reaches the end.
        let (paged, on_last) = send(&mut ui, TextMovement::PageDown);
        assert!(paged.y >= second.y + second.height);
        let (end_caret, last) = send(&mut ui, TextMovement::PageDown);
        assert_eq!(end_caret.y, paged.y);
        assert!(last.byte_offset > on_last.byte_offset);
        assert_eq!(
            last.byte_offset,
            runtime.update(|cx| root.read(cx).notes.len())
        );
        let height = ui.element(notes).unwrap().bounds.height;
        ui.text_input(
            &mut runtime,
            TextInputEvent::Insert("\n\n".into()),
            &mut painter,
        )
        .unwrap();
        ui.prepare(&mut runtime, [256., 320.], &mut painter)
            .unwrap();
        assert!(ui.element(notes).unwrap().bounds.height > height);
        let secret = id(&ui, "secret");
        assert_eq!(ui.element(secret).unwrap().text, Some("••••••"));
        painter.prepare(&ui, &format, 1.).unwrap();
        let empty = ui.element(id(&ui, "empty")).unwrap().content_bounds;
        let hinted = ink(&graphics, &mut target, &mut painter, &ui, empty);
        assert!(hinted > 0, "placeholder ink is painted");
        runtime.update(|cx| root.update(cx, |f, _| f.hint = false));
        ui.prepare(&mut runtime, [256., 320.], &mut painter)
            .unwrap();
        painter.prepare(&ui, &format, 1.).unwrap();
        assert!(painter.placeholders.is_empty());
        assert_eq!(ink(&graphics, &mut target, &mut painter, &ui, empty), 0);
        assert!(errors.pop().await.is_none());
    });
}
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn registered_fonts_report_faces_and_family_maps_re_measure_text() {
    pollster::block_on(async {
        let graphics = GraphicsContext::headless().await.unwrap();
        let mut painter = UiPainter::with_graphics(&graphics);
        let generation = painter.generation();
        assert!(matches!(
            painter.register_font(vec![0u8; 16]),
            Err(UiError::Text(_))
        ));
        assert_eq!(painter.generation(), generation);
        let faces = painter
            .register_font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf").as_slice())
            .unwrap();
        assert_eq!(faces.len(), 1);
        assert!(faces[0].families.iter().any(|f| f == "Source Sans 3"));
        assert_eq!(faces[0].weight, crate::FontWeight::NORMAL);
        assert_eq!(faces[0].style, crate::FontStyle::Normal);
        assert!(!faces[0].monospaced);
        assert!(painter.generation() > generation);

        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| {
            cx.new(|_| TextView {
                text: "Mapped".into(),
                color: [1.; 4],
            })
        });
        let mut ui = Ui::new(&mut runtime, root).unwrap();
        ui.prepare(&mut runtime, [200., 80.], &mut painter).unwrap();
        let id = ui.elements().find(|e| e.text.is_some()).unwrap().id;
        let family = |painter: &UiPainter| painter.texts[&id].buffer.style().family.clone();
        assert_eq!(family(&painter), FontFamily::SansSerif);
        let measured = ui.stats().measurements;
        painter.map_family(crate::FontFamily::SansSerif, "Source Sans 3");
        assert_eq!(
            painter.family_mapping(&crate::FontFamily::SansSerif),
            Some("Source Sans 3")
        );
        let mapped = painter.generation();
        // An unchanged mapping keeps measurements.
        painter.map_family(crate::FontFamily::SansSerif, "Source Sans 3");
        assert_eq!(painter.generation(), mapped);
        ui.prepare(&mut runtime, [200., 80.], &mut painter).unwrap();
        assert!(ui.stats().measurements > measured);
        assert_eq!(family(&painter), FontFamily::Named("Source Sans 3".into()));
        assert!(painter.unmap_family(&crate::FontFamily::SansSerif));
        assert!(!painter.unmap_family(&crate::FontFamily::SansSerif));
        ui.prepare(&mut runtime, [200., 80.], &mut painter).unwrap();
        assert_eq!(family(&painter), FontFamily::SansSerif);
    });
}
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn chunked_long_text_matches_single_buffer_geometry_through_edits() {
    use crate::{TextChangeEvent, TextInputEvent, TextSelection, text_area};
    struct Doc(String);
    impl View for Doc {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column().size(320., 400.).scroll_y().child(
                text_area(self.0.clone()).key("doc").width(300.).on_change(
                    cx.listener(|this, e: &TextChangeEvent, _| this.0 = e.value.clone()),
                ),
            )
        }
    }
    let text: String = (0..300)
        .map(|i| match i % 7 {
            0 => String::new(),
            1 => "שלום עולם, mixed direction text".into(),
            2 => "a long paragraph that wraps across several visual lines because it \
                  keeps going well past the width of the area"
                .into(),
            _ => format!("paragraph {i} e\u{301}"),
        })
        .collect::<Vec<_>>()
        .join("\n");
    pollster::block_on(async {
        let graphics = GraphicsContext::headless().await.unwrap();
        let target = graphics
            .create_framebuffer(FramebufferOptions::new(320, 400))
            .unwrap();
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| cx.new(|_| Doc(text)));
        let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
        let mut painter = UiPainter::with_graphics(&graphics);
        painter
            .register_font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf").as_slice())
            .unwrap();
        ui.prepare(&mut runtime, [320., 400.], &mut painter)
            .unwrap();
        painter.prepare(&ui, &target.render_format(), 1.).unwrap();
        let id = ui
            .elements()
            .find(|e| e.kind == crate::ElementType::TextInput)
            .unwrap()
            .id;
        assert!(ui.focus(id));
        // Compares every query against one unchunked buffer of the same text.
        let compare = |ui: &Ui, painter: &mut UiPainter| {
            let info = ui.element(id).unwrap();
            let value = info.text.unwrap().to_owned();
            let request = TextRequest {
                text: &value,
                font_size: info.font_size,
                width: TextWidth::Available(info.content_bounds.width),
                single_line: false,
                style: info.text_style,
                spans: &[],
                revision: info.text_revision,
            };
            assert!(painter.texts[&id].chunks.is_some());
            let mut reference = TextResource::default();
            let single = reference
                .layout(&mut painter.fonts, &painter.families, request)
                .unwrap();
            let size = painter.measure(id, request).unwrap();
            // Stacked chunk heights and per-line accumulation round differently
            // in f32: about 0.03 units after 7,500.
            let near = |a: f32, b: f32| (a - b).abs() <= 0.1;
            assert!(
                near(size[1], single.size()[1]),
                "{size:?} {:?}",
                single.size()
            );
            assert!(near(info.content_bounds.height, single.size()[1]));
            let boundaries: Vec<_> = (0..=value.len())
                .filter(|i| single.is_text_boundary(*i))
                .collect();
            for &offset in boundaries.iter().step_by(7) {
                for affinity in [
                    crate::TextAffinity::Downstream,
                    crate::TextAffinity::Upstream,
                ] {
                    let position = crate::TextPosition {
                        byte_offset: offset,
                        affinity,
                    };
                    let expected = single.caret(ast_position(position));
                    let actual = painter.text_caret(id, request, position).unwrap();
                    match (expected, actual) {
                        (Some(e), Some(a)) => {
                            assert!(near(e.origin[0], a.x), "x at {offset}");
                            assert!(near(e.origin[1], a.y), "y at {offset}");
                        }
                        (None, None) => {}
                        other => panic!("caret at {offset}: {other:?}"),
                    }
                    for right in [false, true] {
                        let expected = single
                            .visual_neighbor(ast_position(position), right)
                            .map(ui_position)
                            .map(|p| p.byte_offset);
                        let actual = painter
                            .text_neighbor(id, request, position, right)
                            .unwrap()
                            .map(|p| p.byte_offset);
                        assert_eq!(expected, actual, "neighbor of {offset} right {right}");
                    }
                }
            }
            for y in (0..(single.size()[1] as usize)).step_by(9) {
                // Avoid points within rounding distance of a line edge.
                let y = y as f32 + 0.5;
                if single.lines().iter().any(|l| (l.top - y).abs() < 0.2) {
                    continue;
                }
                for x in [-5., 3., 47., 151., 290., 500.] {
                    let point = [x, y];
                    assert_eq!(
                        single.hit_test(point).map(ui_position),
                        painter.text_hit_test(id, request, point).unwrap(),
                        "hit {point:?}"
                    );
                }
            }
            let resource = &painter.texts[&id];
            for range in [
                0..value.len(),
                40..value.len() / 2,
                value.len() / 3..value.len() - 9,
            ] {
                let start = boundaries[boundaries.partition_point(|b| *b < range.start)];
                let end = boundaries[boundaries.partition_point(|b| *b < range.end)];
                let expected: Vec<_> = single
                    .selection_rects(start..end)
                    .unwrap()
                    .map(|r| (r.x, r.y, r.width, r.height))
                    .collect();
                let actual: Vec<_> = resource
                    .selection_rects(start..end)
                    .unwrap()
                    .into_iter()
                    .map(|(r, _)| (r.x, r.y, r.width, r.height))
                    .collect();
                assert_eq!(expected.len(), actual.len());
                for (e, a) in expected.iter().zip(&actual) {
                    assert!(near(e.0, a.0) && near(e.1, a.1), "{e:?} {a:?}");
                    assert!(near(e.2, a.2) && near(e.3, a.3), "{e:?} {a:?}");
                }
            }
        };
        compare(&ui, &mut painter);
        let chunks = painter.texts[&id].chunks.as_ref().unwrap().list.len();
        assert!(chunks >= 4, "{chunks} chunks");
        // Edits at a chunk boundary, joining chunks and inserting many lines.
        let boundary = painter.texts[&id].chunks.as_ref().unwrap().list[1].start;
        let mut select = |ui: &mut Ui, painter: &mut UiPainter, range: std::ops::Range<usize>| {
            let revision = ui.semantic_node(id).unwrap().text_revision;
            ui.semantic_action(
                &mut runtime,
                crate::SemanticAction::SetSelection {
                    target: id,
                    text_revision: revision,
                    selection: TextSelection {
                        anchor: crate::TextPosition::new(range.start),
                        focus: crate::TextPosition::new(range.end),
                    },
                },
                painter,
            )
            .unwrap();
        };
        select(&mut ui, &mut painter, boundary..boundary);
        for event in [
            TextInputEvent::Insert("x".into()),
            TextInputEvent::Backspace,
            TextInputEvent::Backspace,
            TextInputEvent::Paste("one\ntwo\nthree\n".repeat(80)),
        ] {
            ui.text_input(&mut runtime, event, &mut painter).unwrap();
            ui.prepare(&mut runtime, [320., 400.], &mut painter)
                .unwrap();
            painter.prepare(&ui, &target.render_format(), 1.).unwrap();
            compare(&ui, &mut painter);
        }
        // Painting records only visible chunks and passes validation.
        let mut target = target;
        let errors = graphics
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        {
            let mut frame = target.begin_frame().unwrap();
            {
                let mut pass = frame.render_pass().begin().unwrap();
                painter.paint(&ui, &mut pass, 1.).unwrap();
            }
            frame.finish().unwrap();
        }
        assert!(errors.pop().await.is_none());
    });
}
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn fixed_height_caption_buttons_draw_their_caption_centered() {
    use crate::button;
    struct Tall;
    impl View for Tall {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column().child(
                button("MMMM")
                    .key("tall")
                    .height(80.)
                    .padding_y(0.)
                    .color([1., 1., 1., 1.]),
            )
        }
    }
    pollster::block_on(async {
        let graphics = GraphicsContext::headless().await.unwrap();
        let errors = graphics
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut target = graphics
            .create_framebuffer(
                FramebufferOptions::new(320, 128)
                    .usage(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC),
            )
            .unwrap();
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| cx.new(|_| Tall));
        let mut ui = Ui::new(&mut runtime, root).unwrap();
        let mut painter = UiPainter::with_graphics(&graphics);
        painter
            .register_font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf").as_slice())
            .unwrap();
        ui.prepare(&mut runtime, [320., 128.], &mut painter)
            .unwrap();
        painter.prepare(&ui, &target.render_format(), 1.).unwrap();
        let key = crate::Key::from("tall");
        let info = ui.elements().find(|e| e.key == Some(&key)).unwrap();
        let (bounds, content) = (info.bounds, info.content_bounds);
        let texture = target.color_texture().unwrap().clone();
        let buffer = graphics.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("RXUI caption readback"),
            size: 320 * 4 * 128,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut frame = target.begin_frame().unwrap();
        {
            let mut pass = frame
                .render_pass()
                .clear_color(wgpu::Color::BLACK)
                .begin()
                .unwrap();
            painter.paint(&ui, &mut pass, 1.).unwrap();
        }
        frame.encoder().copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: Default::default(),
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(320 * 4),
                    rows_per_image: Some(128),
                },
            },
            texture.size(),
        );
        let submission = frame.finish().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
        graphics
            .device()
            .poll(wgpu::PollType::Wait {
                submission_index: submission,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .unwrap();
        rx.recv_timeout(std::time::Duration::from_secs(10))
            .unwrap()
            .unwrap();
        let pixels = buffer.slice(..).get_mapped_range().unwrap();
        // Rows inside the content box holding bright glyph ink.
        let ink: Vec<usize> = (content.y as usize..(content.y + content.height) as usize)
            .filter(|&y| {
                (content.x as usize..(content.x + content.width) as usize).any(|x| {
                    let p = &pixels[y * 1280 + x * 4..y * 1280 + x * 4 + 4];
                    p[0] > 200 && p[1] > 200 && p[2] > 200
                })
            })
            .collect();
        let (top, bottom) = (
            *ink.first().unwrap() as f32,
            *ink.last().unwrap() as f32 + 1.,
        );
        let center = bounds.y + bounds.height / 2.;
        assert!(
            ((top + bottom) / 2. - center).abs() < 3.,
            "caption ink {top}..{bottom} in button {bounds:?}"
        );
        drop(pixels);
        buffer.unmap();
        assert!(errors.pop().await.is_none());
    });
}
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn rich_text_spans_size_color_and_chunk_like_a_single_buffer() {
    use crate::{rich_text, span};
    struct Rich(usize);
    impl View for Rich {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            let mut spans = vec![
                span("MMMM").color([1., 1., 1., 1.]),
                span("MMMM").color([1., 0., 0., 1.]),
            ];
            // Spans that cross paragraph and chunk boundaries.
            for i in 0..self.0 {
                spans.push(span(format!("\nline {i} ")));
                spans.push(span(format!("big {i}\nnext")).font_size(22.).underline());
            }
            column()
                .child(label("MMMM").key("plain"))
                .child(rich_text([span("MMMM").font_size(28.)]).key("large"))
                .child(rich_text(spans).key("rich").width(300.))
        }
    }
    pollster::block_on(async {
        let graphics = GraphicsContext::headless().await.unwrap();
        let errors = graphics
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut target = graphics
            .create_framebuffer(
                FramebufferOptions::new(320, 2048)
                    .usage(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC),
            )
            .unwrap();
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| cx.new(|_| Rich(20)));
        let mut ui = Ui::new(&mut runtime, root).unwrap();
        let mut painter = UiPainter::with_graphics(&graphics);
        painter
            .register_font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf").as_slice())
            .unwrap();
        ui.prepare(&mut runtime, [320., 2048.], &mut painter)
            .unwrap();
        painter.prepare(&ui, &target.render_format(), 1.).unwrap();
        let id = |key: &str| {
            let key = crate::Key::from(key);
            ui.elements().find(|e| e.key == Some(&key)).unwrap().id
        };
        let plain = ui.element(id("plain")).unwrap().content_bounds;
        let large = ui.element(id("large")).unwrap().content_bounds;
        assert!(large.height > plain.height * 1.5, "{plain:?} {large:?}");
        // Chunked spans, clipped to each chunk, lay out like one buffer.
        let rich = id("rich");
        assert!(painter.texts[&rich].chunks.is_some());
        let info = ui.element(rich).unwrap();
        let value = info.text.unwrap().to_owned();
        let spans: Vec<_> = ui.nodes[&rich].spans.to_vec();
        let request = TextRequest {
            text: &value,
            font_size: info.font_size,
            width: TextWidth::Available(info.content_bounds.width),
            single_line: false,
            style: info.text_style,
            spans: &spans,
            revision: info.text_revision,
        };
        let mut reference = TextResource::default();
        let single = reference
            .layout(&mut painter.fonts, &painter.families, request)
            .unwrap();
        assert!((single.size()[1] - info.content_bounds.height).abs() < 0.1);
        assert_eq!(
            single.decorations().len(),
            painter.texts[&rich]
                .chunks
                .as_ref()
                .unwrap()
                .list
                .iter()
                .map(|c| c.layout.as_ref().unwrap().decorations().len())
                .sum::<usize>()
        );
        for offset in (0..value.len())
            .filter(|i| single.is_text_boundary(*i))
            .step_by(5)
        {
            let position = crate::TextPosition::new(offset);
            let expected = single.caret(ast_position(position)).unwrap();
            let actual = painter
                .text_caret(rich, request, position)
                .unwrap()
                .unwrap();
            assert!((expected.origin[0] - actual.x).abs() < 0.1, "{offset}");
            assert!((expected.origin[1] - actual.y).abs() < 0.1, "{offset}");
        }
        // The second span paints red; the first keeps white.
        let texture = target.color_texture().unwrap().clone();
        let buffer = graphics.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("RXUI rich text readback"),
            size: 320 * 4 * 2048,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut frame = target.begin_frame().unwrap();
        {
            let mut pass = frame
                .render_pass()
                .clear_color(wgpu::Color::BLACK)
                .begin()
                .unwrap();
            painter.paint(&ui, &mut pass, 1.).unwrap();
        }
        frame.encoder().copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: Default::default(),
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(320 * 4),
                    rows_per_image: Some(2048),
                },
            },
            texture.size(),
        );
        let submission = frame.finish().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
        graphics
            .device()
            .poll(wgpu::PollType::Wait {
                submission_index: submission,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .unwrap();
        rx.recv_timeout(std::time::Duration::from_secs(10))
            .unwrap()
            .unwrap();
        let pixels = buffer.slice(..).get_mapped_range().unwrap();
        let mut caret = |offset: usize| {
            painter
                .text_caret(rich, request, crate::TextPosition::new(offset))
                .unwrap()
                .unwrap()
        };
        let (first, second, end) = (caret(0), caret(4), caret(8));
        let count = |from: f32, to: f32, red: bool| {
            let mut count = 0;
            for y in (info.content_bounds.y + first.y) as usize
                ..(info.content_bounds.y + first.y + first.height) as usize
            {
                for x in
                    (info.content_bounds.x + from) as usize..(info.content_bounds.x + to) as usize
                {
                    let p = &pixels[y * 1280 + x * 4..y * 1280 + x * 4 + 4];
                    if red && p[0] > 128 && p[1] < 64 || !red && p[0] > 128 && p[1] > 128 {
                        count += 1;
                    }
                }
            }
            count
        };
        assert!(count(first.x, second.x, false) > 20);
        assert_eq!(count(first.x, second.x, true), 0);
        assert!(count(second.x, end.x, true) > 20);
        assert_eq!(count(second.x + 1., end.x, false), 0);
        drop(pixels);
        buffer.unmap();
        assert!(errors.pop().await.is_none());
    });
}
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn intrinsic_probes_measure_without_replacing_the_prepared_layout() {
    pollster::block_on(async {
        let graphics = GraphicsContext::headless().await.unwrap();
        let target = graphics
            .create_framebuffer(FramebufferOptions::new(320, 120))
            .unwrap();
        let mut runtime = Runtime::new();
        let entity = runtime.update(|cx| {
            cx.new(|_| TextView {
                text: "Probe widths without reshaping".into(),
                color: [1.; 4],
            })
        });
        let mut ui = Ui::new(&mut runtime, entity).unwrap();
        let mut painter = UiPainter::with_graphics(&graphics);
        painter
            .fonts_mut()
            .load_font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf"))
            .unwrap();
        ui.prepare(&mut runtime, [320., 120.], &mut painter)
            .unwrap();
        painter.prepare(&ui, &target.render_format(), 1.).unwrap();
        let element = ui.elements().find(|e| e.text.is_some()).unwrap();
        let id = element.id;
        let layout = painter.texts[&id].prepared_layout.clone().unwrap();
        let request = |width| TextRequest {
            text: "Probe widths without reshaping",
            font_size: element.font_size,
            width,
            single_line: false,
            style: element.text_style,
            spans: &[],
            revision: element.text_revision,
        };
        let [min, height] = painter.measure(id, request(TextWidth::MinContent)).unwrap();
        let [max, line] = painter.measure(id, request(TextWidth::MaxContent)).unwrap();
        assert!(min < max && height > line);
        assert_eq!(
            painter
                .measure(id, request(TextWidth::Available(max)))
                .unwrap(),
            [max, line]
        );
        let stats = painter.painter().text().stats();
        painter.prepare(&ui, &target.render_format(), 1.).unwrap();
        assert!(Arc::ptr_eq(
            &layout,
            painter.texts[&id].prepared_layout.as_ref().unwrap()
        ));
        let after = painter.painter().text().stats();
        assert_eq!(after.geometry_bytes, stats.geometry_bytes);
        assert_eq!(after.uploaded_bytes, stats.uploaded_bytes);
        assert_eq!(after.cache_misses, stats.cache_misses);
    });
}
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn scroll_clipping_matches_pixels_and_restores_caller_scissor() {
    struct Blocks;
    impl View for Blocks {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .width(40.)
                .height(20.)
                .scroll_y()
                .child(column().height(20.).background([1., 0., 0., 1.]))
                .child(column().height(20.).background([0., 1., 0., 1.]))
        }
    }
    pollster::block_on(async {
        let graphics = GraphicsContext::headless().await.unwrap();
        let errors = graphics
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut target = graphics
            .create_framebuffer(
                FramebufferOptions::new(64, 64)
                    .usage(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC),
            )
            .unwrap();
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| cx.new(|_| Blocks));
        let mut ui = Ui::new(&mut runtime, root).unwrap();
        let mut painter = UiPainter::with_graphics(&graphics);
        ui.prepare(&mut runtime, [64., 64.], &mut painter).unwrap();
        painter.prepare(&ui, &target.render_format(), 1.).unwrap();
        for expected in [[255, 0, 0, 255], [0, 255, 0, 255]] {
            let texture = target.color_texture().unwrap().clone();
            let buffer = graphics.device().create_buffer(&wgpu::BufferDescriptor {
                label: Some("RXUI clip readback"),
                size: 64 * 256,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut frame = target.begin_frame().unwrap();
            {
                let mut pass = frame
                    .render_pass()
                    .clear_color(wgpu::Color::BLACK)
                    .begin()
                    .unwrap();
                pass.set_scissor_rect(5, 5, 50, 50).unwrap();
                painter.paint(&ui, &mut pass, 1.).unwrap();
                assert_eq!(pass.scissor_rect(), [5, 5, 50, 50]);
            }
            frame.encoder().copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: Default::default(),
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(256),
                        rows_per_image: Some(64),
                    },
                },
                texture.size(),
            );
            let submission = frame.finish().unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
            graphics
                .device()
                .poll(wgpu::PollType::Wait {
                    submission_index: submission,
                    timeout: Some(std::time::Duration::from_secs(10)),
                })
                .unwrap();
            rx.recv_timeout(std::time::Duration::from_secs(10))
                .unwrap()
                .unwrap();
            {
                let pixels = buffer.slice(..).get_mapped_range().unwrap();
                let pixel = |x: usize, y: usize| &pixels[y * 256 + x * 4..y * 256 + x * 4 + 4];
                assert_eq!(pixel(10, 10), expected);
                assert_eq!(pixel(10, 30), [0, 0, 0, 255]); // Ancestor clip.
                assert_eq!(pixel(2, 10), [0, 0, 0, 255]); // Caller scissor.
            }
            buffer.unmap();
            let stats = ui.stats();
            ui.scroll([10., 10.], [0., 20.]).unwrap();
            assert_eq!(ui.stats(), stats);
        }
        assert!(errors.pop().await.is_none());
    });
}
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn themed_rounded_boxes_and_borders_match_pixels_after_palette_switch() {
    struct BoxView;
    impl View for BoxView {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .width(40.)
                .height(40.)
                .radius(12.)
                .background(crate::ThemeColor::Surface)
                .border(4., crate::ThemeColor::Border)
        }
    }
    pollster::block_on(async {
        let graphics = GraphicsContext::headless().await.unwrap();
        let errors = graphics
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut target = graphics
            .create_framebuffer(
                FramebufferOptions::new(64, 64)
                    .format(wgpu::TextureFormat::Rgba8UnormSrgb)
                    .usage(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC),
            )
            .unwrap();
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| cx.new(|_| BoxView));
        let mut ui = Ui::new(&mut runtime, root).unwrap();
        let mut painter = UiPainter::with_graphics(&graphics);
        // The palette's linear colors, as the sRGB target stores them.
        let srgb = |c: crate::Color| {
            c.map(|v| {
                let v = if v <= 0.003_130_8 {
                    v * 12.92
                } else {
                    1.055 * v.powf(1. / 2.4) - 0.055
                };
                (v * 255.).round() as u8
            })
        };
        for theme in [crate::Theme::dark(), crate::Theme::light()] {
            let surface = srgb(theme.palette().surface);
            let border = srgb(theme.palette().border);
            ui.set_theme(theme).unwrap();
            ui.prepare(&mut runtime, [64., 64.], &mut painter).unwrap();
            painter.prepare(&ui, &target.render_format(), 1.).unwrap();
            let texture = target.color_texture().unwrap().clone();
            let buffer = graphics.device().create_buffer(&wgpu::BufferDescriptor {
                label: Some("RXUI theme readback"),
                size: 64 * 256,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut frame = target.begin_frame().unwrap();
            {
                let mut pass = frame
                    .render_pass()
                    .clear_color(wgpu::Color::BLACK)
                    .begin()
                    .unwrap();
                pass.set_scissor_rect(0, 0, 60, 60).unwrap();
                painter.paint(&ui, &mut pass, 1.).unwrap();
                assert_eq!(pass.scissor_rect(), [0, 0, 60, 60]);
            }
            frame.encoder().copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: Default::default(),
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(256),
                        rows_per_image: Some(64),
                    },
                },
                texture.size(),
            );
            let submission = frame.finish().unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
            graphics
                .device()
                .poll(wgpu::PollType::Wait {
                    submission_index: submission,
                    timeout: Some(std::time::Duration::from_secs(10)),
                })
                .unwrap();
            rx.recv_timeout(std::time::Duration::from_secs(10))
                .unwrap()
                .unwrap();
            {
                let pixels = buffer.slice(..).get_mapped_range().unwrap();
                let pixel = |x: usize, y: usize| &pixels[y * 256 + x * 4..y * 256 + x * 4 + 4];
                assert_eq!(pixel(1, 1), [0, 0, 0, 255]); // Rounded corner, outside contour.
                assert_eq!(pixel(20, 20), [surface[0], surface[1], surface[2], 255]);
                assert_eq!(pixel(20, 2), [border[0], border[1], border[2], 255]);
                assert_eq!(pixel(50, 20), [0, 0, 0, 255]);
            }
            buffer.unmap();
        }
        assert!(errors.pop().await.is_none());
    });
}
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn unchanged_placement_skips_the_text_pass_until_its_key_changes() {
    pollster::block_on(async {
        let graphics = GraphicsContext::headless().await.unwrap();
        let target = graphics
            .create_framebuffer(FramebufferOptions::new(320, 120))
            .unwrap();
        let format = target.render_format();
        let mut runtime = Runtime::new();
        let entity = runtime.update(|cx| {
            cx.new(|_| TextView {
                text: "Retained text".into(),
                color: [1.; 4],
            })
        });
        let mut ui = Ui::new(&mut runtime, entity.clone()).unwrap();
        let mut painter = UiPainter::with_graphics(&graphics);
        painter
            .fonts_mut()
            .load_font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf"))
            .unwrap();
        ui.prepare(&mut runtime, [320., 120.], &mut painter)
            .unwrap();
        painter.prepare(&ui, &format, 1.).unwrap();
        let id = ui.elements().find(|e| e.text.is_some()).unwrap().id;
        // A dropped resource shows whether the next prepare walked the text.
        painter.texts.remove(&id);
        ui.prepare(&mut runtime, [320., 120.], &mut painter)
            .unwrap();
        painter.prepare(&ui, &format, 1.).unwrap();
        assert!(!painter.texts.contains_key(&id), "unchanged placement");
        painter.prepare(&ui, &format, 2.).unwrap();
        assert!(painter.texts.contains_key(&id), "raster scale change");
        painter.texts.remove(&id);
        runtime.update(|cx| entity.update(cx, |this, _| this.color = [0.5, 0.6, 0.7, 1.]));
        ui.prepare(&mut runtime, [320., 120.], &mut painter)
            .unwrap();
        painter.prepare(&ui, &format, 2.).unwrap();
        assert!(painter.texts.contains_key(&id), "reevaluated view");
        painter.forget(&ui);
        assert!(painter.passes.is_empty());
    });
}
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn retained_text_reuses_preparation_and_rejects_stale_resources_before_draws() {
    pollster::block_on(async {
        let graphics = GraphicsContext::headless().await.unwrap();
        let errors = graphics
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut target = graphics
            .create_framebuffer(FramebufferOptions::new(320, 120))
            .unwrap();
        let mut runtime = Runtime::new();
        let entity = runtime.update(|cx| {
            cx.new(|_| TextView {
                text: "Retained text".into(),
                color: [1.; 4],
            })
        });
        let mut ui = Ui::new(&mut runtime, entity.clone()).unwrap();
        let mut painter = UiPainter::with_graphics(&graphics);
        painter
            .fonts_mut()
            .load_font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf"))
            .unwrap();
        ui.prepare(&mut runtime, [320., 120.], &mut painter)
            .unwrap();
        painter.prepare(&ui, &target.render_format(), 1.).unwrap();
        let first = painter.painter().text().stats();
        assert!(first.geometry_bytes > 0);
        runtime.update(|cx| entity.update(cx, |this, _| this.color = [0.5, 0.6, 0.7, 1.]));
        ui.prepare(&mut runtime, [320., 120.], &mut painter)
            .unwrap();
        painter.prepare(&ui, &target.render_format(), 1.).unwrap();
        let unchanged = painter.painter().text().stats();
        assert_eq!(first.geometry_bytes, unchanged.geometry_bytes);
        assert_eq!(first.uploaded_bytes, unchanged.uploaded_bytes);
        assert_eq!(first.cache_misses, unchanged.cache_misses);
        let mut other = Ui::new(&mut runtime, entity.clone()).unwrap();
        other
            .prepare(&mut runtime, [320., 120.], &mut painter)
            .unwrap();
        painter
            .prepare(&other, &target.render_format(), 1.)
            .unwrap();
        assert!(painter.texts.keys().any(|id| ui.owns_element(*id)));
        assert!(painter.texts.keys().any(|id| other.owns_element(*id)));
        {
            let mut frame = target.begin_frame().unwrap();
            {
                let mut pass = frame.render_pass().begin().unwrap();
                pass.set_scissor_rect(8, 6, 290, 100).unwrap();
                let original = pass.scissor_rect();
                painter.paint(&ui, &mut pass, 1.).unwrap();
                assert_eq!(pass.scissor_rect(), original);
                painter.paint(&other, &mut pass, 1.).unwrap();
                assert_eq!(pass.scissor_rect(), original);
            }
            frame.finish().unwrap();
        }
        painter.forget(&other);
        assert!(painter.texts.keys().all(|id| ui.owns_element(*id)));
        let draws = painter.painter().text().stats().draw_calls;
        runtime.update(|cx| entity.update(cx, |this, _| this.text = "Changed text".into()));
        ui.prepare(&mut runtime, [320., 120.], &mut painter)
            .unwrap();
        {
            let mut frame = target.begin_frame().unwrap();
            let mut pass = frame.render_pass().begin().unwrap();
            assert!(matches!(
                painter.paint(&ui, &mut pass, 1.),
                Err(UiError::InvalidGeometry)
            ));
        }
        assert_eq!(painter.painter().text().stats().draw_calls, draws);
        painter.prepare(&ui, &target.render_format(), 1.).unwrap();
        {
            let mut frame = target.begin_frame().unwrap();
            {
                let mut pass = frame.render_pass().begin().unwrap();
                painter.paint(&ui, &mut pass, 1.).unwrap();
            }
            frame.finish().unwrap();
        }
        assert!(painter.painter().text().stats().geometry_bytes > first.geometry_bytes);
        assert!(errors.pop().await.is_none());
    });
}

#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn texts_that_wait_for_new_glyphs_equal_those_of_a_fresh_painter() {
    use crate::*;
    struct Page {
        text: &'static str,
        value: &'static str,
        size: f32,
    }
    impl View for Page {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .font_family("Source Sans 3")
                .child(label("settled"))
                .child(label(self.text))
                .child(label("settled").font_size(self.size))
                .child(text_input(self.value).placeholder(format!("hint {}", self.text)))
                .child(label(format!("{}\n", self.text).repeat(20)))
                .child(label(format!("after {}", self.text)))
        }
    }
    let graphics = pollster::block_on(GraphicsContext::headless()).unwrap();
    let mut target = graphics
        .create_framebuffer(
            rxui_draw::FramebufferOptions::new(400, 900)
                .usage(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC),
        )
        .unwrap();
    let new = |page: Page| {
        let mut test = TestUi::new(&graphics, [400, 900], page).unwrap();
        let font = include_bytes!("../tests/fonts/SourceSans3-Regular.otf");
        test.painter_mut().register_font(font.to_vec()).unwrap();
        test
    };
    let mut draw = |test: &mut TestUi<Page>| -> Result<Vec<u8>, UiError> {
        test.prepare()?;
        let (_, ui, painter) = test.parts();
        let result = painter.prepare(ui, &target.render_format(), 1.);
        assert!(painter.waiting.is_empty());
        result?;
        let mut frame = target.begin_frame().unwrap();
        {
            let mut pass = frame.render_pass().begin().unwrap();
            painter.paint(ui, &mut pass, 1.).unwrap();
        }
        frame.finish().unwrap();
        Ok(target.read_rgba8().unwrap())
    };
    let mut kept = new(Page {
        text: "ab",
        value: "ab",
        size: 14.,
    });
    draw(&mut kept).unwrap();
    // The third page fails, because its large text exceeds the rasterizer's limit.
    for (text, value, size) in [
        ("xyz", "", 14.),
        ("MNOP", "value", 20.),
        ("QRST", "", 600.),
        ("QRST", "", 30.),
        ("ab", "xyz", 14.),
    ] {
        let page = kept.entity().clone();
        kept.runtime().update(|cx| {
            page.update(cx, |page, _| *page = Page { text, value, size });
        });
        let actual = draw(&mut kept);
        let expected = draw(&mut new(Page { text, value, size }));
        if size == 600. {
            assert!(actual.is_err() && expected.is_err());
        } else {
            assert!(actual.unwrap() == expected.unwrap(), "{text}");
        }
    }
}

/// Random pages in a small atlas, where each text can take the space of another one.
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn waiting_texts_use_the_atlas_like_texts_prepared_one_by_one() {
    use crate::*;
    #[derive(Clone)]
    struct Page(Vec<(usize, String, f32)>);
    impl View for Page {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .font_family("Source Sans 3")
                .children(self.0.iter().map(|(kind, text, size)| {
                    let element = match kind {
                        0 => text_input("").placeholder(text.clone()).into_element(),
                        // Enough paragraphs for chunks, with room for texts below.
                        1 | 2 => label(format!("{text}{}", "\n".repeat(16)))
                            .width(200.)
                            .height(30.)
                            .into_element(),
                        3 | 4 => label(text.clone()).width(200.).height(30.).into_element(),
                        // Moves the texts below it out of the window.
                        5 => column().height(300.).into_element(),
                        _ => label(text.clone()).into_element(),
                    };
                    element.font_size(*size)
                }))
        }
    }
    let graphics = pollster::block_on(GraphicsContext::headless()).unwrap();
    let mut target = graphics
        .create_framebuffer(
            rxui_draw::FramebufferOptions::new(300, 400)
                .usage(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC),
        )
        .unwrap();
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut random = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 20) as usize % n
    };
    // Texts come back, so that some find all their glyphs while others wait.
    let texts: Vec<String> = (0..12)
        .map(|_| {
            (0..1 + random(8))
                .map(|_| char::from(b'!' + random(90) as u8))
                .collect()
        })
        .collect();
    let (mut full, mut fitting, mut chunked) = (0, 0, 0);
    for max_pages in [1, 2, 4] {
        let [mut plain, mut waiting] = [true, false].map(|one_by_one| {
            let mut test = TestUi::new(&graphics, [300, 400], Page(Vec::new())).unwrap();
            let painter = test.painter_mut();
            painter.one_by_one = one_by_one;
            *painter.painter().text() = rxui_draw::TextRenderer::with_options(
                &graphics,
                rxui_draw::TextRendererOptions {
                    page_size: 100,
                    max_pages,
                    ..Default::default()
                },
            )
            .unwrap();
            let font = include_bytes!("../tests/fonts/SourceSans3-Regular.otf");
            painter.register_font(font.to_vec()).unwrap();
            test
        });
        for step in 0..60 {
            let rows = (0..2 + random(6)).map(|_| {
                let text = texts[random(texts.len())].clone();
                (random(10), text, [9., 13., 20.][random(3)])
            });
            let page = Page(rows.collect());
            let mut results = [&mut plain, &mut waiting].map(|test| {
                let entity = test.entity().clone();
                let page = page.clone();
                test.runtime()
                    .update(|cx| entity.update(cx, |old, _| *old = page));
                test.prepare().unwrap();
                let (_, ui, painter) = test.parts();
                painter.prepare(ui, &target.render_format(), 1.).unwrap();
                let mut frame = target.begin_frame().unwrap();
                {
                    let mut pass = frame.render_pass().begin().unwrap();
                    painter.paint(ui, &mut pass, 1.).unwrap();
                }
                frame.finish().unwrap();
                let pixels = target.read_rgba8().unwrap();
                let stats = painter.painter().text().stats();
                let counts = [
                    stats.cache_hits,
                    stats.cache_misses,
                    stats.uploaded_bytes,
                    stats.live_pages as u64,
                    stats.cached_glyphs as u64,
                ];
                let chunked = painter.texts.values().any(|text| text.chunks.is_some());
                (counts, painter.text_atlas_full(ui), pixels, chunked)
            });
            let [plain, waiting] = &mut results;
            assert_eq!(plain.0, waiting.0, "{max_pages} pages, step {step}");
            assert_eq!(plain.1, waiting.1, "{max_pages} pages, step {step}");
            assert!(plain.2 == waiting.2, "{max_pages} pages, step {step}");
            chunked += usize::from(plain.3);
            full += usize::from(plain.1);
            fitting += usize::from(!plain.1);
        }
    }
    assert!(
        full > 5 && fitting > 5 && chunked > 5,
        "{full} full, {fitting} not, {chunked} with chunks"
    );
}
