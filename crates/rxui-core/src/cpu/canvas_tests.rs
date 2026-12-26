//! Shapes of a canvas, drawn in parts and completely.
use super::*;
use crate::{Series, scene::Instance};

/// A shape with the numbers that follow it.
fn random_shape(r: &mut Random) -> Vec<Instance> {
    let width = [0.5, 1., 2.5, 8.][r.below(4) as usize];
    let flat = [1., -1.][r.below(2) as usize];
    let paints = [r.paint(), r.paint()];
    let shape = |rect, shape, border, kind| Instance {
        rect,
        shape,
        color: paints[0],
        border_color: paints[1],
        border,
        space_kind: Instance::pack(paints[0].0 % 4, kind),
    };
    match r.below(4) {
        0 => {
            let [x, y] = [r.place(280), r.place(180)];
            let [w, h] = [r.place(90), r.place(60)];
            let half = width / 2.;
            let mut ends = [half, half, half + w, half + h];
            if r.below(2) == 0 {
                ends.swap(1, 3);
            }
            let rect = [x, y, w + width, h + width];
            vec![shape(rect, ends, width * flat, Kind::Line)]
        }
        1 => {
            let side = width + 2. + r.place(80);
            let angles = [r.place(7), 0.1 + r.place(3), 0., 0.];
            let rect = [r.place(250), r.place(150), side, side];
            vec![shape(rect, angles, width * flat, Kind::Arc)]
        }
        2 => {
            let count = 3 + r.below(12);
            let numbers: Vec<f32> = (0..count * 2).map(|_| 6. + r.place(70)).collect();
            let rect = [r.place(220), r.place(130), 84., 84.];
            let closed = r.below(2) as f32;
            let mut all = vec![shape(
                rect,
                [count as f32, closed, 0., 0.],
                width,
                Kind::Path,
            )];
            all.extend(numbers.chunks(Instance::DATA).map(Instance::data));
            all
        }
        _ => {
            let series = Series::new(200);
            extend(&series, r, 150);
            let rect = [r.place(100), r.place(100), 150., 60.];
            let mut all = vec![shape(rect, [3., 0.75, 50., 1.1], width, Kind::Series)];
            all.push(series.head(r.below(5) as f32 - 2.));
            series.write(0..series.entries(), &mut all);
            all
        }
    }
}
fn extend(series: &Series, r: &mut Random, count: u32) {
    series.extend((0..count).map(|_| match r.below(20) {
        0 => f32::NAN,
        1 => 500.,
        _ => r.place(50),
    }));
}

/// Shapes come, go and change, also only in their points. Several tests run at the same time.
#[test]
fn changed_shapes_have_the_pixels_of_new_ones() {
    compare(77);
}
#[test]
fn changed_shapes_have_the_pixels_of_new_ones_2() {
    compare(78);
}
#[test]
fn changed_shapes_have_the_pixels_of_new_ones_3() {
    compare(79);
}
#[test]
fn changed_shapes_have_the_pixels_of_new_ones_4() {
    compare(80);
}
fn compare(seed: u32) {
    let mut random = Random(seed);
    let r = &mut random;
    let mut cpu = cpu(r);
    for round in 0..3 {
        let mut scene = Scene::random(r);
        // Most of what is below is hidden by a background.
        scene.instances.truncate(20);
        let mut shapes: Vec<_> = (0..12).map(|_| random_shape(r)).collect();
        let fill = |scene: &mut Scene, shapes: &[Vec<Instance>]| {
            scene.instances.truncate(20);
            scene.instances.extend(shapes.iter().flatten());
            let count = scene.instances.len() as u32;
            scene.draws = vec![Draw::Instances(0..count)];
            count
        };
        fill(&mut scene, &shapes);
        let mut kept = CpuScene::default();
        let mut pixels = vec![0; (SIZE[0] * SIZE[1]) as usize];
        for step in 0..40 {
            let old = scene.instances.clone();
            let mut spaces = step == 0;
            match r.below(6) {
                0 => {
                    let space = &mut scene.spaces[r.below(4) as usize];
                    space.offset[r.below(2) as usize] += r.place(12) - 6.;
                    spaces = true;
                }
                1 | 2 => {
                    let at = r.below(12) as usize;
                    shapes[at] = random_shape(r);
                }
                _ => {
                    // One number of a path or series.
                    let at = r.below(12) as usize;
                    let len = shapes[at].len();
                    if len > 1 {
                        let entry = 1 + r.below(len as u32 - 1) as usize;
                        let mut numbers = *shapes[at][entry].numbers();
                        let is_head = shapes[at][0].space_kind >> 24 == 8 && entry == 1;
                        match is_head {
                            true if r.below(2) == 0 => {
                                // The line grows, and an old sample goes.
                                numbers[1] = (numbers[1] + 1.) % 200.;
                                numbers[3] += 1.;
                            }
                            true => numbers[1 + r.below(3) as usize] = r.below(50) as f32,
                            false => numbers[r.below(11) as usize] = 6. + r.place(60),
                        }
                        shapes[at][entry] = Instance::data(&numbers);
                    }
                }
            }
            let count = fill(&mut scene, &shapes);
            // Only entries that differ are written, each on its own.
            let writes: Vec<_> = (0..count)
                .filter(|i| {
                    step == 0 || old.get(*i as usize) != Some(&scene.instances[*i as usize])
                })
                .map(|i| Write {
                    at: i,
                    data: i..i + 1,
                })
                .collect();
            let frame = Frame {
                size: SIZE,
                scale_factor: 1.,
                background: scene.background,
                instances: count,
                writes: &writes,
                data: &scene.instances,
                spaces: &scene.spaces,
                changed_spaces: if spaces { &[0..4] } else { &[] },
                colors: (step == 0).then_some(&[]),
                rounds: None,
                draws: &scene.draws,
            };
            let target = target(&mut pixels, Format::Bgra, 1);
            cpu.draw(&mut kept, &frame, target).unwrap();
            let new = scene.draw(&mut cpu, Format::Bgra);
            for (i, (a, b)) in pixels.iter().zip(&new).enumerate() {
                let at = [i as u32 % SIZE[0], i as u32 / SIZE[0]];
                assert_eq!(a.to_ne_bytes(), b.to_ne_bytes(), "{round}, {step}, {at:?}");
            }
        }
    }
}

/// Numbers that make no sense draw nothing or anything, but never fail.
#[test]
fn wrong_numbers_do_not_panic() {
    let mut random = Random(5);
    let r = &mut random;
    let mut cpu = cpu(r);
    let bad = [f32::NAN, f32::INFINITY, -1., 0., 1e9, 1e30, -1e30];
    for _ in 0..300 {
        let mut scene = Scene::random(r);
        scene.instances.truncate(2);
        let mut shape = random_shape(r);
        for _ in 0..2 {
            let entry = r.below(shape.len().min(3) as u32) as usize;
            let words: &mut [f32; 12] = bytemuck::cast_mut(&mut shape[entry]);
            words[r.below(8) as usize] = bad[r.below(7) as usize];
        }
        shape.truncate(1 + r.below(shape.len() as u32) as usize);
        scene.instances.extend(shape);
        scene.draws = vec![Draw::Instances(0..scene.instances.len() as u32)];
        scene.draw(&mut cpu, Format::Rgba);
    }
}

/// White lines on black with all samples, and with four points per column or a bit more. For most
/// signals, the difference is smaller than that of a line that moves by a quarter of a pixel.
#[test]
fn a_thin_series_looks_like_all_samples() {
    let mut cpu = cpu(&mut Random(1));
    let mut picture = |step: f32, left: f32, width: f32, entries: Vec<Instance>| {
        let mut instances = vec![Instance {
            rect: [10., 10., 280., 180.],
            shape: [left, step, 100., 1.8],
            color: Color::rgba(255, 255, 255, 255),
            border: width,
            space_kind: Instance::pack(0, Kind::Series),
            ..Instance::default()
        }];
        instances.extend(entries);
        let scene = Scene {
            draws: vec![Draw::Instances(0..instances.len() as u32)],
            instances,
            spaces: vec![space([0.; 2], 1., 1., [0., 0., 300., 200.])],
            background: [0., 0., 0., 1.],
        };
        scene.draw(&mut cpu, Format::Rgba)
    };
    type Signal = fn(f32, &mut Random) -> f32;
    // `x` is a place in pixels.
    // The last number is the most that the pixels of the line may differ on average, of 255.
    let signals: [(&str, f32, Signal); 9] = [
        ("smooth", 0.5, |x, _| 50. + 40. * (x * 0.08).sin()),
        ("steep", 1.0, |x, _| 50. + 45. * (x * 0.6).sin()),
        ("ramp", 16.0, |x, _| x % 97.),
        ("some noise", 20.0, |x, r| {
            50. + 40. * (x * 0.08).sin() + r.place(4)
        }),
        ("noise", 7.0, |_, r| r.place(100)),
        ("steps", 25.0, |x, _| if x % 30. < 15. { 20. } else { 80. }),
        (
            "fast steps",
            9.0,
            |x, _| if x % 3. < 1.5 { 20. } else { 80. },
        ),
        (
            "spikes",
            28.0,
            |_, r| if r.below(400) == 0 { 95. } else { 5. },
        ),
        ("gaps", 12.0, |x, r| {
            if x % 20. < 5. || r.below(300) == 0 {
                f32::NAN
            } else {
                50. + 40. * (x * 0.2).sin()
            }
        }),
    ];
    for (name, most, signal) in signals {
        for per_pixel in [8., 11.7, 23., 150.] {
            for width in [1.5, 3.] {
                let r = &mut Random(7);
                let count = (280. * per_pixel) as usize;
                let series = Series::new(count);
                // The ring begins somewhere, and so do the buckets.
                series.extend((0..count + 1234).map(|i| signal(i as f32 / per_pixel, r)));
                let mut all = vec![series.head(0.)];
                series.write(0..series.entries(), &mut all);
                let step = 1. / per_pixel;
                let raw = picture(step, 0., width, all);
                let every = (per_pixel / 4.) as u32;
                let start = series.samples().start as f64;
                let point = (start / f64::from(every)).floor();
                let mut few = vec![series.thin_head(every, point)];
                series.write_thin(every, &mut few);
                let left = (point * f64::from(every) - start) as f32 * step;
                let thin = picture(step * every as f32, left, width, few);
                let lit = raw.iter().filter(|v| **v & 255 > 0).count();
                let differences = raw
                    .iter()
                    .zip(&thin)
                    .map(|(a, b)| (a & 255).abs_diff(b & 255));
                let mean = differences.sum::<u32>() as f32 / lit as f32;
                assert!(mean <= most, "{name}, {per_pixel}, {width}: {mean}");
            }
        }
    }
}
