//! Draws a page in all looks with the CPU and Metal into PNG files.
//!
//! ```sh
//! cargo run -p rxui-slice --example style_pictures -- folder
//! ```
#[cfg(target_os = "macos")]
#[path = "shared/style_page.rs"]
mod style_page;

#[cfg(target_os = "macos")]
fn main() {
    use rxui_slice::{Density, Theme, engine::Engine};
    use std::path::PathBuf;

    let folder = PathBuf::from(std::env::args().nth(1).expect("the first argument is a folder"));
    let looks = [
        ("light", Theme::light(), Density::Balanced),
        ("dark", Theme::dark(), Density::Balanced),
        ("high-contrast", Theme::high_contrast(), Density::Balanced),
        ("compact", Theme::dark(), Density::Compact),
    ];
    let mut engine = Engine::new();
    engine.load_system_fonts();
    for (name, theme, density) in looks {
        draw::page(&folder, name, theme, density, &mut engine);
    }
}
#[cfg(not(target_os = "macos"))]
fn main() {
    println!("this example needs macOS, because it compares with Metal");
}

#[cfg(target_os = "macos")]
mod draw {
    use super::style_page::Page;
    use rxui_slice::{
        Density, Theme, Window,
        cpu::{Cpu, CpuScene, CpuTarget, Format},
        engine::Engine,
        metal::{Metal, MetalScene, OffscreenTexture},
        scene::Backend,
        text::TextEngine,
    };
    use std::{fs::File, io::BufWriter, path::Path};

    /// Width and height in logical pixels, and the scale.
    const SIZE: [f32; 2] = [760., 900.];
    const SCALE: f32 = 2.;

    pub fn page(folder: &Path, name: &str, theme: Theme, density: Density, engine: &mut Engine) {
        let page = Page::new();
        page.update(|_, cx| cx.set_density(density));
        let mut window = Window::new(&page, SIZE, SCALE);
        window.set_theme(theme);
        // Rows of a list and content that needs its size come with the second frame.
        for _ in 0..3 {
            window.frame(engine);
        }
        window.invalidate_scene();
        window.frame(engine);
        engine.upload_again();
        let (size, glyphs) = (engine.texture_size(), engine.take_uploads());
        let pixels = SIZE.map(|v| (v * SCALE) as u32);

        let frame = window.scene();
        let mut cpu = Cpu::new();
        cpu.set_glyphs(size, &glyphs).unwrap();
        let stride = pixels[0] as usize * 4;
        let mut picture = vec![0; stride * pixels[1] as usize];
        let target = CpuTarget {
            pixels: &mut picture,
            stride,
            format: Format::Rgba,
            age: 0,
            newest: None,
            is_layer: false,
        };
        cpu.draw(&mut CpuScene::default(), &frame, target).unwrap();
        save(&folder.join(format!("{name}-cpu.png")), pixels, &picture);

        let mut metal = Metal::new().unwrap();
        let texture = OffscreenTexture::new(&metal, pixels).unwrap();
        metal.set_glyphs(size, &glyphs).unwrap();
        let mut scene = MetalScene::default();
        metal.draw(&mut scene, &frame, texture.target()).unwrap();
        let other = texture.read(&mut metal);
        save(&folder.join(format!("{name}-metal.png")), pixels, &other);
        let most = picture.iter().zip(&other).map(|(a, b)| a.abs_diff(*b)).max();
        println!("{name}: the backends differ by at most {} of 255", most.unwrap_or(0));
    }
    fn save(path: &Path, [width, height]: [u32; 2], pixels: &[u8]) {
        let file = BufWriter::new(File::create(path).unwrap());
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(pixels).unwrap();
    }
}
