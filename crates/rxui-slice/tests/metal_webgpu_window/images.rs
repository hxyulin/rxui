//! Images: all backends draw the same, and a window that changes looks like a new one.
use super::{SIZE, assert_close, below, engine, show};
use crate::{pixel, save, screens as all_screens};
use rxui_slice::{
    Color, Entity, Image, ImageFit, ListValue, Theme, Ui, Value, View,
    embed::Window,
    render::{
        cpu::{Cpu, CpuScene, CpuTarget, Format},
        scene::Backend,
        text::TextEngine,
    },
};

/// A picture with soft and hard edges, and with an alpha at the right if `is_clear`.
fn picture([width, height]: [u32; 2], seed: u32, is_clear: bool) -> Image {
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
            let ring = ((u - 0.5).hypot(v - 0.5) * 40. + seed as f32).sin() > 0.6;
            let checks = (x / 8 + y / 8) % 2 == 0;
            let [r, g, b] = match () {
                () if ring => [250, 240, 200],
                () if checks => [(u * 255.) as u8, (v * 255.) as u8, 90],
                () => [30, (u * 200.) as u8, (v * 255.) as u8],
            };
            let alpha = match is_clear {
                true => ((1.3 - u) * 255.).clamp(0., 255.) as u8,
                false => 255,
            };
            pixels.extend([r, g, b, alpha]);
        }
    }
    Image::from_rgba8(width, height, pixels).unwrap()
}

/// All that an element can do with an image.
struct Gallery {
    photo: Image,
    logo: Image,
    small: Image,
    scale: Value<f32>,
}
impl View for Gallery {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let [photo, logo, small] = [&self.photo, &self.logo, &self.small];
        let line = Color::rgb(64, 140, 242);
        ui.column().padding(8.).gap(6.).show(|ui| {
            ui.row().gap(6.).show(|ui| {
                for fit in [ImageFit::Contain, ImageFit::Cover, ImageFit::Fill] {
                    ui.image(photo)
                        .width(80.)
                        .height(60.)
                        .fit(fit)
                        .background(Color::rgb(60, 60, 60));
                }
                ui.image(photo)
                    .width(60.)
                    .height(60.)
                    .fit(ImageFit::Cover)
                    .radius(30.);
            });
            ui.row().gap(6.).show(|ui| {
                ui.image(photo).height(60.).opacity(0.4);
                ui.image(logo)
                    .width(60.)
                    .radius(9.)
                    .border(2.)
                    .border_color(line)
                    .padding(3.);
                ui.image(small);
                ui.image(small).width(75.5).height(41.3).fit(ImageFit::Fill);
                // Above and below others.
                ui.stack().width(70.).height(60.).show(|ui| {
                    ui.block().fill_width().fill_height().background(line);
                    ui.image(logo).width(60.).height(40.).offset([5., 5.]);
                    ui.label("above").offset([12., 20.]);
                });
            });
            ui.row().gap(6.).show(|ui| {
                // Cut by an area, and between two pixels.
                ui.scroll().width(90.).height(50.).show(|ui| {
                    ui.image(photo).width(120.).translate([-20.3, -11.7]);
                });
                ui.scaled([200., 100.]).width(90.).height(50.).show(|ui| {
                    ui.image(photo).width(150.).radius(20.);
                });
                ui.canvas(|this: &Self, canvas| {
                    canvas.fill_rect([0., 0., 80., 50.], 4., Color::rgb(90, 30, 30));
                    canvas.image(&this.logo, [4., 4., 40., 30.], 6.);
                    canvas.image(&this.photo, [30., 10., 48., 36.], 0.);
                    canvas.fill_circle([40., 25.], 8., Color::rgb(255, 255, 255));
                })
                .width(80.)
                .height(50.);
            });
            ui.part(|this, ui| {
                let side = this.scale.get();
                ui.image(&this.photo).width(side).height(side * 0.75);
            });
        });
    }
}
fn gallery() -> Entity<Gallery> {
    Entity::new(Gallery {
        photo: picture([400, 300], 1, false),
        logo: picture([97, 61], 2, true),
        small: picture([24, 24], 3, false),
        scale: Value::new(100.),
    })
}
fn window<V: View>(view: &Entity<V>, scale: f32) -> Window {
    let mut window = Window::new(view, SIZE, scale);
    window.set_theme(Theme::dark());
    window.set_background(Color::rgb(18, 23, 31));
    window
}
fn physical(scale: f32) -> [u32; 2] {
    SIZE.map(|v| (v * scale) as u32)
}

/// GPUs have 256 steps between two texels, and may round a place to the next one, on each axis and
/// between two sizes. In dark colors, so little light is several steps of a pixel.
fn assert_alike(name: &str, a: &[u8], other: &str, b: &[u8]) {
    let light = |v: u8| {
        let v = f32::from(v) / 255.;
        match v <= 0.04045 {
            true => v / 12.92,
            false => ((v + 0.055) / 1.055).powf(2.4),
        }
    };
    let mut most = (0, 0.);
    for (a, b) in a.iter().zip(b).filter(|(a, b)| a.abs_diff(**b) > 1) {
        let far = (light(*a) - light(*b)).abs();
        most = (most.0.max(a.abs_diff(*b)), f32::max(most.1, far));
    }
    println!(
        "{name} and {other}: at most {} steps, {:.4} of the light",
        most.0, most.1
    );
    assert!(most.1 < 3. / 256., "{name} and {other} differ by {most:?}");
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn all_backends_draw_the_same_images() {
    for scale in [1., 1.5, 2.] {
        let size = physical(scale);
        let (mut window, mut text, mut screens) =
            (window(&gallery(), scale), engine(), all_screens(size));
        show(&mut window, &mut text, &mut screens);
        let pictures: Vec<_> = screens
            .iter_mut()
            .map(|(name, s)| (*name, s.read()))
            .collect();
        for (name, picture) in &pictures {
            save(&format!("images-{scale}-{name}"), picture, size);
            assert_alike(name, picture, pictures[0].0, &pictures[0].1);
        }
    }
}
/// An image that is much smaller than its pixels has their mean, and no pattern.
#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn fine_lines_become_gray() {
    struct Lines(Image);
    impl View for Lines {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.image(&self.0).width(41.).height(37.).fit(ImageFit::Fill);
        }
    }
    let pixels = (0..512 * 512).flat_map(|i| [[0, 0, 0, 255], [255; 4]][(i + i / 512) % 2]);
    let lines = Image::from_rgba8(512, 512, pixels.collect::<Vec<u8>>()).unwrap();
    let size = physical(1.);
    let mut screens = all_screens(size);
    show(
        &mut window(&Entity::new(Lines(lines)), 1.),
        &mut engine(),
        &mut screens,
    );
    for (name, screen) in &mut screens {
        let picture = screen.read();
        for [x, y] in [[0, 0], [20, 18], [40, 36], [7, 30]] {
            let [r, g, b, a] = pixel(&picture, size[0], [x, y]);
            assert!(
                [r, g, b].iter().all(|v| v.abs_diff(188) <= 1),
                "{name} {x} {y}: {r}"
            );
            assert_eq!(a, 255);
        }
    }
}

/// Images that come, go, change and move.
struct Album {
    images: ListValue<Image>,
    map: Value<Option<Image>>,
    width: Value<f32>,
    fade: Value<f32>,
}
impl View for Album {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(7.).gap(5.).show(|ui| {
            ui.stack().show(|ui| {
                ui.image(&self.map).width(&self.width).radius(8.);
                ui.label("map").opacity(&self.fade);
            });
            ui.list(&self.images, 40., |ui| {
                ui.row().gap(4.).show(|ui| {
                    ui.image(None)
                        .bind_image(|_, image| Some((**image).clone()))
                        .width(50.)
                        .height(38.)
                        .fit(ImageFit::Cover)
                        .radius(5.);
                    ui.text(|_, image, out| write!(out, "{:?}", **image));
                });
            })
            .height(170.);
        });
    }
}
fn some_image(r: &mut u32) -> Image {
    let size = [20 + below(r, 150), 20 + below(r, 150)];
    let seed = below(r, 9);
    picture(size, seed, below(r, 3) == 0)
}
fn album(r: &mut u32) -> Entity<Album> {
    Entity::new(Album {
        images: ListValue::from_iter((0..12).map(|_| some_image(r))),
        map: Value::new(None),
        width: Value::new(90.),
        fade: Value::new(0.5),
    })
}
fn change(view: &Entity<Album>, window: &mut Window, r: &mut u32) {
    for _ in 0..=below(r, 3) {
        view.read(|v| {
            let at = below(r, v.images.len() as u32) as usize;
            match below(r, 7) {
                0 => v.map.set(None),
                1 | 2 => v.map.set(Some(some_image(r))),
                3 => v.width.set(20. + below(r, 200) as f32 / 1.7),
                4 => drop(v.images.insert(at, some_image(r))),
                5 if v.images.len() > 4 => drop(v.images.remove(at)),
                5 => {}
                _ => v.images.set(at, some_image(r)),
            }
        });
    }
    window.pointer_moved([50., 270.]);
    window.wheel([0., below(r, 90) as f32 - 40.]);
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_window_with_changing_images_looks_like_a_new_one() {
    for scale in [1., 1.5] {
        let size = physical(scale);
        let r = &mut (99 + scale.to_bits());
        let view = album(r);
        let (mut window, mut text) = (window(&view, scale), engine());
        let mut screens = all_screens(size);
        for step in 0..40 {
            change(&view, &mut window, r);
            show(&mut window, &mut text, &mut screens);
            if step % 8 != 7 {
                continue;
            }
            let pictures: Vec<_> = screens.iter_mut().map(|(_, s)| s.read()).collect();
            for ((name, _), picture) in screens.iter().zip(&pictures) {
                assert_alike(name, picture, "wgpu", &pictures[0]);
            }
            // As after a lost device: new backends get everything again. The next steps go on
            // with them.
            screens = all_screens(size);
            window.invalidate_scene();
            text.upload_again();
            show(&mut window, &mut text, &mut screens);
            for ((name, screen), changed) in screens.iter_mut().zip(&pictures) {
                assert_close("the changed window", changed, name, &screen.read(), 0);
            }
        }
    }
}
/// Each frame of the CPU draws only what changed, and has to look as if it drew everything.
#[test]
fn the_cpu_draws_all_images_that_changed() {
    for (scale, format) in [(1., Format::Bgra), (1.5, Format::Rgba)] {
        let size = physical(scale);
        let r = &mut (5 + scale.to_bits());
        let view = album(r);
        let (mut window, mut text, mut cpu) = (window(&view, scale), engine(), Cpu::new());
        let mut scene = CpuScene::default();
        let mut pixels = vec![0u32; (size[0] * size[1]) as usize];
        for step in 0..120 {
            if step % 3 == 0 {
                change(&view, &mut window, r);
            } else {
                window.wheel([0., below(r, 60) as f32 - 25.]);
            }
            window.frame(&mut text);
            let (glyph_size, glyphs) = (text.texture_size(), text.take_uploads());
            cpu.set_glyphs(glyph_size, &glyphs).unwrap();
            let frame = window.scene();
            cpu.draw(
                &mut scene,
                &frame,
                target_of(&mut pixels, size, format, (step > 0) as usize),
            )
            .unwrap();
            let again = rxui_slice::render::scene::Frame {
                writes: &[],
                data: &[],
                changed_spaces: &[],
                colors: None,
                ..frame
            };
            let mut full = vec![0u32; pixels.len()];
            let mut copy = scene.clone();
            cpu.draw(&mut copy, &again, target_of(&mut full, size, format, 0))
                .unwrap();
            assert!(copy.damage().is_empty());
            let wrong = pixels.iter().zip(&full).position(|(a, b)| a != b);
            let at = wrong.map(|i| [i % size[0] as usize, i / size[0] as usize]);
            assert_eq!(at, None, "step {step}, scale {scale}");
        }
    }
}
fn target_of(pixels: &mut [u32], size: [u32; 2], format: Format, age: usize) -> CpuTarget<'_> {
    CpuTarget {
        pixels: bytemuck::cast_slice_mut(pixels),
        stride: size[0] as usize * 4,
        format,
        age,
        newest: None,
        is_layer: false,
    }
}
/// The memory of this program in MB, also that of the GPU on macOS.
fn memory() -> u64 {
    #[cfg(target_os = "macos")]
    let gpu = {
        use objc2_metal::MTLDevice;
        let device = objc2_metal::MTLCreateSystemDefaultDevice().unwrap();
        device.currentAllocatedSize() as u64 >> 20
    };
    #[cfg(not(target_os = "macos"))]
    let gpu = 0;
    let id = std::process::id().to_string();
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &id])
        .output()
        .unwrap();
    let kilobytes: u64 = String::from_utf8(out.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    kilobytes / 1024 + gpu
}
#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_thousand_images_that_come_and_go_need_no_memory() {
    struct Map(Value<Option<Image>>);
    impl View for Map {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.image(&self.0);
        }
    }
    let view = Entity::new(Map(Value::new(None)));
    let (mut window, mut text) = (window(&view, 1.), engine());
    let mut screens = all_screens(physical(1.));
    let mut start = 0;
    for step in 0..1100u32 {
        // Each has a megabyte, on each backend. One of three frames shows none.
        let image = || Image::from_rgba8(512, 512, vec![step as u8 | 1; 512 * 512 * 4]).unwrap();
        view.read(|v| v.0.set((step % 3 > 0).then(image)));
        show(&mut window, &mut text, &mut screens);
        if step % 10 == 0 {
            // A window waits for the GPU too.
            screens
                .iter_mut()
                .for_each(|(_, screen)| drop(screen.read()));
        }
        if step == 100 {
            start = memory();
        }
    }
    let end = memory();
    println!("{start} MB after 100 images, {end} MB after 1100");
    assert!(end < start + 150, "{start} MB grew to {end} MB");
}
