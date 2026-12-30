//! Canvases and series in a window.
use super::*;
use crate::{Align, Canvas, Plot, PointerButton, Series, Stroke, TextStyle, Transform, Ui, Value};
use std::{cell::Cell, rc::Rc};

const RED: Color = Color::rgba(255, 0, 0, 255);

struct Chart {
    lines: Vec<Series>,
    color: Value<Color>,
    shown: Value<bool>,
    draws: Rc<Cell<u32>>,
    pressed: Value<Option<u32>>,
}
impl Chart {
    fn new() -> Self {
        Self {
            lines: (0..3).map(|_| Series::new(40)).collect(),
            color: Value::new(RED),
            shown: Value::new(true),
            draws: Rc::default(),
            pressed: Value::new(None),
        }
    }
    fn draw(&self, c: &mut Canvas) {
        self.draws.set(self.draws.get() + 1);
        let [w, h] = c.size();
        c.fill_rect([0., h - 1., w, 1.], 0., self.color.get());
        for line in &self.lines {
            let plot = Plot::new([0., 0., w, h - 1.], 0. ..1.);
            c.series(line, &plot, Stroke::new(2., RED));
        }
        c.text(
            [w, 0.],
            "ab",
            TextStyle::new(10., RED).align(Align::End, Align::Start),
        );
        c.target(1, |c| {
            c.fill_circle([50., 50.], 10., RED);
            c.target(2, |c| {
                c.transformed(Transform::offset([100., 50.]), |c| {
                    let corners = [[-10., -10.], [10., -10.], [0., 10.]];
                    c.fill_polygon(&corners, RED);
                });
            });
        });
    }
}
impl View for Chart {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label("above").height(20.);
        ui.when(
            |this| this.shown.get(),
            |_, ui| {
                ui.canvas(Self::draw).on_pointer_down(|this, e, _| {
                    this.pressed.set(e.target);
                });
            },
        );
        ui.label("below").height(20.);
    }
}
/// Compares the samples of the screen with those of the series.
fn check(test: &Test<Chart>) {
    let mut found = 0;
    for draw in &test.screen.draws {
        let Draw::Instances(range) = draw else {
            continue;
        };
        for i in range.start as usize..range.end as usize {
            if test.screen.buffer[i].space_kind >> 24 != Shape::Series as u32 {
                continue;
            }
            let series = test.view.peek(|v| v.lines[found].clone());
            let mut wanted = vec![series.head(0.)];
            series.write(0..series.entries(), &mut wanted);
            let shown = &test.screen.buffer[i + 1..][..wanted.len()];
            let [size, first, count, ..] = *wanted[0].numbers();
            assert_eq!(shown[0].numbers()[..3], wanted[0].numbers()[..3]);
            for n in 0..count as usize {
                let at = (first as usize + n) % size as usize;
                let number =
                    |all: &[Instance]| all[1 + at / Instance::DATA].numbers()[at % Instance::DATA];
                assert_eq!(number(shown), number(&wanted), "sample {n}");
            }
            found += 1;
        }
    }
    let shown = test.view.peek(|v| v.shown.get());
    assert_eq!(found, if shown { 3 } else { 0 });
}

#[test]
fn a_sample_writes_two_entries_and_runs_nothing() {
    let mut test = Test::new(Chart::new());
    // The check draws everything again.
    test.window.set_checks(false);
    let (line, draws) = test.view.peek(|v| (v.lines[1].clone(), v.draws.clone()));
    let before = draws.get();
    for i in 0..100 {
        line.push(i as f32 / 100.);
        let counts = test.frame();
        assert_eq!(
            (counts.canvases, counts.bindings, counts.laid_out),
            (0, 0, 0)
        );
        assert_eq!((counts.instances, counts.draws), (2, 1), "{i}");
        check(&test);
    }
    assert_eq!(draws.get(), before);
    line.clear();
    assert_eq!(test.frame().instances, 1);
    check(&test);
}
#[test]
fn a_value_draws_the_canvas_again() {
    let mut test = Test::new(Chart::new());
    // The check draws everything again.
    test.window.set_checks(false);
    let (color, draws) = test.view.peek(|v| (v.color.clone(), v.draws.clone()));
    let before = draws.get();
    let counts = test.frame();
    assert_eq!((counts.instances, draws.get()), (0, before));
    color.set(Color::rgba(0, 9, 0, 255));
    let counts = test.frame();
    assert_eq!((counts.canvases, counts.parts, counts.laid_out), (1, 0, 0));
    assert_eq!(draws.get(), before + 1);
    test.compare_with_new("another color");
    // A new size does too, and a move of the element does not.
    let before = draws.get();
    test.window.resize([500., 300.], 1.);
    test.frame();
    assert_eq!(draws.get(), before + 1);
    test.compare_with_new("another size");
}
#[test]
fn samples_and_other_changes_mix() {
    let mut test = Test::new(Chart::new());
    let (lines, color, shown) = test
        .view
        .peek(|v| (v.lines.clone(), v.color.clone(), v.shown.clone()));
    let mut state = 12345u32;
    let mut below = |n: u32| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state % n
    };
    for step in 0..400 {
        for _ in 0..1 + below(3) {
            let line = &lines[below(3) as usize];
            match below(12) {
                0 => color.set(Color(below(1 << 30))),
                1 => shown.set(below(3) > 0),
                2 => line.clear(),
                3 => line.extend((0..below(90)).map(|v| v as f32 / 90.)),
                4 => test.window.resize([300. + below(3) as f32, 300.], 1.),
                5 => test.window.resize([300., 300.], 1. + below(2) as f32),
                6 => test.window.invalidate_scene(),
                _ => line.push(below(100) as f32 / 100.),
            }
        }
        test.frame();
        check(&test);
        if step % 20 == 0 {
            let scale = test.window.tree.scene.scale_factor;
            if scale == 1. {
                test.compare_with_new("random changes");
            }
        }
    }
}
#[test]
fn the_pointer_finds_shapes() {
    let mut test = Test::new(Chart::new());
    let pressed = test.view.peek(|v| v.pressed.clone());
    for (at, target) in [
        ([50., 50.], Some(1)),
        ([59., 59.], None),
        ([100., 45.], Some(2)),
        ([108., 58.], None),
        ([200., 50.], None),
    ] {
        test.window.pointer_moved([at[0], at[1] + 20.]);
        test.window.pointer_pressed(PointerButton::Primary);
        test.window.pointer_released(PointerButton::Primary);
        assert_eq!(pressed.get(), target, "{at:?}");
    }
}
#[test]
fn a_text_has_its_point_at_a_side() {
    let test = Test::new(Chart::new());
    let glyphs: Vec<_> = (test.screen.shown().into_iter())
        .filter(|s| s.glyph == 'a' || s.glyph == 'b')
        .map(|s| s.rect)
        .collect();
    let end = glyphs.iter().map(|r| r[0] + r[2]).fold(0., f32::max);
    assert!((end - 400.).abs() <= 1., "{glyphs:?}");
}
#[test]
fn transforms_add_up() {
    let quarter = Transform::rotation(std::f32::consts::FRAC_PI_2);
    let all = Transform::offset([10., 20.]) * quarter * Transform::scale(2.);
    let [x, y] = all.apply([3., 0.]);
    assert!((x - 10.).abs() < 1e-5 && (y - 26.).abs() < 1e-5, "{x} {y}");
}
/// The entry with the state is all that says where the line is.
#[test]
fn a_line_can_jump() {
    let series = Series::new(10);
    let plot = Plot::new([0., 0., 90., 10.], 0. ..1.).scroll_step(4);
    let mut starts = Vec::new();
    for n in 0..20 {
        series.push(0.5);
        starts.push(plot.point(&series, 0, 0.)[0] / 10.);
        let last = plot.point(&series, n, 0.)[0];
        assert!((0. ..=90.).contains(&last), "{n} {last}");
    }
    let wanted = [0., -4., -8., -12.];
    let of = |n: usize| wanted[n.saturating_sub(9).div_ceil(4)];
    assert_eq!(starts, (0..20).map(of).collect::<Vec<_>>());
}
#[test]
fn a_plot_finds_its_samples() {
    let series = Series::new(11);
    series.extend((0..15).map(|v| v as f32));
    let plot = Plot::new([10., 0., 100., 50.], 0. ..20.);
    assert_eq!(plot.point(&series, 5, 10.), [20., 25.]);
    assert_eq!(plot.sample_at(&series, 21.), Some(5));
    assert_eq!(plot.sample_at(&series, 200.), None);
    let plot = plot.samples(0. ..20.);
    assert_eq!(plot.point(&series, 5, 10.), [35., 25.]);
    assert_eq!(plot.sample_at(&series, 11.), None);
}

/// Draws with the CPU backend, and gives the areas that changed in each frame.
fn damages<V: View>(view: &Entity<V>) -> impl FnMut() -> Vec<crate::cpu::Area> {
    let mut frame = pictures(view);
    move || frame().0
}
/// The same with all pixels.
fn pictures<V: View>(view: &Entity<V>) -> impl FnMut() -> (Vec<crate::cpu::Area>, Vec<u8>) {
    use crate::{
        cpu::{Cpu, CpuScene, CpuTarget, Format},
        scene::Backend,
    };
    let mut engine = FakeText::default();
    let mut window = Window::new(view, [300., 200.], 1.);
    let (mut cpu, mut scene) = (Cpu::new(), CpuScene::default());
    let mut pixels = vec![0; 300 * 200 * 4];
    let mut age = 0;
    move || {
        window.frame(&mut engine);
        let target = CpuTarget {
            pixels: &mut pixels,
            stride: 300 * 4,
            format: Format::Rgba,
            age,
            newest: None,
            is_layer: false,
        };
        cpu.draw(&mut scene, &window.scene(), target).unwrap();
        age = 1;
        (scene.damage().to_vec(), pixels.clone())
    }
}
/// A dial over a large plate.
struct Dial {
    angle: Value<f32>,
}
impl View for Dial {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.canvas(|this: &Self, c| {
            c.fill_rect([0., 0., 300., 200.], 0., RED);
            c.line([0., 0.], [300., 200.], Stroke::new(3., RED));
            c.arc(
                [200., 100.],
                20.,
                0. ..this.angle.get(),
                Stroke::new(4., RED),
            );
        });
    }
}

#[test]
fn a_changed_arc_damages_only_its_place() {
    let view = Entity::new(Dial {
        angle: Value::new(1.),
    });
    let mut frame = damages(&view);
    frame();
    assert!(frame().is_empty());
    view.peek(|v| v.angle.set(2.));
    let damage = frame();
    assert!(!damage.is_empty());
    for area in damage {
        let [left, top, right, bottom] = area.0;
        assert!(
            left >= 175 && top >= 75 && right <= 225 && bottom <= 125,
            "{area:?}"
        );
    }
}

/// A chart of a series that is full, and scrolls by 10 samples at once.
struct Jumping {
    line: Series,
}
impl View for Jumping {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.canvas(|this: &Self, c| {
            let plot = Plot::new([0., 0., 300., 200.], 0. ..1.).scroll_step(10);
            c.series(&this.line, &plot, Stroke::new(2., RED));
        });
    }
}

#[test]
fn a_full_series_changes_all_columns_only_when_it_jumps() {
    let line = Series::new(100);
    line.extend((0..100).map(|i| (i % 7) as f32 / 7.));
    let view = Entity::new(Jumping { line: line.clone() });
    let mut frame = damages(&view);
    frame();
    for i in 0..40 {
        line.push((i % 5) as f32 / 5.);
        let columns: i32 = frame().iter().map(|a| a.0[2] - a.0[0]).sum();
        // Each sample has three columns, and both ends of the line can change.
        assert_eq!(columns > 40, i % 10 == 0, "{i}: {columns}");
    }
}

/// Shows the newest sample of a line below another one.
struct Readout {
    line: Series,
    follows: bool,
}
impl View for Readout {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.canvas(|this, c| {
            let plot = Plot::new([0., 0., 100., 10.], 0. ..1.);
            let number = plot.sample_at(&this.line, 100.);
            if this.follows {
                this.line.samples();
            }
            c.text(
                [0., 0.],
                format!("{number:?}"),
                TextStyle::new(10., RED).align(Align::Start, Align::Start),
            );
        });
    }
}
#[cfg(debug_assertions)]
#[test]
fn debug_builds_find_a_canvas_with_an_old_sample() {
    for follows in [false, true] {
        let line = Series::new(5);
        line.extend([0.; 5]);
        let mut test = Test::new(Readout {
            line: line.clone(),
            follows,
        });
        logged();
        // No listener runs, and nothing follows the series.
        line.push(1.);
        assert!(test.window.needs_frame());
        test.frame();
        let found = logged();
        assert_eq!(found.len(), usize::from(!follows), "{found:#?}");
        assert!(
            found
                .iter()
                .all(|l| l.contains("sample_at") && l.contains("canvas.rs:"))
        );
        let shown = if follows { "Some(5)" } else { "Some(4)" };
        assert_eq!(test.screen.text(), shown);
    }
}

#[test]
fn a_snapshot_stays_as_it_is() {
    let line = Series::new(4);
    line.extend([1., 2., 3., 4., 5.]);
    let old = line.snapshot();
    line.push(6.);
    assert_eq!((line.samples(), line.get(5)), (2..6, Some(6.)));
    assert_eq!(
        (old.samples(), old.get(1), old.get(5)),
        (1..5, Some(2.), None)
    );
    assert!(old != line);
    old.push(7.);
    assert_eq!((old.get(5), line.get(5)), (Some(7.), Some(6.)));
}
#[test]
fn a_line_can_start_at_the_right() {
    let line = Series::new(11);
    let left = Plot::new([10., 0., 100., 10.], 0. ..1.);
    let right = left.clone().from_right();
    let x = |plot: &Plot, n| plot.point(&line, n, 0.)[0];
    line.extend([0.; 3]);
    assert_eq!((x(&left, 0), x(&left, 2)), (10., 30.));
    assert_eq!((x(&right, 0), x(&right, 2)), (90., 110.));
    assert_eq!(right.sample_at(&line, 101.), Some(1));
    assert_eq!(right.sample_at(&line, 50.), None);
    // With jumps, there is room at the right for some new ones.
    let jumping = right.clone().scroll_step(5);
    assert_eq!(x(&jumping, 2), 80.);
    // Nothing moves when it becomes full, and both are the same then.
    line.extend([0.; 8]);
    for plot in [&left, &right, &jumping] {
        assert_eq!((x(plot, 0), x(plot, 10)), (10., 110.));
    }
    line.push(0.);
    assert_eq!((x(&right, 11), x(&jumping, 11)), (110., 70.));
    line.clear();
    line.push(0.);
    assert_eq!((x(&left, 12), x(&right, 12)), (10., 110.));
}

/// Charts with many more samples than pixels.
struct Dense {
    line: Series,
    scale: Value<f32>,
}
impl View for Dense {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.canvas(|this: &Self, c| {
            let scale = this.scale.get();
            let plot = |y: f32| Plot::new([0., y, 300. * scale, 45.], 0. ..1.);
            let plots = [
                plot(0.),
                plot(50.).scroll_step(500),
                plot(100.).samples(1000.5..9000.),
            ];
            for plot in plots {
                c.series(&this.line, &plot, Stroke::new(2., RED));
            }
        });
    }
}

#[test]
fn a_dense_series_has_the_pixels_of_a_new_window() {
    let line = Series::new(6000);
    let noise = |n: u64| (n * 7919 % 97) as f32 / 200. + (n as f32 / 300.).sin() / 4. + 0.25;
    let view = Entity::new(Dense {
        line: line.clone(),
        scale: Value::new(1.),
    });
    let mut frame = pictures(&view);
    for step in 0..60 {
        let end = line.known().end;
        let count = [1, 7, 40, 333, 0][step % 5];
        line.extend((end..end + count).map(|n| match n % 1000 {
            0..30 => f32::NAN,
            _ => noise(n),
        }));
        match step {
            10 | 45 => line.extend((0..7000).map(noise)),
            20 => view.peek(|v| v.scale.set(0.4)),
            30 => view.peek(|v| v.scale.set(1.)),
            40 => line.clear(),
            _ => {}
        }
        let (kept, new) = (frame().1, pictures(&view)().1);
        let most = kept.iter().zip(&new).map(|(a, b)| a.abs_diff(*b)).max();
        // A part of a line can be rounded in another way than the whole one.
        assert!(most <= Some(1), "{step}: {most:?}");
    }
}
/// The oldest and the newest samples are next to each other in the ring.
#[test]
fn a_dense_series_changes_all_columns_only_when_it_jumps() {
    struct Jumping(Series);
    impl View for Jumping {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|this: &Self, c| {
                let plot = Plot::new([0., 0., 300., 200.], 0. ..1.).scroll_step(300);
                c.series(&this.0, &plot, Stroke::new(2., RED));
            });
        }
    }
    let line = Series::new(3600);
    line.extend((0..3600).map(|i| (i % 7) as f32 / 7.));
    let view = Entity::new(Jumping(line.clone()));
    let mut frame = damages(&view);
    frame();
    for i in 0..60 {
        line.extend((0..10).map(|n| ((i + n) % 5) as f32 / 5.));
        let columns: i32 = frame().iter().map(|a| a.0[2] - a.0[0]).sum();
        assert_eq!(columns > 20, i % 30 == 0, "{i}: {columns}");
    }
}

#[test]
fn a_display_change_only_reruns_canvases_that_read_the_scale() {
    struct Model(Rc<Cell<f32>>);
    impl View for Model {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|this, canvas| this.0.set(canvas.scale_factor()))
                .fill();
            ui.canvas(|_, canvas| {
                let _ = canvas.size();
            })
            .fill();
        }
    }
    let scale = Rc::new(Cell::new(0.));
    let mut test = Test::new(Model(scale.clone()));
    test.window.set_checks(false);
    assert_eq!(scale.get(), 1.);
    test.window.resize([400., 300.], 1.5);
    assert_eq!(test.frame().canvases, 1);
    assert_eq!(scale.get(), 1.5);
    assert_eq!(test.frame().canvases, 0);
}

#[test]
fn affine_faces_share_projected_geometry_for_fills_clips_strokes_and_picking() {
    use crate::{CanvasPath, TestUi};
    struct Face(Value<Option<u32>>);
    impl View for Face {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                let mut square = CanvasPath::new([-1., -1.]);
                square.line_to([1., -1.]);
                square.line_to([1., 1.]);
                square.line_to([-1., 1.]);
                square.close();
                let face = square.transformed([14., 4., -6., -10., 30., 30.]);
                c.transformed(Transform::offset([10., 10.]) * Transform::scale(2.), |c| {
                    c.target(1, |c| c.fill_path(&face, RED));
                    c.clipped_path(&face, |c| {
                        c.target(2, |c| {
                            c.fill_rect([30., 0., 40., 60.], 0., Color::rgb(0, 0, 255));
                        });
                    });
                    c.target(3, |c| {
                        c.stroke_path(&face, Stroke::new(2., Color::rgb(0, 255, 0)));
                    });
                });
            })
            .fill()
            .on_pointer_down(|s, e, _| s.0.set(e.target));
        }
    }
    let mut t = TestUi::new(Face(Value::default()), [140., 140.]);
    let image = t.picture(1.);
    let background = image.pixel([1, 1]);
    for ([x, y], rgb, hit) in [
        ([60, 69], [255, 0, 0, 255], Some(1)),
        ([84, 75], [0, 0, 255, 255], Some(2)),
        ([42, 62], [0, 255, 0, 255], Some(3)),
        // Inside the projected bounding box but outside the face.
        ([100, 50], background, None),
    ] {
        assert_eq!(image.pixel([x, y]), rgb, "{x},{y}");
        t.click_at([x as f32 + 0.5, y as f32 + 0.5]);
        assert_eq!(t.read(|s| s.0.get()), hit, "{x},{y}");
    }
}

#[test]
fn transformed_curve_hits_match_the_fill_and_stroke() {
    use crate::{CanvasPath, TestUi};
    struct Curve(Value<Option<u32>>);
    impl View for Curve {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                c.transformed(Transform::offset([10., 10.]) * Transform::scale(2.), |c| {
                    let mut path = CanvasPath::new([0., 40.]);
                    path.quadratic_to([20., 0.], [40., 40.]);
                    c.target(1, |c| c.fill_path(&path, RED));
                    c.target(2, |c| {
                        c.stroke_path(&path, Stroke::new(2., Color::rgb(0, 255, 0)))
                    });
                });
            })
            .fill()
            .on_pointer_down(|s, e, _| s.0.set(e.target));
        }
    }
    let mut t = TestUi::new(Curve(Value::default()), [100., 100.]);
    let image = t.picture(1.);
    assert_eq!(image.pixel([50, 50]), [0, 255, 0, 255]);
    assert_eq!(image.pixel([50, 70]), [255, 0, 0, 255]);
    for (y, want) in [(50., Some(2)), (70., Some(1)), (30., None), (90., None)] {
        t.click_at([50., y]);
        assert_eq!(t.read(|s| s.0.get()), want);
    }
}

#[test]
fn canvas_gradients_share_the_box_renderer_and_hit_the_interior() {
    struct Panel(Value<bool>);
    impl View for Panel {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                c.target(1, |c| {
                    c.fill_gradient(
                        [0., 0., 80., 40.],
                        10.,
                        crate::Gradient::right(Color::NONE, RED),
                    )
                });
                c.fill_gradient(
                    [0., 40., 80., 40.],
                    0.,
                    crate::Gradient::down(RED, Color::rgb(0, 0, 255)),
                );
            })
            .fill()
            .on_pointer_down(|s, e, _| s.0.set(e.target == Some(1)));
        }
    }
    let mut t = crate::TestUi::new(Panel(Value::default()), [80., 80.]);
    let p = t.picture(1.);
    assert_ne!(p.pixel([10, 20]), p.pixel([70, 20]));
    assert!(p.pixel([40, 42])[0] > p.pixel([40, 77])[0]);
    t.click_at([40., 20.]);
    assert!(t.read(|s| s.0.get()));
    t.click_at([1., 1.]);
    assert!(!t.read(|s| s.0.get()));
}

#[test]
fn nested_target_ranges_resume_the_parent_and_skip_untargeted_overlays() {
    struct Panel(Value<Option<u32>>);
    impl View for Panel {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                c.target(1, |c| {
                    c.fill_rect([0., 0., 70., 60.], 0., RED);
                    c.target(2, |c| {
                        c.fill_rect([10., 0., 50., 60.], 0., RED);
                        c.target(3, |c| c.fill_rect([20., 0., 40., 60.], 0., RED));
                        c.target(4, |_| {});
                        c.fill_rect([30., 0., 30., 60.], 0., RED);
                    });
                    c.fill_rect([40., 0., 20., 60.], 0., RED);
                });
                c.target(5, |c| c.fill_rect([50., 0., 10., 60.], 0., RED));
                c.fill_rect([0., 0., 80., 60.], 0., RED);
            })
            .fill()
            .on_pointer_down(|s, e, _| s.0.set(e.target));
        }
    }
    let mut t = crate::TestUi::new(Panel(Value::default()), [80., 60.]);
    for (i, expected) in [1, 2, 3, 2, 1, 5, 1].into_iter().enumerate() {
        t.click_at([5. + i as f32 * 10., 30.]);
        assert_eq!(t.read(|s| s.0.get()), Some(expected));
    }
    t.click_at([75., 30.]);
    assert_eq!(t.read(|s| s.0.get()), None);
}

#[test]
fn nested_canvas_clips_follow_targets_and_restore_the_parent() {
    struct Panel(Value<Option<u32>>, Value<f32>);
    impl View for Panel {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|s, c| {
                let paint =
                    |c: &mut Canvas| c.target(3, |c| c.fill_rect([0., 0., 80., 80.], 0., RED));
                let width = s.1.get();
                if width == 0. {
                    paint(c);
                    return;
                }
                c.transformed(Transform::offset([10., 0.]), |c| {
                    c.clipped([0., 10., width, 50.], |c| {
                        c.clipped([10., 0., 60., 40.], paint);
                        c.clipped([0., 70., 10., 10.], |_| panic!());
                        c.fill_rect([0., 50., 80., 30.], 0., RED);
                    })
                });
                c.fill_rect([0., 70., 80., 10.], 0., RED);
            })
            .fill()
            .on_pointer_down(|s, e, _| {
                s.0.set(e.target);
                s.1.set((s.1.get() - 20.).max(0.));
            });
        }
    }
    let mut t = crate::TestUi::new(Panel(Value::default(), Value::new(40.)), [80., 80.]);
    let red = [255, 0, 0, 255];
    let p = t.picture(1.);
    for at in [[25, 15], [45, 15], [15, 55], [70, 75]] {
        assert_eq!(p.pixel(at), red);
    }
    for at in [[15, 15], [25, 5], [55, 15], [25, 45], [55, 55]] {
        assert_ne!(p.pixel(at), red);
    }
    t.click_at([15., 15.]);
    assert_eq!(t.read(|s| s.0.get()), None);
    assert_ne!(t.picture(1.).pixel([45, 15]), red);
    t.click_at([25., 15.]);
    assert_eq!(t.read(|s| s.0.get()), Some(3));
    assert_eq!(t.picture(1.).pixel([5, 5]), red);
}

#[test]
fn mesh_shared_edges_blend_once_and_targets_follow_triangles() {
    use crate::MeshVertex;
    struct Panel(Value<Option<u32>>);
    impl View for Panel {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                c.fill_rect([0., 0., 64., 64.], 0., Color::rgb(0, 0, 0));
                let vertices = [[0., 0.], [40., 0.], [40., 40.], [0., 40.], [f32::NAN, 0.]]
                    .map(|p| MeshVertex::new(p, Color::rgba(255, 0, 0, 128)));
                c.transformed(Transform::offset([10., 10.]), |c| {
                    c.target(1, |c| {
                        c.mesh(&vertices, &[0, 1, 2, 1, 1, 2, 0, 4, 1, 0, 8, 9, 0, 1])
                    });
                    c.target(2, |c| c.mesh(&vertices, &[0, 3, 2]));
                });
            })
            .fill()
            .on_pointer_down(|s, e, _| s.0.set(e.target));
        }
    }
    let mut t = crate::TestUi::new(Panel(Value::default()), [64., 64.]);
    let p = t.picture(1.);
    let red = p.pixel([35, 20]);
    assert!((185..=190).contains(&red[0]), "{red:?}");
    for i in 10..50 {
        assert_eq!(p.pixel([i, i]), red);
    }
    for (at, want) in [
        ([30., 20.], Some(1)),
        ([20., 30.], Some(2)),
        ([5., 10.], None),
    ] {
        t.click_at(at);
        assert_eq!(t.read(|s| s.0.get()), want);
    }
}

#[test]
fn long_contours_draw_and_pick_past_the_analytic_limit() {
    struct Long(Value<Option<u32>>);
    impl View for Long {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                let mut path = crate::CanvasPath::new([5., 5.]);
                for i in 1..=1000 {
                    path.line_to([5. + i as f32 / 20., 5.]);
                }
                path.line_to([55., 55.]);
                path.line_to([5., 55.]);
                c.target(5, |c| c.fill_path(&path, RED));
                let mut points: Vec<_> = (0..=1024).map(|i| [5. + i as f32 / 32., 70.]).collect();
                points.push([55., 70.]);
                c.target(6, |c| c.polyline(&points, Stroke::new(2., RED)));
                points.push([f32::NAN, 20.]);
                c.polyline(&points, Stroke::new(5., Color::rgb(0, 0, 255)));
            })
            .fill()
            .on_pointer_down(|s, e, _| s.0.set(e.target));
        }
    }
    let mut t = crate::TestUi::new(Long(Value::default()), [64., 80.]);
    let p = t.picture(1.);
    for at in [[10, 10], [50, 50], [52, 70]] {
        assert_eq!(p.pixel(at), [255, 0, 0, 255]);
    }
    for (at, want) in [
        ([50., 50.], Some(5)),
        ([52., 73.], Some(6)),
        ([58., 60.], None),
    ] {
        t.click_at(at);
        assert_eq!(t.read(|s| s.0.get()), want);
    }
}

#[test]
fn retained_layers_redraw_independently_and_share_targets() {
    struct Layers(Value<f32>, Value<Option<u32>>);
    impl View for Layers {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas_layers()
                .padding(5.)
                .fill()
                .layer(|_, c| {
                    assert_eq!(c.size(), [90., 70.]);
                    c.target(1, |c| c.fill_rect([0., 0., 110., 90.], 0., RED));
                })
                .layer(|s, c| {
                    c.clipped([0., 0., 75., 70.], |c| {
                        c.target(2, |c| {
                            c.fill_circle([s.0.get(), 20.], 15., Color::rgb(0, 255, 0))
                        })
                    })
                })
                .on_pointer_down(|s, e, _| s.1.set(e.target));
        }
    }
    let mut t = crate::TestUi::new(Layers(Value::new(20.), Value::default()), [100., 80.]);
    assert_eq!(t.picture(1.).pixel([25, 25]), [0, 255, 0, 255]);
    t.read(|s| s.0.clone()).set(70.);
    let frame = t.frame();
    assert_eq!((frame.canvases, frame.laid_out), (1, 0));
    let p = t.picture(1.);
    assert_eq!(p.pixel([25, 25]), [255, 0, 0, 255]);
    assert_eq!(p.pixel([75, 25]), [0, 255, 0, 255]);
    for (at, want) in [
        ([25., 25.], Some(1)),
        ([75., 25.], Some(2)),
        ([82., 25.], Some(1)),
        ([97., 25.], None),
    ] {
        t.click_at(at);
        assert_eq!(t.read(|s| s.1.get()), want);
    }
}

#[test]
fn radial_gradient_matches_a_background_and_follows_the_ellipse() {
    struct Panel;
    impl View for Panel {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let gradient = crate::Gradient::radial(RED, Color::rgb(0, 0, 255));
            ui.column().fill().show(|ui| {
                ui.block().width(101.).height(51.).background(gradient);
                ui.canvas(move |_, c| c.fill_gradient([0., 0., 101., 51.], 0., gradient))
                    .width(101.)
                    .height(51.);
            });
        }
    }
    let mut t = crate::TestUi::new(Panel, [101., 102.]);
    let p = t.picture(1.);
    assert_eq!(p.pixel([50, 25]), [255, 0, 0, 255]);
    assert_eq!(p.pixel([0, 0]), [0, 0, 255, 255]);
    for y in 0..51 {
        for x in 0..101 {
            assert_eq!(p.pixel([x, y]), p.pixel([x, y + 51]));
        }
    }
    assert!(p.pixel([75, 25])[0].abs_diff(p.pixel([50, 38])[0]) < 4);
}

#[test]
fn bevel_miter_and_flat_caps_change_paint_and_picking() {
    use crate::StrokeJoin::*;
    struct Joins(Value<Option<u32>>);
    impl View for Joins {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                for (id, join) in [Bevel, Miter(4.), Miter(1.)].into_iter().enumerate() {
                    let x = 20. + 60. * id as f32;
                    c.target(id as u32, |c| {
                        c.polyline(
                            &[
                                [x, 60.],
                                [x, 20.],
                                if id == 2 {
                                    [x + 20., 55.]
                                } else {
                                    [x + 30., 20.]
                                },
                            ],
                            Stroke::new(20., RED).flat().join(join),
                        )
                    });
                }
            })
            .fill()
            .on_pointer_down(|s, e, _| s.0.set(e.target));
        }
    }
    let mut t = crate::TestUi::new(Joins(Value::default()), [180., 80.]);
    let p = t.picture(1.);
    for (x, y, want) in [
        (12, 12, None),
        (72, 12, Some(1)),
        (132, 12, None),
        (15, 25, Some(0)),
        (20, 65, None),
    ] {
        assert_eq!(
            p.pixel([x, y]) == [255, 0, 0, 255],
            want.is_some(),
            "{x},{y}"
        );
        t.click_at([x as f32 + 0.5, y as f32 + 0.5]);
        assert_eq!(t.read(|s| s.0.get()), want);
    }
}

#[test]
fn path_clips_intersect_and_pick_after_equal_bounds_change() {
    struct Model(Value<bool>, Value<Option<u32>>);
    impl View for Model {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|s, c| {
                let mut mask = crate::CanvasPath::new([0., 0.]);
                mask.line_to(if s.0.get() { [0., 80.] } else { [80., 0.] });
                mask.line_to([80., 80.]);
                let mut inner = crate::CanvasPath::new([0., 0.]);
                inner.line_to([80., 0.]);
                inner.line_to([0., 80.]);
                c.transformed(Transform::offset([5., 5.]), |c| {
                    c.clipped_path(&mask, |c| {
                        c.clipped_path(&inner, |c| {
                            c.clipped([0., 0., 60., 60.], |c| {
                                c.target(1, |c| c.fill_rect([0., 0., 80., 80.], 0., RED))
                            })
                        })
                    })
                });
            })
            .fill()
            .on_pointer_down(|s, e, _| s.1.set(e.target));
        }
    }
    let mut t = crate::TestUi::new(Model(Value::default(), Value::default()), [90., 90.]);
    for flipped in [false, true, false] {
        t.read(|s| s.0.clone()).set(flipped);
        let p = t.picture(1.);
        for (x, y, hit) in [
            (40, 15, !flipped),
            (15, 40, flipped),
            (50, 60, false),
            (70, 10, false),
        ] {
            assert_eq!(p.pixel([x, y]) == [255, 0, 0, 255], hit, "{x},{y}");
            t.click_at([x as f32, y as f32]);
            assert_eq!(t.read(|s| s.1.get()), hit.then_some(1));
        }
    }
}

#[test]
fn tessellation_smooths_only_the_boundary_of_a_translucent_fill() {
    struct Shape;
    impl View for Shape {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                c.fill_rect([0., 0., 100., 100.], 0., Color::rgb(0, 0, 0));
                let mut points: Vec<_> = (0..=300).map(|i| [10. + i as f32 / 4., 10.5]).collect();
                points.extend([[85., 85.5], [10., 85.5]]);
                c.fill_polygon(&points, Color::rgba(255, 255, 255, 128));
            })
            .fill();
        }
    }
    let mut t = crate::TestUi::new(Shape, [100., 100.]);
    let p = t.picture(1.);
    let white = p.pixel([30, 30]);
    assert!((185..=190).contains(&white[0]));
    assert!((130..=145).contains(&p.pixel([50, 10])[0]));
    assert_eq!(p.pixel([50, 9])[0], 0);
    for y in 12..84 {
        for x in 12..84 {
            assert_eq!(p.pixel([x, y]), white, "{x},{y}");
        }
    }
}

#[test]
fn a_dense_stroke_can_keep_all_vertices() {
    struct Dense(Value<bool>);
    impl View for Dense {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|s, c| {
                let points: Vec<_> = (0..400)
                    .map(|i| [i as f32, 25. + (i % 2) as f32 * 0.08])
                    .collect();
                let stroke = Stroke::new(3., RED);
                c.polyline(
                    &points,
                    if s.0.get() {
                        stroke.preserve_points()
                    } else {
                        stroke
                    },
                );
            })
            .fill();
        }
    }
    let value = Value::default();
    let mut t = Test::new(Dense(value.clone()));
    value.set(true);
    assert!(t.frame().instances > 400);
    value.set(false);
    t.frame();
    assert!(
        t.screen
            .buffer
            .iter()
            .any(|i| i.space_kind >> 24 == Shape::Path as u32 && i.shape[0] == 2.)
    );
}

#[test]
fn gradient_background_can_start_transparent() {
    struct Panel;
    impl View for Panel {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.block()
                .fill()
                .background(crate::Gradient::radial(Color::NONE, RED));
        }
    }
    let mut t = crate::TestUi::new(Panel, [51., 51.]);
    let p = t.picture(1.);
    assert_eq!(p.pixel([0, 0]), [255, 0, 0, 255]);
    assert_ne!(p.pixel([25, 25]), p.pixel([0, 0]));
}

#[test]
fn a_textured_triangle_samples_uvs_and_picks_only_its_visible_area() {
    use crate::{Image, TextureVertex};
    struct Photo(Image, Value<Option<u32>>);
    impl View for Photo {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|s, c| {
                let vertices = [
                    TextureVertex::new([0., 0.], [1., 0.]),
                    TextureVertex::new([64., 0.], [0., 0.]),
                    TextureVertex::new([0., 64.], [1., 1.]),
                    TextureVertex::new([64., 64.], [0., f32::NAN]),
                ];
                c.target(3, |c| {
                    c.textured_mesh(&s.0, &vertices, &[2, 1, 0, 1, 2, 3, 1, 2, 99])
                });
            })
            .fill()
            .on_pointer_down(|s, e, _| s.1.set(e.target));
        }
    }
    let image = Image::from_rgba([2, 1], vec![255, 0, 0, 255, 0, 255, 0, 255]).unwrap();
    let mut t = crate::TestUi::new(Photo(image, Value::default()), [64., 64.]);
    let p = t.picture(1.);
    assert_eq!(p.pixel([4, 4]), [0, 255, 0, 255]);
    assert_eq!(p.pixel([55, 4]), [255, 0, 0, 255]);
    let [r, g, ..] = p.pixel([32, 4]);
    assert!(r > 175 && g > 175);
    t.click_at([55., 4.]);
    assert_eq!(t.read(|s| s.1.get()), Some(3));
    t.click_at([55., 55.]);
    assert_eq!(t.read(|s| s.1.get()), None);
}

#[test]
fn image_batches_stop_at_another_image_or_shape() {
    use crate::{Image, TextureVertex};
    struct Patches(Image, Image);
    impl View for Patches {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|s, c| {
                let quad = [[0., 0.], [20., 0.], [20., 20.], [0., 20.]]
                    .map(|p| TextureVertex::new(p, [0., 0.]));
                let patch = |c: &mut Canvas, image: &Image| {
                    c.textured_mesh(image, &quad, &[0, 1, 2, 0, 2, 3])
                };
                patch(c, &s.0);
                patch(c, &s.0);
                patch(c, &s.1);
                c.fill_rect([0., 0., 10., 10.], 0., RED);
                patch(c, &s.1);
            })
            .fill();
        }
    }
    let image = || Image::from_rgba([1, 1], vec![255; 4]).unwrap();
    let test = Test::new(Patches(image(), image()));
    let sizes: Vec<_> = test
        .screen
        .draws
        .iter()
        .filter_map(|d| match d {
            Draw::Image { instances, .. } => Some(instances.len()),
            _ => None,
        })
        .collect();
    assert_eq!(sizes, [4, 2, 2]);
}

#[test]
fn svg_contours_keep_holes_and_dashes_follow_the_offset() {
    use crate::CanvasPath;
    struct Badge(Vec<CanvasPath>, CanvasPath, Value<Option<u32>>);
    impl View for Badge {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|s, c| {
                c.target(1, |c| c.fill_paths(&s.0, RED));
                c.stroke_dashed(&s.1, Stroke::new(4., RED).flat(), &[10., 10.], 5.);
            })
            .fill()
            .on_pointer_down(|s, e, _| s.2.set(e.target));
        }
    }
    let contours =
        CanvasPath::from_svg("M5 5h50v50h-50z M20 30a10 10 0 1 0 20 0a10 10 0 1 0 -20 0z").unwrap();
    assert_eq!(contours.len(), 2);
    assert!(CanvasPath::from_svg("M2 3Q4").is_err());
    let line = CanvasPath::from_svg("M0 65H60").unwrap().remove(0);
    let mut t = crate::TestUi::new(Badge(contours, line, Value::default()), [70., 75.]);
    let p = t.picture(1.);
    let red = [255, 0, 0, 255];
    assert_eq!(p.pixel([10, 30]), red);
    assert_ne!(p.pixel([30, 30]), red);
    assert_eq!(p.pixel([2, 65]), red);
    assert_ne!(p.pixel([9, 65]), red);
    assert_eq!(p.pixel([18, 65]), red);
    for (at, expected) in [([10., 30.], Some(1)), ([30., 30.], None)] {
        t.click_at(at);
        assert_eq!(t.read(|s| s.2.get()), expected);
    }
}

#[test]
fn gradient_bands_share_one_translucent_stop_and_reject_invalid_order() {
    struct Bands;
    impl View for Bands {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                c.fill_rect([0., 0., 101., 60.], 0., Color::hex(0));
                let middle = Color::rgba(0, 255, 0, 128);
                let gradient = crate::Gradient::right(RED, Color::NONE);
                c.fill_gradient_stops([0., 0., 101., 30.], 8., gradient, &[(0.5, middle)]);
                c.fill_gradient_stops(
                    [0., 30., 101., 30.],
                    0.,
                    gradient,
                    &[(0.6, middle), (0.5, RED)],
                );
            })
            .fill();
        }
    }
    let mut t = crate::TestUi::new(Bands, [101., 60.]);
    let p = t.picture(1.);
    let [r, g, b, _] = p.pixel([50, 15]);
    assert_eq!([r, b], [0, 0]);
    assert!((185..=190).contains(&g), "{g}");
    assert_eq!(p.pixel([15, 40]), [0, 0, 0, 255]);
    assert_eq!(p.pixel([0, 0]), [0, 0, 0, 255]);
}

#[test]
fn dense_traces_use_short_analytic_paths_and_lines_without_triangles() {
    struct Dense;
    impl View for Dense {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                let points: Vec<_> = (0..=1024)
                    .map(|i| [i as f32 / 4., if i % 2 == 0 { 10. } else { 20. }])
                    .collect();
                let stroke = Stroke::new(2., RED);
                c.trace(&points, stroke);
                c.dashed_trace(
                    &[[0., 30.], [200., 30.]],
                    stroke.flat(),
                    &mut crate::Dash::new(6., 4.),
                );
            })
            .fill();
        }
    }
    let test = Test::new(Dense);
    let mut lines = 0;
    let mut segments = 0;
    for draw in &test.screen.draws {
        let Draw::Instances(range) = draw else {
            continue;
        };
        for i in range.clone() {
            let instance = &test.screen.buffer[i as usize];
            let kind = instance.space_kind >> 24;
            assert_ne!(kind, Shape::Triangle as u32);
            if kind == Shape::Path as u32 {
                assert!(instance.shape[0] <= 17.);
                segments += instance.shape[0] as usize - 1;
            } else if kind == Shape::Line as u32 {
                lines += 1;
            }
        }
    }
    assert_eq!((segments, lines), (1024, 20));
}

#[test]
fn dashed_traces_keep_phase_across_turns_and_leave_flat_gaps_unpicked() {
    struct Trace(Value<Option<u32>>);
    impl View for Trace {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                let stroke = Stroke::new(2., RED).flat();
                c.target(7, |c| {
                    c.transformed(Transform::scale(2.), |c| {
                        let mut dash = crate::Dash::new(6., 4.);
                        c.dashed_trace(&[[2., 5.], [6., 5.]], stroke, &mut dash);
                        c.dashed_trace(&[[6., 5.], [6., 10.], [6., 22.]], stroke, &mut dash);
                    })
                });
            })
            .fill()
            .on_pointer_down(|s, e, _| s.0.set(e.target));
        }
    }
    let mut t = crate::TestUi::new(Trace(Value::default()), [60., 60.]);
    let p = t.picture(1.);
    let red = [255, 0, 0, 255];
    for (at, expected) in [
        ([6, 10], true),
        ([12, 13], true),
        ([12, 15], false),
        ([12, 21], false),
        ([12, 23], true),
    ] {
        assert_eq!(p.pixel(at) == red, expected, "{at:?}");
        t.click_at(at.map(|v| v as f32));
        assert_eq!(t.read(|s| s.0.get()), expected.then_some(7), "{at:?}");
    }
}

#[test]
fn dash_handles_offsets_degenerate_input_and_excessive_expansion() {
    use crate::Dash;
    let mut dash = Dash::new(6., 4.).offset(-2.);
    for to in [[0., 0.], [f32::INFINITY, 0.], [f32::NAN, 1.]] {
        dash.segments([0., 0.], to, |_, _| panic!());
    }
    let mut drawn = Vec::new();
    dash.segments([0., 0.], [10., 0.], |a, b| drawn.push((a, b)));
    assert_eq!(drawn, [([2., 0.], [8., 0.])]);
    for mut d in [
        Dash::new(0., 4.),
        Dash::new(1., f32::NAN),
        Dash::new(0.001, 0.001),
        Dash::new(1., 2.).offset(f32::INFINITY),
    ] {
        d.segments([0., 0.], [1e30, 0.], |_, _| panic!());
    }
    let mut dash = Dash::new(1., 1.);
    // A long segment with representable boundaries keeps its final dash.
    let mut count = 0;
    dash.segments([0., 0.], [1_000_001., 0.], |_, _| count += 1);
    assert_eq!(count, 500_001);
    dash.segments([0., 0.], [1., 0.], |_, _| panic!());
}

#[test]
fn translucent_traces_have_one_coverage_at_chunk_boundaries_and_dash_bends() {
    use crate::{Dash, Theme, theme};

    struct Samples;
    impl View for Samples {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                c.fill_rect([0., 0., 96., 88.], 0., Color::hex(0));
                for (row, ink) in [RED.with_alpha(0.5), theme::ACCENT].into_iter().enumerate() {
                    let y = 8. + 40. * row as f32;
                    let pen = Stroke::new(6., ink);
                    let points: Vec<_> = (0..=32).map(|i| [8. + 2. * i as f32, y]).collect();
                    c.trace(&points, pen);
                    c.dashed_trace(
                        &[[8., y + 14.], [40., y + 14.], [40., y + 30.]],
                        pen,
                        &mut Dash::new(44., 12.),
                    );
                }
            })
            .fill();
        }
    }
    let mut t = crate::TestUi::new(Samples, [96., 88.]);
    for ink in [RED, RED.with_alpha(0.5), RED] {
        t.window()
            .set_theme(Theme::dark().with_color(theme::ACCENT, ink));
        t.settle();
        let p = t.picture(1.);
        for y in [8, 48] {
            let interior = p.pixel([20, y]);
            assert_ne!(interior[0], 0);
            if y == 8 || ink != RED {
                assert!(interior[0] < 255);
            }
            assert_eq!(p.pixel([40, y]), interior, "solid at {y}");
            assert_eq!(p.pixel([40, y + 14]), interior, "dash at {y}");
            assert_eq!(p.pixel([40, y + 31])[0], 0);
        }
    }
}

#[test]
fn a_long_lived_dash_cursor_keeps_painting_and_skips_hidden_lengths() {
    let mut d = crate::Dash::new(6., 4.);
    let mut count = 0;
    for _ in 0..100_000 {
        d.segments([0., 0.], [10., 0.], |a, b| {
            assert_eq!((a, b), ([0., 0.], [6., 0.]));
            count += 1;
        });
    }
    assert_eq!(count, 100_000);
    d.advance(-3.);
    d.advance(10_000_000_000_000_000.);
    d.advance(f64::NAN);
    let mut pieces = vec![];
    d.segments([0., 0.], [10., 0.], |a, b| pieces.push((a, b)));
    assert_eq!(pieces, [([3., 0.], [9., 0.])]);
}

#[test]
fn offscreen_dash_lengths_keep_phase_across_scales_clips_and_reversals() {
    struct Long;
    impl View for Long {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                let pen = Stroke::new(2., RED).flat();
                c.transformed(Transform::scale(2.), |c| {
                    c.clipped([3., 0., 22., 30.], |c| {
                        let mut d = crate::Dash::new(6., 4.);
                        c.dashed_trace(&[[-1_000_000., 5.], [1_000_000., 5.]], pen, &mut d);
                        c.dashed_trace(&[[1_000_000., 15.], [0., 15.]], pen, &mut d);
                        c.dashed_trace(&[[-1_000_003., -2.], [0., -2.]], pen, &mut d);
                        c.dashed_trace(&[[0., 25.], [32., 25.]], pen, &mut d);
                    });
                });
            })
            .fill();
        }
    }
    let mut t = crate::TestUi::new(Long, [64., 64.]);
    let p = t.picture(1.);
    let red = [255, 0, 0, 255];
    for x in 0..64 {
        for (y, phase) in [(10, x % 20), (30, 19 - x % 20), (50, (x + 6) % 20)] {
            assert_eq!(
                p.pixel([x, y]) == red,
                (6..50).contains(&x) && phase < 12,
                "at {x},{y}"
            );
        }
    }
}

#[test]
fn subpixel_periods_average_the_ink_and_still_advance() {
    struct Tiny;
    impl View for Tiny {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas(|_, c| {
                c.fill_rect([0., 0., 80., 40.], 0., Color::hex(0));
                let mut d = crate::Dash::new(0.125, 0.375);
                let stroke = Stroke::new(4., RED.with_alpha(0.5)).flat();
                c.dashed_trace(&[[0., 10.], [64.125, 10.]], stroke, &mut d);
                c.line(
                    [0., 20.],
                    [64., 20.],
                    Stroke::new(4., RED.with_alpha(0.125)).flat(),
                );
                let mut pieces = vec![];
                d.segments([0., 0.], [0.5, 0.], |a, b| pieces.push((a, b)));
                assert_eq!(pieces, [([0.375, 0.], [0.5, 0.])]);
            })
            .fill();
        }
    }
    let mut t = crate::TestUi::new(Tiny, [80., 40.]);
    let p = t.picture(1.);
    assert_eq!(p.pixel([15, 10]), p.pixel([15, 20]));
    assert_ne!(p.pixel([15, 10])[0], 0);
}

#[test]
fn small_dash_steps_match_a_single_segment_through_every_phase() {
    for offset in -10..=10 {
        let mut split = crate::Dash::new(6., 4.).offset(offset as f32);
        let mut whole = split;
        let mut expected = Vec::new();
        whole.segments([0., 0.], [48., 0.], |a, b| expected.push((a, b)));
        let mut actual = Vec::new();
        for x in (0..48).step_by(3) {
            split.segments([x as f32, 0.], [(x + 3) as f32, 0.], |a, b| {
                if let Some((_, last)) = actual.last_mut()
                    && *last == a
                {
                    *last = b;
                } else {
                    actual.push((a, b));
                }
            });
        }
        assert_eq!(actual, expected, "offset {offset}");
    }
}
