//! Pictures of a window, drawn with the CPU.
use rxui_slice::{
    Density, Theme,
    embed::Window,
    render::{
        cpu::{Cpu, CpuScene, CpuTarget, Format},
        engine::Engine,
        scene::Backend,
        text::TextEngine,
    },
};
use std::{fs::File, io::BufWriter, path::Path};

pub const SCALE: f32 = 2.;

pub fn looks() -> [(&'static str, Theme, Density); 4] {
    [
        ("light", Theme::light(), Density::Balanced),
        ("dark", Theme::dark(), Density::Balanced),
        ("high-contrast", Theme::high_contrast(), Density::Balanced),
        ("compact", Theme::dark(), Density::Compact),
    ]
}
pub fn save(path: &Path, window: &mut Window, size: [f32; 2], engine: &mut Engine) {
    // Rows of a list and content that needs its size come with the second frame.
    for _ in 0..3 {
        window.frame(engine);
    }
    window.invalidate_scene();
    window.frame(engine);
    engine.upload_again();
    let mut cpu = Cpu::new();
    cpu.set_glyphs(engine.texture_size(), &engine.take_uploads())
        .unwrap();
    let [width, height] = size.map(|v| (v * SCALE) as usize);
    let mut pixels = vec![0; width * 4 * height];
    let target = CpuTarget {
        pixels: &mut pixels,
        stride: width * 4,
        format: Format::Rgba,
        age: 0,
        newest: None,
        is_layer: false,
    };
    cpu.draw(&mut CpuScene::default(), &window.scene(), target)
        .unwrap();
    let file = BufWriter::new(File::create(path).unwrap());
    let mut encoder = png::Encoder::new(file, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&pixels).unwrap();
}
