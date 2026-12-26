//! Draws a page in all looks with the CPU and Metal into PNG files.
//!
//! ```sh
//! cargo run -p rxui --example style_pictures -- folder
//! ```
#[cfg(target_os = "macos")]
#[path = "shared/shapes_page.rs"]
mod shapes_page;
#[cfg(target_os = "macos")]
#[path = "shared/states_page.rs"]
mod states_page;
#[cfg(target_os = "macos")]
#[path = "shared/style_page.rs"]
mod style_page;

#[cfg(target_os = "macos")]
fn main() {
    use rxui::{Density, Theme, render::engine::Engine};
    use std::path::PathBuf;

    let folder = PathBuf::from(
        std::env::args()
            .nth(1)
            .expect("the first argument is a folder"),
    );
    let looks = [
        ("light", Theme::light(), Density::Balanced),
        ("dark", Theme::dark(), Density::Balanced),
        ("high-contrast", Theme::high_contrast(), Density::Balanced),
        ("compact", Theme::dark(), Density::Compact),
    ];
    let mut engine = Engine::new();
    engine.load_system_fonts();
    for (name, theme, density) in looks {
        draw::page(&folder, name, theme.clone(), density, &mut engine);
        draw::shapes(&folder, name, theme.clone(), density, &mut engine);
        draw::states(&folder, name, theme, density, &mut engine);
    }
    contrast::table(&mut engine);
}
#[cfg(not(target_os = "macos"))]
fn main() {
    println!("this example needs macOS, because it compares with Metal");
}

#[cfg(target_os = "macos")]
mod draw {
    use super::{shapes_page::Shapes, states_page::States, style_page::Page};
    use rxui::{
        Density, Entity, Key, PointerButton, Theme, View,
        embed::Window,
        render::{
            cpu::{Cpu, CpuScene, CpuTarget, Format},
            engine::Engine,
            metal::{Metal, MetalScene, OffscreenTexture},
            scene::{Backend, Frame, GlyphUpload},
            text::TextEngine,
        },
    };
    use std::{fs::File, io::BufWriter, path::Path, time::Duration};

    /// Width and height in logical pixels, and the scale.
    const SIZE: [f32; 2] = [760., 530.];
    const SCALE: f32 = 2.;

    pub fn page(folder: &Path, name: &str, theme: Theme, density: Density, engine: &mut Engine) {
        let page = Page::new();
        page.update(|_, cx| cx.set_density(density));
        let mut window = Window::new(&page, SIZE, SCALE);
        window.set_theme(theme);
        // The first link gets the focus.
        window.frame(engine);
        window.key_pressed(Key::Tab);
        picture(folder, name, &mut window, engine);
    }
    pub fn shapes(folder: &Path, name: &str, theme: Theme, density: Density, engine: &mut Engine) {
        let view = Shapes::new();
        view.update(|_, cx| cx.set_density(density));
        let mut window = Window::new(&view, SIZE, SCALE);
        window.set_theme(theme);
        picture(folder, &format!("{name}-shapes"), &mut window, engine);
    }
    /// What a window shows only while the user does something, in two pictures.
    pub fn states(folder: &Path, name: &str, theme: Theme, density: Density, engine: &mut Engine) {
        let view = States::new();
        view.update(|_, cx| cx.set_density(density));
        let mut window = Window::new(&view, SIZE, SCALE);
        window.set_theme(theme);
        settle(&mut window, engine);
        window.set_time(Duration::from_secs(1));
        // Selects text, gives the focus to the first list, and rests above a button.
        window.pointer_moved([21., 28.]);
        window.pointer_pressed(PointerButton::Primary);
        window.pointer_moved([140., 28.]);
        window.pointer_released(PointerButton::Primary);
        window.key_pressed(Key::Tab);
        settle(&mut window, engine);
        window.pointer_moved([430., 66.]);
        settle(&mut window, engine);
        window.set_time(Duration::from_secs(2));
        view.update(|v, _| v.card.set(true));
        picture(folder, &format!("{name}-states"), &mut window, engine);
        // Drags the first panel of the dock to the right side of the last one.
        window.pointer_moved([40., 230.]);
        window.pointer_pressed(PointerButton::Primary);
        for to in [[50., 235.], [600., 300.], [700., 310.]] {
            window.pointer_moved(to);
            settle(&mut window, engine);
        }
        picture(folder, &format!("{name}-drag"), &mut window, engine);
    }
    /// Rows of a list and content that needs its size come with the second frame.
    fn settle(window: &mut Window, engine: &mut Engine) {
        for _ in 0..3 {
            window.frame(engine);
        }
    }
    fn picture(folder: &Path, name: &str, window: &mut Window, engine: &mut Engine) {
        settle(window, engine);
        window.invalidate_scene();
        window.frame(engine);
        engine.upload_again();
        let (size, glyphs) = (engine.texture_size(), engine.take_uploads());
        let frame = window.scene();
        let pixels = SIZE.map(|v| (v * SCALE) as u32);
        let picture = cpu(&frame, size, &glyphs);
        save(&folder.join(format!("{name}-cpu.png")), pixels, &picture);

        let mut metal = Metal::new().unwrap();
        let texture = OffscreenTexture::new(&metal, pixels).unwrap();
        metal.set_glyphs(size, &glyphs).unwrap();
        let mut scene = MetalScene::default();
        metal.draw(&mut scene, &frame, texture.target()).unwrap();
        let other = texture.read(&mut metal);
        save(&folder.join(format!("{name}-metal.png")), pixels, &other);
        let most = picture
            .iter()
            .zip(&other)
            .map(|(a, b)| a.abs_diff(*b))
            .max();
        println!(
            "{name}: the backends differ by at most {} of 255",
            most.unwrap_or(0)
        );
    }
    fn cpu(frame: &Frame<'_>, size: u32, glyphs: &[GlyphUpload]) -> Vec<u8> {
        let mut cpu = Cpu::new();
        cpu.set_glyphs(size, glyphs).unwrap();
        let [width, height] = frame.size.map(|v| v as usize);
        let mut picture = vec![0; width * 4 * height];
        let target = CpuTarget {
            pixels: &mut picture,
            stride: width * 4,
            format: Format::Rgba,
            age: 0,
            newest: None,
            is_layer: false,
        };
        cpu.draw(&mut CpuScene::default(), frame, target).unwrap();
        picture
    }
    /// The picture of a view and its width in pixels.
    pub fn view<V: View>(view: V, size: [f32; 2], engine: &mut Engine) -> (Vec<u8>, usize) {
        let mut window = Window::new(&Entity::new(view), size, SCALE);
        for _ in 0..3 {
            window.frame(engine);
        }
        window.invalidate_scene();
        window.frame(engine);
        engine.upload_again();
        let (size, glyphs) = (engine.texture_size(), engine.take_uploads());
        let frame = window.scene();
        (cpu(&frame, size, &glyphs), frame.size[0] as usize)
    }
    fn save(path: &Path, [width, height]: [u32; 2], pixels: &[u8]) {
        let file = BufWriter::new(File::create(path).unwrap());
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(pixels)
            .unwrap();
    }
}

/// How well white text is readable above pictures.
#[cfg(target_os = "macos")]
mod contrast {
    use super::{draw, style_page::picture};
    use rxui::{Canvas, Color, Shadow, Ui, View, render::engine::Engine, theme};

    const SIZE: [f32; 2] = [340., 60.];
    #[derive(Clone, Copy)]
    enum Below {
        /// The letters on black, to find them.
        Black,
        Nothing,
        Sharp,
        Shadow,
        /// Black with an alpha of 80%.
        Box,
    }
    struct Text {
        size: f32,
        is_busy: bool,
        below: Below,
    }
    impl View for Text {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let (is_busy, below) = (self.is_busy, self.below);
            ui.stack().fill_width().fill_height().show(|ui| {
                ui.canvas(move |_, c: &mut Canvas| match below {
                    Below::Black => {
                        c.fill_rect([0., 0., SIZE[0], SIZE[1]], 0., Color::rgba(0, 0, 0, 255))
                    }
                    _ => picture(c, SIZE, is_busy),
                })
                .fill_width()
                .fill_height();
                let text = ui
                    .label("12 : 7 Channel 4")
                    .font_size(self.size)
                    .color(Color::rgba(255, 255, 255, 255))
                    .margin(8.);
                match below {
                    Below::Black | Below::Nothing => text,
                    Below::Sharp => {
                        text.text_shadow(Shadow::new(Color::rgba(0, 0, 0, 200)).offset([0., 2.]))
                    }
                    Below::Shadow => text.text_shadow(theme::TEXT_SHADOW),
                    Below::Box => text.background(Color::rgba(0, 0, 0, 204)),
                };
            });
        }
    }
    /// The contrast of the letters with the pixels beside them: the middle, and the worst 5%.
    pub fn table(engine: &mut Engine) {
        for (name, below) in [
            ("nothing", Below::Nothing),
            ("sharp copy, 2 lower", Below::Sharp),
            ("TEXT_SHADOW", Below::Shadow),
            ("box, black 80%", Below::Box),
        ] {
            for is_busy in [false, true] {
                for size in [14., 32.] {
                    let mut draw = |below| {
                        draw::view(
                            Text {
                                size,
                                is_busy,
                                below,
                            },
                            SIZE,
                            engine,
                        )
                    };
                    let (letters, width) = draw(Below::Black);
                    let (shown, _) = draw(below);
                    let is_letter = |at: usize| letters[at * 4] > 0;
                    let mut all: Vec<f64> = (width + 1..letters.len() / 4 - width - 1)
                        .filter(|at| !is_letter(*at))
                        // The pixels of the letter that are not white belong to its edge.
                        .filter(|at| {
                            let beside = [at - 1, at + 1, at - width, at + width];
                            beside.into_iter().any(is_letter)
                        })
                        .map(|at| 1.05 / (luminance(&shown[at * 4..]) + 0.05))
                        .collect();
                    all.sort_by(f64::total_cmp);
                    let picture = if is_busy { "busy" } else { "white" };
                    let [worst, middle] = [all.len() / 20, all.len() / 2].map(|at| all[at]);
                    println!("{name}, {picture}, {size} points: {middle:.1}, worst {worst:.1}");
                }
            }
        }
    }
    fn luminance(pixel: &[u8]) -> f64 {
        let light = |v: u8| {
            let v = f64::from(v) / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * light(pixel[0]) + 0.7152 * light(pixel[1]) + 0.0722 * light(pixel[2])
    }
}
