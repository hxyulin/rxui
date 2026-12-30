//! The shapes of a canvas look the same on each backend, at the start and after changes.
use super::{Screen, assert_close, difference, engine, new_screen, pixel, save, screens};
use rxui::{
    Canvas, Color, Entity, Plot, Series, Stroke, Transform, Ui, View,
    embed::Window,
    render::{engine::Engine, text::TextEngine},
};

#[path = "../../tools/shared/canvas.rs"]
mod views;
use views::{Chart, Hud};

const SIZE: [f32; 2] = [500., 320.];
const WHITE: Color = Color::rgba(255, 255, 255, 255);

/// A window with a screen for each backend.
struct Shown {
    window: Window,
    engine: Engine,
    screens: Vec<(&'static str, Box<dyn Screen>)>,
    size: [u32; 2],
}
impl Shown {
    fn new<V: View>(view: &Entity<V>, scale: f32) -> Self {
        let size = SIZE.map(|v| (v * scale) as u32);
        Self {
            window: Window::new(view, SIZE, scale),
            engine: engine(),
            screens: screens(size),
            size,
        }
    }
    fn draw(&mut self) {
        self.window.set_background(Color::rgb(51, 64, 77));
        self.window.frame(&mut self.engine);
        let (size, glyphs) = (self.engine.texture_size(), self.engine.take_uploads());
        let frame = self.window.scene();
        for (_, screen) in &mut self.screens {
            screen.glyphs(size, &glyphs);
            screen.draw(&frame);
        }
    }
    /// Compares the backends with each other, and returns the picture of the first.
    fn compare(&mut self, name: &str) -> Vec<u8> {
        let mut pictures = Vec::new();
        for (backend, screen) in &mut self.screens {
            let picture = screen.read();
            save(&format!("{name}-{backend}"), &picture, self.size);
            pictures.push((*backend, picture));
        }
        for (backend, picture) in &pictures[1..] {
            let found = difference(&pictures[0].1, picture);
            println!("{name}, {backend}: largest and number {found:?}");
            assert_close(backend, picture, "wgpu", &pictures[0].1, 1);
        }
        pictures.swap_remove(0).1
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_chart_looks_the_same_and_scrolls() {
    for (scale, jump) in [(1., 1), (1.25, 30), (2., 7)] {
        let view = Entity::new(Chart {
            jump,
            ..Chart::new(600, 500)
        });
        let mut shown = Shown::new(&view, scale);
        shown.draw();
        shown.compare(&format!("chart-{scale}"));
        for t in 500..640 {
            view.read(|v| v.push(t));
            shown.draw();
        }
        let old = shown.compare(&format!("chart-scrolled-{scale}"));
        // A new window with the same samples.
        let mut new = Shown::new(&view, scale);
        new.draw();
        assert_eq!(difference(&old, &new.compare("chart-new")), (0, 0));
    }
}
#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_hud_looks_the_same_and_moves() {
    for scale in [1., 1.25, 2.] {
        let view = Entity::new(Hud::new());
        let mut shown = Shown::new(&view, scale);
        shown.draw();
        shown.compare(&format!("hud-{scale}"));
        for step in 0..8 {
            view.read(|v| match step % 2 {
                0 => v.heat.set(step as f32 / 8.),
                _ => v.yaw.set(step as f32 * 0.3),
            });
            shown.draw();
        }
        let old = shown.compare(&format!("hud-moved-{scale}"));
        let mut new = Shown::new(&view, scale);
        new.draw();
        assert_eq!(difference(&old, &new.compare("hud-new")), (0, 0));
    }
}

/// Shapes at the limits: thin, short, with alpha, and with ends of both kinds.
struct Shapes(Series);
impl View for Shapes {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.canvas(Self::draw);
    }
}
impl Shapes {
    fn draw(&self, c: &mut Canvas) {
        let half = Color::rgba(255, 255, 255, 128);
        for (i, width) in [0.3, 0.7, 1., 1.6, 3., 9.].into_iter().enumerate() {
            let y = 10. + i as f32 * 12.;
            for (x, flat) in [(10., false), (120., true)] {
                let stroke = Stroke::new(width, half);
                let stroke = if flat { stroke.flat() } else { stroke };
                c.line([x, y], [x + 40., y], stroke);
                c.line([x + 55., y], [x + 95., y + 9.3], stroke);
                let angles = 0.3..0.5 + i as f32;
                c.arc([x + 250., y + 40.], 8. + i as f32 * 6., angles, stroke);
            }
        }
        let dot = Stroke::new(8., WHITE);
        c.line([10., 100.], [10., 100.], dot);
        c.line([30., 100.], [30.5, 100.], dot.flat());
        // Even at the joins, and a star with a hole.
        let star: Vec<_> = (0..5)
            .map(|i| {
                let angle = i as f32 * 2.513_274;
                [70. + angle.sin() * 40., 160. - angle.cos() * 40.]
            })
            .collect();
        c.fill_polygon(&star, half);
        c.transformed(Transform::offset([100., 0.]), |c| {
            c.polygon(&star, Stroke::new(6., half));
        });
        let zigzag: Vec<_> = (0..200)
            .map(|i| [240. + i as f32, if i % 2 == 0 { 120. } else { 200. }])
            .collect();
        c.polyline(&zigzag, Stroke::new(2., half));
        c.transformed(
            Transform::offset([40., 260.]) * Transform::rotation(0.4),
            |c| {
                c.fill_rect([-20., -10., 40., 20.], 4., WHITE);
            },
        );
        c.fill_rect([100.5, 250.25, 40., 20.], 4., half);
        let plot = Plot::new([160., 220., 330., 90.], -1. ..1.);
        c.series(&self.0, &plot, Stroke::new(3., half));
        // Cut at the sides, and far more samples than pixels.
        c.series(&self.0, &plot.samples(100. ..6000.), Stroke::new(1., WHITE));
    }
}
#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn shapes_at_the_limits_look_the_same() {
    for scale in [1., 1.25, 2.] {
        let series = Series::new(300);
        series.extend((0..300).map(|i| (i as f32 * 0.2).sin() * 1.1));
        let mut shown = Shown::new(&Entity::new(Shapes(series)), scale);
        shown.draw();
        let picture = shown.compare(&format!("shapes-{scale}"));
        // The edges go twice around the middle of a star.
        let at =
            |x: f32, y: f32| pixel(&picture, shown.size[0], [x, y].map(|v| (v * scale) as u32));
        assert_eq!(at(70., 160.), at(5., 310.));
        assert_ne!(at(70., 132.), at(5., 310.));
    }
}
/// The picture of one backend does not depend on what was drawn before.
#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_scene_that_grows_keeps_its_points() {
    for name in super::NAMES {
        let view = Entity::new(Chart::new(3000, 100));
        let mut shown = Shown::new(&view, 1.);
        shown.screens = vec![(name, new_screen(name, shown.size))];
        for t in 100..130 {
            view.read(|v| (0..t).for_each(|i| v.push(t * 200 + i)));
            if t % 10 == 0 {
                shown.window.invalidate_scene();
            }
            shown.draw();
        }
        let old = shown.compare("grown");
        let mut new = Shown::new(&view, 1.);
        new.screens = vec![(name, new_screen(name, new.size))];
        new.draw();
        assert_eq!(
            difference(&old, &new.compare("grown-new")),
            (0, 0),
            "{name}"
        );
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn curves_match_at_different_scales() {
    use rxui::CanvasPath;
    struct Curves;
    impl View for Curves {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                let mut path = CanvasPath::new([0., 80.]);
                path.cubic_to([0., 0.], [160., 0.], [160., 80.]);
                path.quadratic_to([80., 120.], [0., 80.]);
                c.transformed(Transform::offset([50., 10.]) * Transform::scale(2.), |c| {
                    c.fill_path(&path, Color::rgba(70, 180, 210, 147));
                    c.stroke_path(&path, Stroke::new(2., WHITE));
                });
            })
            .fill();
        }
    }
    for scale in [1., 1.25, 2.] {
        let mut shown = Shown::new(&Entity::new(Curves), scale);
        shown.draw();
        let picture = shown.compare(&format!("curves-{scale}"));
        let at = |y: f32| {
            pixel(
                &picture,
                shown.size[0],
                [230., y].map(|v| (v * scale) as u32),
            )
        };
        assert_ne!(at(120.), at(250.));
        assert_eq!(at(50.), [255; 4]);
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn clipped_mesh_and_gradient_match_at_different_scales() {
    use rxui::{Gradient, MeshVertex};
    struct Mesh;
    impl View for Mesh {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                c.fill_gradient(
                    [0., 0., 240., 240.],
                    10.,
                    Gradient::down(Color::rgb(25, 50, 80), Color::rgb(20, 40, 60)),
                );
                let vertices = [
                    MeshVertex::new([0., 0.], Color::rgb(255, 0, 0)),
                    MeshVertex::new([160., 0.], Color::rgba(0, 255, 0, 150)),
                    MeshVertex::new([160., 160.], Color::rgb(0, 0, 255)),
                    MeshVertex::new([0., 160.], WHITE),
                ];
                c.clipped([32., 32., 128., 120.], |c| {
                    c.transformed(Transform::offset([16., 16.]), |c| {
                        c.mesh(&vertices, &[0, 1, 2, 0, 3, 2])
                    })
                });
            })
            .fill();
        }
    }
    for scale in [1., 1.25, 2.] {
        let mut shown = Shown::new(&Entity::new(Mesh), scale);
        shown.draw();
        let p = shown.compare(&format!("mesh-{scale}"));
        let at = |x: f32, y: f32| pixel(&p, shown.size[0], [x, y].map(|v| (v * scale) as u32));
        assert!(at(40., 40.)[0] > at(140., 140.)[0]);
        assert_eq!(at(24., 40.), at(200., 40.));
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn tessellated_contours_match_at_different_scales() {
    struct Long;
    impl View for Long {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                let mut points: Vec<_> = (0..=1024).map(|i| [40. + i as f32 / 4., 40.]).collect();
                points.extend([[296., 200.], [160., 200.], [160., 120.], [40., 120.]]);
                c.fill_polygon(&points, Color::rgba(100, 200, 170, 175));
                c.polyline(&points, Stroke::new(8., WHITE));
            })
            .fill();
        }
    }
    for scale in [1., 1.25, 2.] {
        let mut shown = Shown::new(&Entity::new(Long), scale);
        shown.draw();
        let p = shown.compare(&format!("long-path-{scale}"));
        let at = |x: f32, y: f32| pixel(&p, shown.size[0], [x, y].map(|v| (v * scale) as u32));
        assert_eq!(at(240., 200.), [255; 4]);
        assert_ne!(at(220., 160.), at(60., 160.));
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn moving_layer_clips_inherit_round_corners() {
    use rxui::{MeshVertex, Value};
    struct Panel {
        offset: Value<[f32; 2]>,
        width: Value<f32>,
    }
    impl View for Panel {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas_layers()
                .width(160.)
                .height(160.)
                .radius(32.)
                .clip()
                .translate(&self.offset)
                .layer(|_, c| c.fill_rect([0., 0., 160., 160.], 0., Color::rgb(80, 40, 20)))
                .layer(|s, c| {
                    let verts = [[0., 0.], [160., 0.], [160., 160.], [0., 160.]]
                        .map(|p| MeshVertex::new(p, WHITE));
                    let draw = |c: &mut Canvas| c.mesh(&verts, &[0, 1, 2, 0, 2, 3]);
                    if s.width.get() > 0. {
                        c.clipped([0., 0., s.width.get(), 160.], draw);
                    } else {
                        draw(c);
                    }
                });
        }
    }
    let view = Entity::new(Panel {
        offset: Value::new([0.; 2]),
        width: Value::new(100.),
    });
    let mut shown = Shown::new(&view, 1.);
    for (step, (x, w)) in [(0., 100.), (40., 100.), (40., 60.), (40., 0.), (60., 80.)]
        .into_iter()
        .enumerate()
    {
        view.read(|s| {
            s.offset.set([x, 0.]);
            s.width.set(w);
        });
        shown.draw();
        let p = shown.compare(&format!("moving-layer-{step}"));
        let at = |dx, y| pixel(&p, shown.size[0], [x as u32 + dx, y]);
        assert_ne!(at(1, 1), [255; 4]);
        assert_eq!(at(40, 40), [255; 4]);
        assert_eq!(at(80, 40) == [255; 4], w == 0. || w > 80.);
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn radial_gradients_match() {
    struct Radial;
    impl View for Radial {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                c.fill_gradient(
                    [12., 16., 300., 200.],
                    24.,
                    rxui::Gradient::radial(WHITE, Color::rgba(10, 30, 80, 130)),
                )
            })
            .fill();
        }
    }
    for scale in [1., 1.25, 2.] {
        let mut shown = Shown::new(&Entity::new(Radial), scale);
        shown.draw();
        let p = shown.compare("radial");
        assert!(pixel(&p, shown.size[0], [162., 116.].map(|v| (v * scale) as u32))[0] > 250);
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn textured_mesh_matches_after_replacing_the_image() {
    use rxui::{Image, TextureVertex, Value};
    struct Patch(Value<Image>);
    impl View for Patch {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|s, c| {
                let vertices = [
                    TextureVertex::new([0., 0.], [0., 0.]),
                    TextureVertex::new([160., 0.], [1., 0.]),
                    TextureVertex::new([200., 160.], [1., 1.]),
                    TextureVertex::new([0., 160.], [0., 1.]),
                ];
                c.transformed(Transform::offset([20., 20.]), |c| {
                    c.clipped([8., 0., 200., 160.], |c| {
                        c.textured_mesh(&s.0.get(), &vertices, &[0, 1, 2, 0, 3, 2, 0, 3, 9])
                    })
                });
            })
            .fill();
        }
    }
    let image = || {
        Image::from_rgba(
            [2, 2],
            vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 127,
            ],
        )
        .unwrap()
    };
    for scale in [1., 1.25, 2.] {
        let view = Entity::new(Patch(Value::new(image())));
        let mut shown = Shown::new(&view, scale);
        shown.draw();
        let p = shown.compare("textured");
        let at =
            |p: &[u8], x: f32, y: f32| pixel(p, shown.size[0], [x, y].map(|v| (v * scale) as u32));
        assert_eq!(at(&p, 40., 40.), [255, 0, 0, 255]);
        assert_eq!(at(&p, 40., 160.), [0, 0, 255, 255]);
        assert_ne!(at(&p, 24., 40.), [255, 0, 0, 255]);
        view.read(|s| {
            s.0.set(Image::from_rgba([1, 1], vec![0, 255, 0, 255]).unwrap())
        });
        shown.draw();
        let p = shown.compare("replaced");
        assert_eq!(
            pixel(&p, shown.size[0], [40., 40.].map(|v| (v * scale) as u32)),
            [0, 255, 0, 255]
        );
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn nested_curved_clip_matches_after_changes() {
    use rxui::{CanvasPath, Value};
    struct Badge(Value<bool>);
    impl View for Badge {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|s, c| {
                let mut path = CanvasPath::new([0., 0.]);
                path.quadratic_to([if s.0.get() { 160. } else { 0. }, 80.], [160., 160.]);
                path.line_to([160., 0.]);
                let mut second = CanvasPath::new([0., 0.]);
                second.line_to([160., 0.]);
                second.line_to([0., 160.]);
                c.clipped_path(&path, |c| {
                    c.clipped_path(&second, |c| {
                        c.fill_rect([0., 0., 160., 160.], 0., WHITE);
                    })
                });
            })
            .width(160.)
            .height(160.)
            .clip()
            .radius(12.);
        }
    }
    for scale in [1., 1.25, 2.] {
        let view = Entity::new(Badge(Value::default()));
        let mut shown = Shown::new(&view, scale);
        for flipped in [false, true, false] {
            view.read(|s| s.0.set(flipped));
            shown.draw();
            let p = shown.compare("clipped-path");
            let at = |x: f32, y: f32| pixel(&p, shown.size[0], [x, y].map(|v| (v * scale) as u32));
            assert_eq!(at(40., 40.) == [255; 4], !flipped);
            assert_ne!(at(130., 70.), [255; 4]);
        }
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn smoothed_tessellation_matches_at_sloping_edges() {
    struct Outline;
    impl View for Outline {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                let mut points: Vec<_> = (0..=300).map(|i| [40. + i as f32 / 2., 40.5]).collect();
                points.extend([[230., 130.], [170., 230.], [25., 140.]]);
                c.fill_polygon(&points, Color::rgba(200, 130, 50, 170));
                c.polyline(
                    &[[255., 95.], [305., 40.], [365., 140.], [390., 50.]],
                    Stroke::new(12., WHITE)
                        .flat()
                        .join(rxui::StrokeJoin::Miter(4.)),
                );
            })
            .fill();
        }
    }
    for scale in [1., 1.25, 2.] {
        let mut shown = Shown::new(&Entity::new(Outline), scale);
        shown.draw();
        shown.compare("smooth-slope");
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn retained_stroke_grid_follows_a_pan() {
    struct Outlines(rxui::Value<[f32; 2]>);
    impl View for Outlines {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas_layers().translate(&self.0).fill().layer(|_, c| {
                for (i, n) in [32, 127, 129, 256].into_iter().enumerate() {
                    let points: Vec<_> = (0..n)
                        .map(|j| {
                            let a = std::f32::consts::TAU * j as f32 / n as f32;
                            let r = 39. + 8. * (a * 8.).sin();
                            [60. + 110. * i as f32 + r * a.cos(), 88. + r * a.sin()]
                        })
                        .collect();
                    if i % 2 == 0 {
                        c.polyline(&points, Stroke::new(1.25, WHITE));
                    } else {
                        c.polygon(&points, Stroke::new(2., WHITE));
                    }
                }
            });
        }
    }
    for scale in [0.75, 1., 2.] {
        let view = Entity::new(Outlines(rxui::Value::default()));
        let mut shown = Shown::new(&view, scale);
        shown.draw();
        shown.compare("stroke-grid");
        view.read(|s| s.0.set([8.25, 52.]));
        shown.draw();
        assert!(shown.window.scene().writes.is_empty());
        shown.compare("stroke-grid-pan");
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn vector_artwork_and_gradient_bands_match() {
    use rxui::{CanvasPath, Gradient};
    struct Art(Vec<CanvasPath>);
    impl View for Art {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|s, c| {
                let stops = [(0.25, Color::rgba(40, 130, 210, 128)), (0.6, WHITE)];
                for (i, gradient) in [
                    Gradient::right(WHITE, Color::NONE),
                    Gradient::down(Color::NONE, WHITE),
                    Gradient::radial(WHITE, Color::hex(0x204060)),
                ]
                .into_iter()
                .enumerate()
                {
                    c.fill_gradient_stops(
                        [12. + i as f32 * 150., 8., 140., 151.],
                        17.,
                        gradient,
                        &stops,
                    );
                }
                c.fill_paths(&s.0, WHITE);
                for p in &s.0 {
                    c.stroke_dashed(p, Stroke::new(2., Color::hex(0x3388aa)), &[8., 4.], 3.);
                }
            })
            .fill();
        }
    }
    let paths =
        CanvasPath::from_svg("M20 180H260V280H20Z M60 230a30 30 0 1 0 60 0a30 30 0 1 0 -60 0z")
            .unwrap();
    let view = Entity::new(Art(paths));
    for scale in [1., 1.25, 2.] {
        let mut shown = Shown::new(&view, scale);
        shown.draw();
        shown.compare("vector-artwork");
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn clipped_dashes_and_translucent_trace_joins_match_at_each_scale() {
    use rxui::Dash;

    struct Traces;
    impl View for Traces {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                let ink = WHITE.with_alpha(0.5);
                let points: Vec<_> = (0..=64).map(|i| [24. + 6. * i as f32, 40.]).collect();
                c.trace(&points, Stroke::new(6., ink));
                c.dashed_trace(
                    &[[24., 80.], [120., 80.], [120., 120.]],
                    Stroke::new(6., ink),
                    &mut Dash::new(110., 10.),
                );
                c.clipped([24., 130., 380., 100.], |c| {
                    let mut dash = Dash::new(8., 8.);
                    let pen = Stroke::new(6., WHITE).flat();
                    c.dashed_trace(&[[-2_000_000., 160.], [2_000_000., 160.]], pen, &mut dash);
                    c.dashed_trace(&[[2_000_000., 200.], [0., 200.]], pen, &mut dash);
                    c.dashed_trace(
                        &[[24., 220.], [400., 220.]],
                        pen,
                        &mut Dash::new(0.125, 0.25),
                    );
                });
            })
            .fill();
        }
    }
    let view = Entity::new(Traces);
    for scale in [1., 1.25, 2.] {
        let mut shown = Shown::new(&view, scale);
        shown.draw();
        let image = shown.compare(&format!("traces-{scale}"));
        let at = |x: f32, y: f32| {
            pixel(
                &image,
                shown.size[0],
                [(x * scale) as u32, (y * scale) as u32],
            )
        };
        assert_eq!(at(120., 40.), at(60., 40.));
        assert_eq!(at(120., 80.), at(60., 40.));
        assert_ne!(at(60., 40.), at(8., 40.));
        assert_eq!(at(36., 160.), at(44., 200.));
        assert_ne!(at(36., 160.), at(44., 160.));
        assert_ne!(at(36., 220.), at(8., 220.));
    }
}
