//! Pictures without fonts and without a GPU.
use super::*;
use crate::scene::{Color, Draw, Instance, Kind, Space, Write};

const SIZE: [u32; 2] = [300, 200];

struct Random(u32);
impl Random {
    fn below(&mut self, n: u32) -> u32 {
        // Xorshift.
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 % n
    }
    fn paint(&mut self) -> Color {
        let [r, g, b, a] = [(); 4].map(|()| self.below(256) as u8);
        Color::rgba(r, g, b, if a < 100 { 255 } else { a })
    }
    /// A place in the picture, most often on a whole pixel.
    fn place(&mut self, n: u32) -> f32 {
        let part = if self.below(3) == 0 { 7. } else { 1. };
        (self.below(n * part as u32) as f32) / part
    }
}
/// A backend with glyphs and a picture of a video.
fn cpu(random: &mut Random) -> Cpu {
    let mut cpu = Cpu::new();
    let mut bytes = |count: usize| {
        (0..count)
            .map(|_| random.below(256) as u8)
            .collect::<Vec<_>>()
    };
    let mask: Vec<u8> = (bytes(64 * 64).into_iter())
        .map(|v| if v < 80 { 0 } else { v })
        .collect();
    let color: Vec<u8> = (bytes(64 * 64).into_iter())
        .flat_map(|v| [v / 2, v / 3, v, v])
        .collect();
    let upload = |texture, pixels| GlyphUpload {
        texture,
        rect: [0, 0, 64, 64],
        pixels,
    };
    let glyphs = [
        upload(GlyphTexture::Mask, mask),
        upload(GlyphTexture::Color, color),
    ];
    cpu.set_glyphs(64, &glyphs).unwrap();
    let (luma, chroma) = (bytes(48 * 32), bytes(48 * 16));
    let picture = Nv12 {
        size: [48, 32],
        luma: &luma,
        chroma: &chroma,
    };
    cpu.set_video(VideoId(0), &picture).unwrap();
    cpu
}
fn random_instance(r: &mut Random) -> Instance {
    let kind = [
        Kind::Box,
        Kind::Shadow,
        Kind::Glyph,
        Kind::ColorGlyph,
        Kind::Gradient,
    ][r.below(5) as usize];
    let rect = [
        r.place(280),
        r.place(180),
        1. + r.place(90),
        1. + r.place(60),
    ];
    let radius = [0., 4., 9.5, 30.][r.below(4) as usize];
    let mut instance = Instance {
        rect,
        shape: [radius; 4],
        color: r.paint(),
        border_color: r.paint(),
        border: [0., 1., 2.5][r.below(3) as usize],
        space_kind: Instance::pack(r.below(4), kind),
    };
    if r.below(5) == 0 {
        instance.shape[1] = 12.;
    }
    if matches!(kind, Kind::Glyph | Kind::ColorGlyph) {
        let [w, h] = [1 + r.below(30), 1 + r.below(30)].map(|v| v as f32);
        instance.shape = [r.below(30) as f32, r.below(30) as f32, w, h];
        if r.below(3) > 0 {
            (instance.rect[2], instance.rect[3]) = (w, h);
        }
    }
    instance
}
fn space(offset: [f32; 2], scale: f32, opacity: f32, clip: [f32; 4]) -> Space {
    Space {
        offset,
        scale,
        opacity,
        clip,
    }
}
struct Scene {
    instances: Vec<Instance>,
    spaces: Vec<Space>,
    draws: Vec<Draw>,
    background: [f32; 4],
}
impl Scene {
    fn random(r: &mut Random) -> Self {
        let all = [0., 0., 300., 200.];
        let video = |rect, space| Draw::Video {
            video: VideoId(0),
            rect,
            space,
        };
        Self {
            instances: (0..200).map(|_| random_instance(r)).collect(),
            spaces: vec![
                space([0.; 2], 1., 1., all),
                space([10., 5.], 1., 1., [20., 20., 200., 150.]),
                space([3.3, 7.], 1.5, 0.6, all),
                space([0.; 2], 1., 0.3, all),
            ],
            draws: vec![
                video([5., 5., 48., 32.], 0),
                Draw::Instances(0..100),
                video([100., 40., 160., 90.], 2),
                Draw::Instances(100..200),
            ],
            background: [0.1, 0.2, 0.3, 1.],
        }
    }
    fn draw(&self, cpu: &mut Cpu, format: Format) -> Vec<u32> {
        let all = 0..self.spaces.len() as u32;
        let frame = Frame {
            size: SIZE,
            scale_factor: 1.,
            background: self.background,
            instances: self.instances.len() as u32,
            writes: &[Write {
                at: 0,
                data: 0..self.instances.len() as u32,
            }],
            data: &self.instances,
            spaces: &self.spaces,
            changed_spaces: std::slice::from_ref(&all),
            colors: Some(&[]),
            rounds: None,
            draws: &self.draws,
        };
        let mut pixels = vec![0; (SIZE[0] * SIZE[1]) as usize];
        let target = target(&mut pixels, format, 0);
        cpu.draw(&mut CpuScene::default(), &frame, target).unwrap();
        pixels
    }
}
fn target(pixels: &mut [u32], format: Format, age: usize) -> CpuTarget<'_> {
    CpuTarget {
        pixels: bytemuck::cast_slice_mut(pixels),
        stride: SIZE[0] as usize * 4,
        format,
        age,
        newest: None,
        is_layer: false,
    }
}

#[test]
fn all_processors_draw_the_same_pixels() {
    let mut random = Random(5);
    let mut cpu = cpu(&mut random);
    // FNV-1a.
    let mut sum = 0xcbf2_9ce4_8422_2325u64;
    for _ in 0..10 {
        let mut scene = Scene::random(&mut random);
        let rgba = scene.draw(&mut cpu, Format::Rgba);
        for (a, b) in rgba.iter().zip(scene.draw(&mut cpu, Format::Bgra)) {
            let [b, g, r, alpha] = b.to_ne_bytes();
            assert_eq!(a.to_ne_bytes(), [r, g, b, alpha]);
        }
        // A window that shows what is behind it.
        scene.background[3] = 0.5;
        let clear = scene.draw(&mut cpu, Format::Rgba);
        for byte in [rgba, clear].concat().iter().flat_map(|p| p.to_ne_bytes()) {
            sum = (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }
    assert_eq!(sum, 0x6342_87f8_62a9_30b8, "{sum:#x}");
}

/// Few images again and again, above one color and above several, cut and whole, also after their
/// texture changed.
#[test]
fn repeated_glyphs_have_the_same_pixels() {
    let r = &mut Random(3);
    let mut cpu = cpu(r);
    let all = [0., 0., 300., 200.];
    let mut sum = 0xcbf2_9ce4_8422_2325u64;
    for step in 0..12u8 {
        let texels = [(); 9].map(|()| [r.below(40), r.below(40), 1 + r.below(12), 1 + r.below(20)]);
        let inks = [r.paint(), r.paint()];
        let mut instances = Vec::new();
        for i in 0..300 {
            // Every tenth one is a box, so glyphs also meet the edges of boxes.
            let mut instance = random_instance(r);
            let kind = if i % 10 == 0 { Kind::Box } else { Kind::Glyph };
            instance.space_kind = Instance::pack(r.below(4) / 3, kind);
            if kind == Kind::Glyph {
                let texels = texels[r.below(9) as usize].map(|v| v as f32);
                let at = [r.below(310), r.below(210)].map(|v| v as f32 - 10.);
                instance.rect = [at[0], at[1], texels[2], texels[3]];
                instance.shape = texels;
                instance.color = inks[r.below(2) as usize];
            }
            instances.push(instance);
        }
        let mut scene = Scene {
            instances,
            spaces: vec![
                space([0.; 2], 1., 1., all),
                space([10., 5.], 1., 0.5, [20., 20., 200., 150.]),
            ],
            draws: vec![Draw::Instances(0..300)],
            background: [0.1, 0.2, 0.3, 1.],
        };
        if step % 4 == 3 {
            scene.background[3] = 0.5;
        }
        for byte in (scene.draw(&mut cpu, Format::Rgba).iter()).flat_map(|p| p.to_ne_bytes()) {
            sum = (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
        let upload = GlyphUpload {
            texture: GlyphTexture::Mask,
            rect: [u32::from(step), 8, 32, 32],
            pixels: (0..32 * 32).map(|_| r.below(256) as u8).collect(),
        };
        cpu.set_glyphs(64, &[upload]).unwrap();
    }
    assert_eq!(sum, 0xa759_19fe_0242_cad9, "{sum:#x}");
}

/// Many small and large changes to a scene with all kinds of instances.
#[test]
fn a_changed_scene_has_the_pixels_of_a_new_one() {
    let mut random = Random(9);
    let r = &mut random;
    let mut cpu = cpu(r);
    let mut scene = Scene::random(r);
    let mut kept = CpuScene::default();
    let mut pixels = vec![0; (SIZE[0] * SIZE[1]) as usize];
    for step in 0..100 {
        let (mut writes, mut data) = (Vec::new(), Vec::new());
        let mut spaces = step == 0;
        if step == 0 {
            data.clone_from(&scene.instances);
            writes.push(Write {
                at: 0,
                data: 0..200,
            });
        }
        match r.below(6) {
            _ if step == 0 => {}
            0 => {
                scene.spaces[1].offset[1] += r.below(30) as f32 - 15.;
                spaces = true;
            }
            1 => {
                let space = &mut scene.spaces[r.below(4) as usize];
                space.offset[0] += r.place(10) - 5.;
                space.opacity = r.below(11) as f32 / 10.;
                spaces = true;
            }
            2 => {
                // Some instances leave the list or come back.
                let start = r.below(90);
                let gap = start..start + r.below(10);
                scene.draws[1] = Draw::Instances(0..gap.start);
                scene.draws[3] = Draw::Instances(gap.end..200);
                if r.below(2) == 0 {
                    scene.draws.swap(0, 2);
                }
            }
            _ => {
                let at = r.below(195);
                let count = 1 + r.below(5);
                data.extend((0..count).map(|_| random_instance(r)));
                scene.instances[at as usize..][..count as usize].copy_from_slice(&data);
                writes.push(Write { at, data: 0..count });
            }
        }
        let frame = Frame {
            size: SIZE,
            scale_factor: 1.,
            background: scene.background,
            instances: 200,
            writes: &writes,
            data: &data,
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
            assert_eq!(a.to_ne_bytes(), b.to_ne_bytes(), "step {step}, {at:?}");
        }
    }
}

/// The bars of a chart start between two pixels. In a list that scrolls by whole pixels, also by an
/// odd number, their pixels only move.
#[test]
fn bars_between_pixels_move_exactly() {
    let mut random = Random(21);
    let r = &mut random;
    let mut cpu = Cpu::new();
    let all = [0., 0., 300., 200.];
    let list = [20., 10., 280., 190.];
    for (scale, border) in [(1., 0.), (1.5, 0.), (1., 1.)] {
        let mut data = Vec::new();
        for row in 0..40 {
            for _ in 0..50 {
                let rect = [
                    r.below(26_000) as f32 / 100.,
                    row as f32 * 12. + r.below(3) as f32 / 3.,
                    r.below(700) as f32 / 100.,
                    1. + r.below(80) as f32 / 10.,
                ];
                data.push(Instance {
                    rect,
                    border,
                    color: r.paint(),
                    border_color: r.paint(),
                    space_kind: Instance::pack(1, Kind::Box),
                    ..Instance::default()
                });
            }
        }
        let count = data.len() as u32;
        let mut kept = CpuScene::default();
        let mut pixels = vec![0; (SIZE[0] * SIZE[1]) as usize];
        let mut at = [20., 10.];
        for (step, by) in [[0, 0], [0, -3], [0, -1], [0, 2], [1, 0], [-5, -7]]
            .into_iter()
            .enumerate()
        {
            at = [0, 1].map(|i| at[i] + by[i] as f32);
            let scene = Scene {
                instances: data.clone(),
                spaces: vec![space([0.; 2], 1., 1., all), space(at, scale, 1., list)],
                draws: vec![Draw::Instances(0..count)],
                background: [0.1, 0.2, 0.3, 1.],
            };
            let writes = [Write {
                at: 0,
                data: 0..count,
            }];
            let frame = Frame {
                size: SIZE,
                scale_factor: 1.,
                background: scene.background,
                instances: count,
                writes: if step == 0 { &writes } else { &[] },
                data: &data,
                spaces: &scene.spaces,
                changed_spaces: &[0..2],
                colors: (step == 0).then_some(&[]),
                rounds: None,
                draws: &scene.draws,
            };
            let target = target(&mut pixels, Format::Bgra, 1);
            cpu.draw(&mut kept, &frame, target).unwrap();
            let new = scene.draw(&mut cpu, Format::Bgra);
            assert_eq!(pixels, new, "{scale} {border} {by:?}");
            if step > 0 {
                assert_eq!(kept.shift.as_ref().map(|s| s.by), Some(by));
                let drawn: usize = kept.damage.areas.iter().map(|a| a.pixels()).sum();
                assert!(drawn < 260 * 180 / 5, "{by:?} draws {drawn} pixels");
            }
        }
    }
}

/// A box that moves over others is not a scroll, although its clip is the whole window too.
#[test]
fn a_moved_box_draws_nothing_far_from_it() {
    let mut cpu = Cpu::new();
    let instance = |rect, space| Instance {
        rect,
        shape: [0.; 4],
        color: Color::rgba(200, 90, 20, 255),
        border_color: Color::NONE,
        border: 0.,
        space_kind: Instance::pack(space, Kind::Box),
    };
    let data = [
        instance([10., 10., 280., 30.], 0),
        instance([10., 120., 130., 70.], 0),
        instance([200., 120., 40., 40.], 1),
    ];
    let all = [0., 0., 300., 200.];
    let mut kept = CpuScene::default();
    let mut pixels = vec![0; (SIZE[0] * SIZE[1]) as usize];
    for step in 0..3 {
        let by = step as f32 * 3.;
        let spaces = [space([0.; 2], 1., 1., all), space([by, by], 1., 1., all)];
        let frame = Frame {
            size: SIZE,
            scale_factor: 1.,
            background: [0.1, 0.2, 0.3, 1.],
            instances: 3,
            writes: if step == 0 {
                &[Write { at: 0, data: 0..3 }]
            } else {
                &[]
            },
            data: &data,
            spaces: &spaces,
            changed_spaces: if step == 0 { &[0..2] } else { &[1..2] },
            colors: (step == 0).then_some(&[]),
            rounds: None,
            draws: &[Draw::Instances(0..3)],
        };
        let target = target(&mut pixels, Format::Bgra, 1);
        cpu.draw(&mut kept, &frame, target).unwrap();
        if step > 0 {
            let [x, y] = [200., 120.].map(|v| (v + by) as i32);
            let near = Area([x - 4, y - 4, x + 41, y + 41]);
            assert!(kept.shift.is_none());
            assert!(
                kept.damage().iter().all(|a| near.contains(*a)),
                "{:?}",
                kept.damage()
            );
        }
    }
}

#[test]
fn a_target_has_room_for_the_frame() {
    let mut random = Random(3);
    let mut cpu = cpu(&mut random);
    let scene = Scene::random(&mut random);
    let frame = Frame {
        size: SIZE,
        scale_factor: 1.,
        background: [0.; 4],
        instances: 0,
        writes: &[],
        data: &[],
        spaces: &scene.spaces,
        changed_spaces: &[0..4],
        colors: Some(&[]),
        rounds: None,
        draws: &[],
    };
    let mut pixels = vec![0u32; 310 * 200];
    let bytes: &mut [u8] = bytemuck::cast_slice_mut(&mut pixels);
    let mut try_draw = |range: std::ops::Range<usize>, stride| {
        let target = CpuTarget {
            pixels: &mut bytes[range],
            stride,
            format: Format::Bgra,
            age: 0,
            newest: None,
            is_layer: false,
        };
        cpu.draw(&mut CpuScene::default(), &frame, target).map(drop)
    };
    // The last row needs no room after its last pixel.
    assert_eq!(try_draw(0..1240 * 199 + 1200, 1240), Ok(()));
    let too_small = Err(CpuError::InvalidTarget);
    assert_eq!(try_draw(0..1240 * 199 + 1199, 1240), too_small);
    assert_eq!(try_draw(0..1240 * 200, 1196), too_small);
    assert_eq!(try_draw(0..1240 * 200, 1201), too_small);
    assert_eq!(try_draw(1..1240 * 199, 1200), too_small);
    assert_eq!(try_draw(0..1240 * 200, usize::MAX - 3), too_small);
}

#[path = "canvas_tests.rs"]
mod canvas;
