//! Drawing with what WebGL2 offers must match drawing with everything.
use crate::framebuffer::tests::pixels;
use crate::text::{TextBuffer, TextStyle, TextSystem};
use crate::*;

/// The adapter's device, or one without storage buffers that keeps to the rules of GL.
async fn context(downlevel: bool) -> GraphicsContext {
    let base = GraphicsContext::headless().await.unwrap();
    if !downlevel {
        return base;
    }
    let (device, queue) = (base.adapter())
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_webgl2_defaults(),
            ..Default::default()
        })
        .await
        .unwrap();
    let (instance, adapter) = (base.instance().clone(), base.adapter().clone());
    let mut graphics = GraphicsContext::from_wgpu(instance, adapter, device, queue);
    assert!(graphics.data_textures());
    graphics.gl = true;
    graphics
}

/// Draws the same content with both devices and compares the pixels.
fn compare(draw: impl Fn(&GraphicsContext, &mut Painter, &mut Framebuffer) -> Vec<u8>) -> Vec<u8> {
    let render =
        |downlevel| {
            pollster::block_on(async {
                let g = context(downlevel).await;
                let errors = g.device().push_error_scope(wgpu::ErrorFilter::Validation);
                let mut target = g
                    .create_framebuffer(FramebufferOptions::new(64, 64).usage(
                        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                    ))
                    .unwrap();
                let bytes = draw(&g, &mut Painter::new(&g), &mut target);
                assert!(errors.pop().await.is_none(), "downlevel: {downlevel}");
                bytes
            })
        };
    let (full, downlevel) = (render(false), render(true));
    let largest = (full.iter().zip(&downlevel)).map(|(a, b)| a.abs_diff(*b));
    assert!(largest.max().unwrap() <= 2);
    assert!(full.as_chunks::<4>().0.iter().any(|p| *p != full[..4]));
    downlevel
}
fn paint(
    g: &GraphicsContext,
    painter: &mut Painter,
    target: &mut Framebuffer,
    draw: impl FnOnce(&mut PaintSession<'_, '_>),
) -> Vec<u8> {
    pixels(g, target, |frame| {
        let mut pass = frame.render_pass().begin().unwrap();
        draw(&mut painter.begin(&mut pass).unwrap());
    })
}
fn pixel(bytes: &[u8], x: usize, y: usize) -> [u8; 4] {
    bytes.as_chunks::<4>().0[y * 64 + x]
}

#[test]
#[ignore = "requires a GPU; run with -- --ignored"]
fn gradients_and_paths_match() {
    compare(|g, painter, target| {
        // Enough stops for more than one row of texels.
        let stops: Vec<_> = (0..1500)
            .map(|i| {
                let t = i as f32 / 1499.;
                GradientStop::new(t, [t, 1. - t, (t * 40.).fract() * 0.2, 1.])
            })
            .collect();
        let linear = g
            .create_brush(BrushOptions::linear([0., 0.], [64., 0.], &stops))
            .unwrap();
        let radial = g
            .create_brush(BrushOptions::radial([16., 48.], 14., &stops[..700]))
            .unwrap();
        let mut builder = Path::builder();
        builder
            .move_to([2., 34.])
            .line_to([30., 34.])
            .line_to([16., 62.]);
        builder.close();
        let path = builder.build().unwrap();
        let path = painter.prepare_path(&path, PathOptions::new()).unwrap();
        paint(g, painter, target, |paint| {
            let shape = ShapeDraw::rect(Rect::new(2., 2., 60., 28.), [1.; 4]);
            paint.draw_shape_with_brush(&linear, shape).unwrap();
            let white = PathDraw::new([1.; 4]);
            paint.draw_path_with_brush(&path, &radial, white).unwrap();
            let moved =
                PathDraw::new([0., 1., 0., 0.5]).transform(Transform2D::translation(32., 0.));
            paint.draw_path(&path, moved).unwrap();
        })
    });
}

#[test]
#[ignore = "requires a GPU; run with -- --ignored"]
fn points_match_across_rows_and_updates() {
    let bytes = compare(|g, painter, target| {
        // The ring starts in the middle of a row and wraps, and holds a gap.
        let mut ring = g
            .create_point_buffer(PointBufferOptions::new(5000).ring())
            .unwrap();
        let points: Vec<_> = (0..8300)
            .map(|i| match i {
                6000..6400 => Point2D::gap(),
                _ => Point2D::new([i as f32, (i as f32 * 0.005).sin()]),
            })
            .collect();
        for part in points.chunks(3100) {
            ring.append(part).unwrap();
        }
        ring.write(2000, &points[..1]).unwrap();
        ring.write(2000, &points[5300..5301]).unwrap();
        // Uploaded by the recording: more than a page, and after other points.
        let trace: Vec<_> = (0..9000)
            .map(|i| Point2D::new([i as f32 * 64. / 9000., 48. + (i as f32 * 0.002).cos() * 10.]))
            .collect();
        let mut bytes = Vec::new();
        // The second recording uploads only what changed.
        for shift in [0, 700] {
            bytes = paint(g, painter, target, |paint| {
                let line = PolylineDraw::new([1., 0.5, 0., 1.])
                    .width_pixels(2.)
                    .transform(Transform2D([
                        64. / 5000.,
                        0.,
                        0.,
                        10.,
                        -3300. * 64. / 5000.,
                        16.,
                    ]));
                paint.draw_polyline(&ring, line.clone()).unwrap();
                let markers = MarkerDraw::new([1.; 4])
                    .radius_pixels(2.)
                    .range(100..101)
                    .transform(line.transform);
                paint.draw_markers(&ring, markers).unwrap();
                let blue = || PolylineDraw::new([0., 0.5, 1., 1.]).width_pixels(2.);
                let extent = [64., 64.];
                paint
                    .draw_points([&trace[..10], &[]], extent, blue())
                    .unwrap();
                let (a, b) = trace[shift..].split_at(4000);
                paint.draw_points([a, b], extent, blue()).unwrap();
            });
        }
        bytes
    });
    // The gap, and the line beside it.
    let column = |x| (0..32).any(|y| pixel(&bytes, x, y)[0] > 0);
    assert!(!column(37) && column(30) && column(44));
}

#[test]
#[ignore = "requires a GPU; run with -- --ignored"]
fn images_and_their_draw_records_match() {
    compare(|g, painter, target| {
        let texture = g.create_texture(TextureOptions::new(4, 4)).unwrap();
        let texels: Vec<u8> = (0..16)
            .flat_map(|i: u8| {
                [
                    i * 16,
                    255 - i * 16,
                    80,
                    if i.is_multiple_of(3) { 0 } else { 90 + i * 11 },
                ]
            })
            .collect();
        texture.write(&texels).unwrap();
        let binding = painter
            .create_image_binding(texture.view(), TextureBindingOptions::new())
            .unwrap();
        // Every instance needs the transform of the draw.
        let draws: Vec<_> = (0..6)
            .map(|i| {
                TextureDraw::new(Rect::new(
                    (i % 3) as f32 * 10.,
                    (i / 3) as f32 * 10.,
                    9.,
                    9.,
                ))
            })
            .collect();
        let prepared = painter.textures().prepare_draws(&draws, [64.; 2]).unwrap();
        paint(g, painter, target, |paint| {
            let big = TextureDraw::new(Rect::new(1.5, 1.5, 30., 28.));
            paint.draw_image(&binding, big).unwrap();
            let moved = Transform2D([1.1, 0.1, -0.1, 1.1, 30., 34.]);
            let mut paint = paint.transformed(moved).unwrap();
            paint.draw_prepared_images(&binding, &prepared).unwrap();
        })
    });
}

#[test]
#[ignore = "requires a GPU; run with -- --ignored"]
fn long_texts_match() {
    let bytes = compare(|g, painter, target| {
        let mut system = TextSystem::new();
        system
            .load_font(include_bytes!("../tests/fonts/TestColor.ttf"))
            .unwrap();
        let style = TextStyle::new()
            .family("RXUI drawing Test Color")
            .font_size(8.)
            .line_height(9.);
        // Past the size that is copied with the draw. Two texts share one buffer.
        let layouts = ["M", "MM"].map(|text| {
            let mut buffer = TextBuffer::new();
            let lines = vec![text.repeat(16); 6].join("\n");
            buffer.set_text(&lines, style.clone()).unwrap();
            buffer.layout(&mut system).unwrap()
        });
        let options = TextRasterOptions::new();
        let texts = painter.prepare_texts(&layouts, options).unwrap();
        paint(g, painter, target, |paint| {
            for (i, text) in texts.iter().enumerate() {
                assert!(text.glyph_count() > 48);
                let draw = TextDraw::new([0., 0.])
                    .color([1., i as f32, 0., 1.])
                    .transform(Transform2D([0.25, 0., 0., 0.5, 1., i as f32 * 32.]));
                paint.draw_text(text, draw).unwrap();
            }
        })
    });
    // The last line of each text.
    let drawn = |rows: std::ops::Range<usize>| {
        rows.into_iter()
            .any(|y| (0..64).any(|x| pixel(&bytes, x, y)[0] > 40))
    };
    assert!(drawn(22..28) && drawn(54..60));
}
