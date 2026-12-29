//! Draws the same frames with all backends and with RXUI 0.2, without a window.
//!
//! Set `RXUI_IMAGES` to a directory to get the pictures of the comparisons with 0.2.
#![allow(
    clippy::single_range_in_vec_init,
    reason = "a frame has a list of changed ranges"
)]
#![cfg(feature = "wgpu")]

#[cfg(target_os = "macos")]
use rxui::render::metal::{Metal, MetalError, MetalScene, OffscreenTexture};
use rxui::{
    Color,
    render::{
        cpu::{Cpu, CpuError, CpuScene, CpuTarget, Format},
        engine::Engine,
        scene::{Backend, Counts, Draw, Frame, GlyphUpload, Instance, Kind, Nv12, Space, Write},
        text::{Fit, FontStyle, Glyph, TextEngine},
        webgpu::{WebGpu, WebGpuError, WebGpuScene},
    },
    video::VideoId,
};
use rxui_draw_02::{
    BoxShadow, CornerRadii, FramebufferOptions, GraphicsContext, Painter, Rect, ShapeDraw, Stroke,
    TextBuffer, TextDraw, TextRasterOptions, TextSystem, Transform2D,
};

#[path = "metal_webgpu_canvas/mod.rs"]
mod canvas;
#[path = "metal_webgpu_window/mod.rs"]
mod window;

const SOURCE_SANS: &[u8] = include_bytes!("fonts/SourceSans3-Regular.otf");
const ARABIC: &[u8] = include_bytes!("fonts/NotoSansArabic.ttf");
const COLOR: &[u8] = include_bytes!("fonts/TestColor.ttf");

const FAMILY: &str = "Source Sans 3";

/// GPUs may round colors differently. The limits of the tests are from an Apple GPU, and an Intel
/// and an NVIDIA GPU are off by one more.
const ROUNDING: u8 = if cfg!(target_os = "macos") { 0 } else { 1 };

/// A backend with a picture to draw to.
trait Screen {
    fn glyphs(&mut self, size: u32, glyphs: &[GlyphUpload]);
    fn draw(&mut self, frame: &Frame<'_>) -> Counts;
    fn video(&mut self, video: VideoId, picture: &Nv12<'_>);
    fn read(&mut self) -> Vec<u8>;
}
#[cfg(target_os = "macos")]
struct MetalScreen {
    metal: Metal,
    scene: MetalScene,
    texture: OffscreenTexture,
}
#[cfg(target_os = "macos")]
impl MetalScreen {
    fn new(size: [u32; 2]) -> Self {
        let metal = Metal::new().unwrap();
        let texture = OffscreenTexture::new(&metal, size).unwrap();
        Self {
            metal,
            scene: MetalScene::default(),
            texture,
        }
    }
    fn try_draw(&mut self, frame: &Frame<'_>) -> Result<Counts, MetalError> {
        let target = self.texture.target();
        self.metal.draw(&mut self.scene, frame, target)
    }
}
#[cfg(target_os = "macos")]
impl Screen for MetalScreen {
    fn draw(&mut self, frame: &Frame<'_>) -> Counts {
        self.try_draw(frame).unwrap()
    }
    fn glyphs(&mut self, size: u32, glyphs: &[GlyphUpload]) {
        self.metal.set_glyphs(size, glyphs).unwrap();
    }
    fn video(&mut self, video: VideoId, picture: &Nv12<'_>) {
        self.metal.set_video(video, picture).unwrap();
    }
    fn read(&mut self) -> Vec<u8> {
        self.texture.read(&mut self.metal)
    }
}
/// Three targets that are used in turn, as those of a window. Their rows have spare room.
struct CpuScreen {
    cpu: Cpu,
    scene: CpuScene,
    size: [u32; 2],
    format: Format,
    targets: [Vec<u32>; 3],
    frames: usize,
}
impl CpuScreen {
    /// Pixels of a row that nothing may change.
    const SPARE: usize = 5;
    const UNTOUCHED: u32 = 0x1234_5678;

    fn new(size: [u32; 2], format: Format) -> Self {
        let pixels = (size[0] as usize + Self::SPARE) * size[1] as usize;
        Self {
            cpu: Cpu::new(),
            scene: CpuScene::default(),
            size,
            format,
            targets: [(); 3].map(|()| vec![Self::UNTOUCHED; pixels]),
            frames: 0,
        }
    }
    fn try_draw(&mut self, frame: &Frame<'_>) -> Result<Counts, CpuError> {
        self.targets.rotate_right(1);
        let [target, newest, _] = &mut self.targets;
        let target = CpuTarget {
            pixels: bytemuck::cast_slice_mut(target),
            stride: (self.size[0] as usize + Self::SPARE) * 4,
            format: self.format,
            age: if self.frames < 3 { 0 } else { 3 },
            newest: (self.frames > 0).then_some(bytemuck::cast_slice(newest)),
            is_layer: false,
        };
        self.frames += 1;
        self.cpu.draw(&mut self.scene, frame, target)
    }
}
impl Screen for CpuScreen {
    fn draw(&mut self, frame: &Frame<'_>) -> Counts {
        self.try_draw(frame).unwrap()
    }
    fn glyphs(&mut self, size: u32, glyphs: &[GlyphUpload]) {
        self.cpu.set_glyphs(size, glyphs).unwrap();
    }
    fn video(&mut self, video: VideoId, picture: &Nv12<'_>) {
        self.cpu.set_video(video, picture).unwrap();
    }
    fn read(&mut self) -> Vec<u8> {
        let width = self.size[0] as usize;
        let mut picture = Vec::new();
        for row in self.targets[0].chunks(width + Self::SPARE) {
            let (row, spare) = row.split_at(width);
            assert!(spare.iter().all(|p| *p == Self::UNTOUCHED));
            picture.extend(row.iter().flat_map(|pixel| {
                let [r, g, b, a] = pixel.to_ne_bytes();
                match self.format {
                    Format::Rgba => [r, g, b, a],
                    Format::Bgra => [b, g, r, a],
                }
            }));
        }
        picture
    }
}
struct WgpuScreen {
    device: wgpu::Device,
    queue: wgpu::Queue,
    gpu: WebGpu,
    scene: WebGpuScene,
    texture: wgpu::Texture,
}
impl WgpuScreen {
    /// `is_webgl2` limits the device to what WebGL2 has.
    fn new([width, height]: [u32; 2], is_webgl2: bool) -> Self {
        let graphics = pollster::block_on(GraphicsContext::headless()).unwrap();
        let (device, queue) = if is_webgl2 {
            let limits = wgpu::Limits::downlevel_webgl2_defaults();
            let options = wgpu::DeviceDescriptor {
                required_limits: limits,
                ..Default::default()
            };
            pollster::block_on(graphics.adapter().request_device(&options)).unwrap()
        } else {
            (graphics.device().clone(), graphics.queue().clone())
        };
        let gpu = WebGpu::new(&device, &queue);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        Self {
            device,
            queue,
            gpu,
            scene: WebGpuScene::default(),
            texture,
        }
    }
    fn try_draw(&mut self, frame: &Frame<'_>) -> Result<Counts, WebGpuError> {
        let view = self.texture.create_view(&Default::default());
        self.gpu.draw(&mut self.scene, frame, &view)
    }
}
impl Screen for WgpuScreen {
    fn draw(&mut self, frame: &Frame<'_>) -> Counts {
        self.try_draw(frame).unwrap()
    }
    fn glyphs(&mut self, size: u32, glyphs: &[GlyphUpload]) {
        self.gpu.set_glyphs(size, glyphs).unwrap();
    }
    fn video(&mut self, video: VideoId, picture: &Nv12<'_>) {
        self.gpu.set_video(video, picture).unwrap();
    }
    fn read(&mut self) -> Vec<u8> {
        let (width, height) = (self.texture.width(), self.texture.height());
        let stride = (width * 4).next_multiple_of(256);
        let device = &self.device;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(stride * height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            self.texture.size(),
        );
        self.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let bytes = buffer.slice(..).get_mapped_range().unwrap();
        bytes
            .chunks(stride as usize)
            .flat_map(|row| &row[..width as usize * 4])
            .copied()
            .collect()
    }
}
const NAMES: &[&str] = &[
    "wgpu",
    "WebGL2",
    "CPU",
    #[cfg(target_os = "macos")]
    "Metal",
];
fn new_screen(name: &str, size: [u32; 2]) -> Box<dyn Screen> {
    match name {
        #[cfg(target_os = "macos")]
        "Metal" => Box::new(MetalScreen::new(size)),
        "CPU" => Box::new(CpuScreen::new(size, Format::Bgra)),
        _ => Box::new(WgpuScreen::new(size, name == "WebGL2")),
    }
}
/// The first one is the reference.
fn screens(size: [u32; 2]) -> Vec<(&'static str, Box<dyn Screen>)> {
    let screen = |name: &&'static str| (*name, new_screen(name, size));
    NAMES.iter().map(screen).collect()
}

/// A complete scene, of which frames can send all or a part.
#[derive(Clone)]
struct Scene {
    size: [u32; 2],
    scale: f32,
    background: [f32; 4],
    instances: Vec<Instance>,
    spaces: Vec<Space>,
    colors: Vec<[f32; 4]>,
    draws: Vec<Draw>,
    glyph_size: u32,
    glyphs: Vec<GlyphUpload>,
}
const EVERYWHERE: [f32; 4] = [-1e6, -1e6, 1e6, 1e6];
fn space(offset: [f32; 2], scale: f32, opacity: f32, clip: [f32; 4]) -> Space {
    Space {
        offset,
        scale,
        opacity,
        clip,
    }
}
impl Scene {
    fn new(size: [u32; 2], scale: f32) -> Self {
        Self {
            size,
            scale,
            background: [26. / 255., 31. / 255., 38. / 255., 1.],
            instances: Vec::new(),
            spaces: vec![space([0.; 2], 1., 1., EVERYWHERE)],
            colors: Vec::new(),
            draws: Vec::new(),
            glyph_size: 0,
            glyphs: Vec::new(),
        }
    }
    fn text(&mut self, engine: &mut Engine, text: &str, style: &FontStyle, at: [f32; 2]) {
        let mut glyphs = Vec::new();
        engine.glyphs(text, style, Fit::Line, self.scale, &mut glyphs);
        let paint = Color::rgba(255, 255, 255, 255);
        (self.instances).extend(glyphs.iter().map(|glyph| instance(glyph, at, paint, 0)));
    }
    fn take_glyphs(&mut self, engine: &mut Engine) {
        self.glyph_size = engine.texture_size();
        self.glyphs = engine.take_uploads();
    }
    fn draws(&self) -> Vec<Draw> {
        if self.draws.is_empty() {
            vec![Draw::Instances(0..self.instances.len() as u32)]
        } else {
            self.draws.clone()
        }
    }
    /// Sends everything.
    fn draw(&self, screen: &mut dyn Screen) -> Counts {
        screen.glyphs(self.glyph_size, &self.glyphs);
        self.with_frame(|frame| screen.draw(frame))
    }
    fn with_frame<R>(&self, f: impl FnOnce(&Frame<'_>) -> R) -> R {
        let count = self.instances.len() as u32;
        let writes = [Write {
            at: 0,
            data: 0..count,
        }];
        f(&Frame {
            writes: &writes,
            data: &self.instances,
            changed_spaces: &[0..self.spaces.len() as u32],
            colors: Some(&self.colors),
            draws: &self.draws(),
            ..self.unchanged()
        })
    }
    /// A frame without changes and draws.
    fn unchanged(&self) -> Frame<'_> {
        Frame {
            size: self.size,
            scale_factor: self.scale,
            background: self.background,
            instances: self.instances.len() as u32,
            writes: &[],
            data: &[],
            spaces: &self.spaces,
            changed_spaces: &[],
            colors: None,
            rounds: None,
            draws: &[],
        }
    }
    fn render(&self) -> Vec<(&'static str, Vec<u8>)> {
        self.render_near(1000)
    }
    /// As [`Self::render`], but one of `few` pixels may differ by two more.
    fn render_near(&self, few: usize) -> Vec<(&'static str, Vec<u8>)> {
        let screens = screens(self.size);
        let render = |(name, mut screen): (_, Box<dyn Screen>)| {
            self.draw(&mut *screen);
            (name, screen.read())
        };
        let pictures: Vec<_> = screens.into_iter().map(render).collect();
        for (name, picture) in &pictures[1..] {
            assert_near(name, picture, "wgpu", &pictures[0].1, 1, few);
        }
        pictures
    }
}
#[test]
#[ignore = "needs a GPU"]
fn a_wgpu_viewport_is_an_immutable_image_between_native_layers() {
    let size = [19, 9];
    let mut gpu = WgpuScreen::new(size, false);
    let mut other = WgpuScreen::new(size, false);
    let mut cpu = CpuScreen::new(size, Format::Rgba);
    #[cfg(target_os = "macos")]
    let mut metal = MetalScreen::new(size);
    for format in [
        wgpu::TextureFormat::Rgba8UnormSrgb,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    ] {
        let mut descriptor = wgpu::TextureDescriptor {
            label: None,
            size: gpu.texture.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        };
        let source = gpu.device.create_texture(&descriptor);
        descriptor.usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let private = gpu.device.create_texture(&descriptor);
        assert!(rxui::Image::from_wgpu(&gpu.device, &gpu.queue, &private).is_err());
        let clear = |color| {
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            let view = source.create_view(&Default::default());
            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            gpu.queue.submit([encoder.finish()]);
        };
        clear(wgpu::Color::RED);
        let image = rxui::Image::from_wgpu(&gpu.device, &gpu.queue, &source).unwrap();
        clear(wgpu::Color::GREEN);
        let mut scene = Scene::new(size, 1.);
        scene.spaces.push(space([0.; 2], 1., 1., [3., 0., 16., 9.]));
        scene
            .instances
            .push(boxed([0., 0., 19., 9.], 0., Color::rgb(0, 0, 255), 0));
        scene.instances.push(Instance {
            rect: [0., 0., 19., 9.],
            space_kind: Instance::pack(1, Kind::Image),
            ..Default::default()
        });
        scene
            .instances
            .push(boxed([6., 0., 6., 9.], 0., Color::rgb(0, 255, 0), 0));
        scene.draws = vec![
            Draw::Instances(0..1),
            Draw::Image {
                image: image.clone(),
                instances: 1..2,
                levels: 0..1,
            },
            Draw::Instances(2..3),
        ];
        let check = |screen: &mut dyn Screen| {
            let counts = scene.draw(screen);
            let pixels = screen.read();
            assert_eq!(pixel(&pixels, 19, [1, 4]), [0, 0, 255, 255]);
            assert_eq!(pixel(&pixels, 19, [4, 4]), [255, 0, 0, 255]);
            assert_eq!(pixel(&pixels, 19, [9, 4]), [0, 255, 0, 255]);
            counts.bytes
        };
        // No upload of the image (684 bytes) on the device that made it.
        assert!(check(&mut gpu) < 684);
        #[cfg(target_os = "macos")]
        assert!(check(&mut metal) < 684);
        assert!(check(&mut other) >= 684);
        check(&mut cpu);
        assert_eq!(image.crop([1, 1, 5, 5]).unwrap().size(), [5, 5]);
    }
}

fn instance(glyph: &Glyph, at: [f32; 2], color: Color, space: u32) -> Instance {
    let [x, y, w, h] = glyph.rect;
    Instance {
        rect: [at[0] + x, at[1] + y, w, h],
        shape: glyph.texels,
        color,
        space_kind: Instance::pack(space, glyph.kind),
        ..Instance::default()
    }
}
fn boxed(rect: [f32; 4], radius: f32, color: Color, space: u32) -> Instance {
    Instance {
        rect,
        shape: [radius; 4],
        color,
        space_kind: Instance::pack(space, Kind::Box),
        ..Instance::default()
    }
}
/// Down, or to the right if `right` is 1. The second color is half transparent.
fn gradient(rect: [f32; 4], radius: f32, right: f32, space: u32) -> Instance {
    Instance {
        border_color: Color::theme(1),
        border: right,
        space_kind: Instance::pack(space, Kind::Gradient),
        ..boxed(rect, radius, Color::rgba(40, 90, 220, 255), space)
    }
}
fn style(size: f32) -> FontStyle {
    FontStyle {
        size,
        line_height: (size * 1.4).round(),
        weight: 400,
        ..FontStyle::default()
    }
}
fn difference(a: &[u8], b: &[u8]) -> (u8, usize) {
    assert_eq!(a.len(), b.len());
    let mut largest = 0;
    let mut pixels = 0;
    for (a, b) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        let d = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        largest = largest.max(d);
        pixels += usize::from(d > 0);
    }
    (largest, pixels)
}
/// How many pixels differ by more than `limit`.
fn far_pixels(a: &[u8], b: &[u8], limit: u8) -> usize {
    let (a, b) = (a.as_chunks::<4>().0, b.as_chunks::<4>().0);
    let is_far =
        |(a, b): &(&[u8; 4], &[u8; 4])| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > limit);
    a.iter().zip(b).filter(is_far).count()
}
/// A GPU is up to 1.6 steps away from the exact value in dark colors, and the CPU backend at most
/// 0.52. So one of 1000 pixels of the CPU may differ by two more from those of a GPU.
fn assert_close(name: &str, a: &[u8], other: &str, b: &[u8], tolerance: u8) {
    assert_near(name, a, other, b, tolerance, 1000);
}
/// As [`assert_close`], but one of `few` pixels may differ by two more.
fn assert_near(name: &str, a: &[u8], other: &str, b: &[u8], tolerance: u8, few: usize) {
    let (largest, pixels) = difference(a, b);
    let (mut limit, mut rare) = (tolerance, tolerance);
    if name == "CPU" && other != "CPU" {
        limit = tolerance.max(1);
        rare = limit + 2;
    }
    let far = far_pixels(a, b, limit);
    assert!(
        largest <= rare && far <= a.len() / 4 / few,
        "{name} and {other} differ by {largest} in one of {pixels} pixels, {far} are too far"
    );
}
fn pixel(picture: &[u8], width: u32, [x, y]: [u32; 2]) -> [u8; 4] {
    let start = (y * width + x) as usize * 4;
    picture[start..start + 4].try_into().unwrap()
}
fn save(name: &str, picture: &[u8], [width, height]: [u32; 2]) {
    let Some(directory) = std::env::var_os("RXUI_IMAGES") else {
        return;
    };
    let path = std::path::Path::new(&directory).join(format!("{name}.png"));
    let mut encoder = png::Encoder::new(std::fs::File::create(path).unwrap(), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(picture).unwrap();
}

/// Boxes, shadows, glyphs, an unused instance, a scaled space and a theme color.
fn mixed(engine: &mut Engine, scale: f32) -> Scene {
    let mut scene = Scene::new([400, 300], scale);
    scene.colors = vec![[0.2, 0.6, 0.9, 1.], [0.9, 0.3, 0.2, 0.5]];
    scene
        .spaces
        .push(space([20.25, 130.5], 1.5, 0.7, [30.3, 100., 150.6, 190.2]));
    scene.instances = vec![
        Instance {
            rect: [20., 20., 100., 50.],
            shape: [12.; 4],
            color: Color::rgba(0, 0, 0, 160),
            border: 6.,
            space_kind: Instance::pack(0, Kind::Shadow),
            ..Instance::default()
        },
        Instance {
            border_color: Color::rgba(255, 220, 0, 200),
            border: 1.5,
            ..boxed([20.3, 18.7, 100., 50.], 12., Color::theme(0), 0)
        },
        Instance::default(),
        Instance {
            shape: [0., 40., 8., 3.],
            ..boxed([140., 20., 50., 30.], 0., Color::theme(1), 0)
        },
        boxed([0., 0., 60., 30.], 5., Color::rgba(90, 200, 90, 255), 1),
        boxed([10., 90., 90., 0.4], 0., Color::rgba(255, 255, 255, 255), 0),
        gradient([210., 20., 60., 80.], 0., 0., 0),
        gradient([280.3, 20.6, 100.5, 40.], 8., 1., 0),
        gradient([280., 70., 100., 30.], 15., 0., 0),
        gradient([60., 0., 30., 30.], 4., 1., 1),
        // The table has no such color.
        boxed([210., 110., 20., 20.], 0., Color::theme(9), 0),
        // A share of a color that has an alpha itself.
        boxed(
            [240., 110., 20., 20.],
            0.,
            Color::theme(1).with_alpha(0.4),
            0,
        ),
    ];
    scene.text(engine, "Boxes, 12.5 V", &style(14.), [30., 30.]);
    let mut glyphs = Vec::new();
    engine.glyphs("Scaled", &style(13.), Fit::Line, scale * 1.5, &mut glyphs);
    let paint = Color::rgba(255, 240, 230, 255);
    (scene.instances).extend(glyphs.iter().map(|g| instance(g, [4., 4.], paint, 1)));
    scene.take_glyphs(engine);
    scene
}
fn engine() -> Engine {
    let mut engine = Engine::new();
    for font in [SOURCE_SANS, ARABIC, COLOR] {
        engine.load_font(font.to_vec()).unwrap();
    }
    engine.set_family(FAMILY);
    engine
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn all_backends_draw_the_same() {
    for scale in [1., 1.25, 2.] {
        let scene = mixed(&mut engine(), scale);
        let pictures = scene.render();
        for (name, picture) in &pictures {
            save(&format!("mixed-{name}-{scale}"), picture, scene.size);
        }
        for (name, picture) in &pictures[1..] {
            let found = difference(&pictures[0].1, picture);
            println!("scale {scale}, {name}: largest and number {found:?}");
        }
        assert_eq!(pixel(&pictures[0].1, 400, [399, 299]), [26, 31, 38, 255]);
        let missing = [220., 120.].map(|v| (v * scale) as u32);
        if missing[0] < 400 {
            assert_eq!(pixel(&pictures[0].1, 400, missing), [255, 0, 255, 255]);
        }
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn partial_writes_give_the_same_picture_as_a_full_write_in_every_buffer() {
    let mut engine = engine();
    let size = [320, 200];
    let mut scene = Scene::new(size, 1.);
    for row in 0..10 {
        for column in 0..8 {
            let at = [column as f32 * 40., row as f32 * 20.];
            scene.text(&mut engine, "012345", &style(12.), at);
        }
    }
    // Digits of any label can appear later.
    let mut spare = Scene::new(size, 1.);
    spare.text(&mut engine, "0123456789 0.1.2.3.4", &style(12.), [0.; 2]);
    scene.take_glyphs(&mut engine);
    for (name, mut screen) in screens(size) {
        scene.draw(&mut *screen);
        let mut scene = scene.clone();
        for frame in 0..14usize {
            // One label, neighbors, an overlap with the frame before, and at times nothing
            // or everything.
            let labels: Vec<usize> = match frame {
                5 => vec![],
                9 => (0..80).collect(),
                _ => vec![frame % 3, 40 + frame, 41 + frame, 79 - frame],
            };
            let mut data = Vec::new();
            let mut writes = Vec::new();
            for label in labels {
                let first = label * 6;
                for (i, instance) in scene.instances[first..first + 6].iter_mut().enumerate() {
                    instance.color = Color::rgba((frame * 17) as u8, 255, (i * 40) as u8, 255);
                    instance.rect[0] += if frame % 2 == 0 { 1. } else { -1. };
                }
                let start = data.len() as u32;
                data.extend_from_slice(&scene.instances[first..first + 6]);
                writes.push(Write {
                    at: first as u32,
                    data: start..start + 6,
                });
            }
            let counts = screen.draw(&Frame {
                writes: &writes,
                data: &data,
                draws: &scene.draws(),
                ..scene.unchanged()
            });
            assert_eq!(counts.instances as usize, data.len());
            assert_eq!(counts.draws, 1);
            let mut full = new_screen(name, size);
            scene.draw(&mut *full);
            assert!(screen.read() == full.read(), "{name}, frame {frame}");
        }
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_growing_scene_keeps_its_instances() {
    let size = [256, 256];
    let at = |i: u32| {
        let (x, y) = (i % 32 * 8, i / 32 * 8);
        let color = Color::rgba((i * 7) as u8, (i * 13) as u8, 200, 255);
        boxed([x as f32, y as f32, 7., 7.], 1., color, 0)
    };
    for (name, mut screen) in screens(size) {
        let mut scene = Scene::new(size, 1.);
        scene.instances = vec![at(0)];
        scene.draw(&mut *screen);
        while scene.instances.len() < 1000 {
            let old = scene.instances.len() as u32;
            // Small steps stay within the room, and large ones do not.
            let new = old
                + if old.is_multiple_of(3) {
                    1
                } else {
                    old / 2 + 1
                };
            scene.instances.extend((old..new).map(at));
            // The first instance changes too, so that buffers have something to catch up.
            scene.instances[0].color = Color::rgba(new as u8, 0, 0, 255);
            let mut data = vec![scene.instances[0]];
            data.extend_from_slice(&scene.instances[old as usize..]);
            let writes = [
                Write { at: 0, data: 0..1 },
                Write {
                    at: old,
                    data: 1..1 + new - old,
                },
            ];
            screen.draw(&Frame {
                writes: &writes,
                data: &data,
                draws: &scene.draws(),
                ..scene.unchanged()
            });
            let mut full = new_screen(name, size);
            scene.draw(&mut *full);
            assert!(screen.read() == full.read(), "{name}, {new} instances");
        }
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_scene_can_shrink_and_grow_again() {
    let size = [64, 64];
    let at = |i: u32, color| {
        let place = [(i % 8 * 8) as f32, (i / 8 * 8) as f32, 7., 7.];
        boxed(place, 1., color, 0)
    };
    let (red, green) = (Color::rgba(255, 0, 0, 255), Color::rgba(0, 255, 0, 255));
    for (name, mut screen) in screens(size) {
        let mut scene = Scene::new(size, 1.);
        scene.instances = (0..64).map(|i| at(i, red)).collect();
        scene.draw(&mut *screen);
        for (count, color) in [(64, green), (3, red), (2, green), (40, red), (64, green)] {
            let old = scene.instances.len() as u32;
            // Instances that come back are new to the backend.
            let first = if count > old { old } else { count - 1 };
            scene.instances.truncate(first as usize);
            scene.instances.extend((first..count).map(|i| at(i, color)));
            let writes = [Write {
                at: first,
                data: 0..count - first,
            }];
            screen.draw(&Frame {
                writes: &writes,
                data: &scene.instances[first as usize..],
                draws: &scene.draws(),
                ..scene.unchanged()
            });
            let mut full = new_screen(name, size);
            scene.draw(&mut *full);
            assert!(screen.read() == full.read(), "{name}, {count} instances");
        }
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_change_outside_of_a_smaller_scene_is_left_out() {
    let size = [64, 64];
    let at = |i: u32| {
        let place = [(i % 8 * 8) as f32, (i % 64 / 8 * 8) as f32, 7., 7.];
        boxed(place, 1., Color::rgba(0, i as u8 | 1, 0, 255), 0)
    };
    for (name, mut screen) in screens(size) {
        let mut scene = Scene::new(size, 1.);
        scene.instances = vec![at(0), at(1)];
        scene.draw(&mut *screen);
        // Each buffer has room for few instances when the scene grows for one or two frames.
        for count in [2, 2, 2, 60, 2, 2, 2, 200, 190, 2, 3, 2] {
            let old = scene.instances.len() as u32;
            let first = if count > old { old } else { count - 1 };
            scene.instances.truncate(first as usize);
            scene.instances.extend((first..count).map(at));
            let writes = [Write {
                at: first,
                data: 0..count - first,
            }];
            screen.draw(&Frame {
                writes: &writes,
                data: &scene.instances[first as usize..],
                draws: &scene.draws(),
                ..scene.unchanged()
            });
        }
        let mut full = new_screen(name, size);
        scene.draw(&mut *full);
        assert!(screen.read() == full.read(), "{name}");
    }
}

/// Frames send only the spaces that differ, and the table grows. A buffer can lack the changes of
/// several frames, and a table in a texture has 256 spaces in a row.
#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn changed_spaces_reach_every_buffer() {
    let size = [320, 320];
    let at = |i: usize, step: usize| {
        let place = [(i % 32 * 10) as f32, (i / 32 * 10 + step % 3) as f32];
        space(place, 1., 1. - (step % 4) as f32 / 8., EVERYWHERE)
    };
    let boxes = |count: usize| {
        let color = Color::rgba(90, 200, 40, 255);
        (0..count).map(move |i| boxed([1., 1., 7., 7.], 1., color, i as u32))
    };
    for (name, mut screen) in screens(size) {
        let mut scene = Scene::new(size, 1.);
        scene.spaces = (0..300).map(|i| at(i, 0)).collect();
        scene.instances = boxes(300).collect();
        scene.draw(&mut *screen);
        for step in 1..12 {
            // Near each other, far from each other, and across the end of a row.
            let mut changed = vec![step as u32..step as u32 + 2, 254..258];
            if step % 3 == 0 {
                changed = vec![7..8];
            }
            let old = scene.spaces.len();
            if step % 4 == 0 {
                let count = old + 200;
                scene.spaces.extend((old..count).map(|i| at(i, step)));
                scene.instances = boxes(count).collect();
                changed.push(old as u32..count as u32);
            }
            for i in changed.iter().flat_map(|r| r.clone()) {
                scene.spaces[i as usize] = at(i as usize, step);
            }
            let writes = [Write {
                at: old as u32,
                data: 0..(scene.spaces.len() - old) as u32,
            }];
            screen.draw(&Frame {
                writes: &writes,
                data: &scene.instances[old..],
                changed_spaces: &changed,
                draws: &scene.draws(),
                ..scene.unchanged()
            });
            let mut full = new_screen(name, size);
            scene.draw(&mut *full);
            assert!(screen.read() == full.read(), "{name}, step {step}");
        }
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn glyphs_survive_a_larger_texture() {
    let size = [1400, 1300];
    let mut pictures = Vec::new();
    for (name, mut screen) in screens(size) {
        let mut engine = engine();
        let mut scene = Scene::new(size, 1.);
        let first = engine.texture_size();
        let mut y = 0.;
        for (frame, font_size) in [12., 30., 60., 130., 200., 260.].into_iter().enumerate() {
            let old = scene.instances.len() as u32;
            let text = "Sphinx of 1984";
            scene.text(&mut engine, text, &style(font_size), [4., y]);
            y += font_size * 1.4;
            let resized = engine.texture_size() != scene.glyph_size;
            scene.take_glyphs(&mut engine);
            let writes = [Write {
                at: old,
                data: 0..scene.instances.len() as u32 - old,
            }];
            let initial = frame == 0;
            screen.glyphs(scene.glyph_size, &scene.glyphs);
            screen.draw(&Frame {
                writes: &writes,
                data: &scene.instances[old as usize..],
                changed_spaces: if initial { &[0..1] } else { &[] },
                colors: initial.then_some(&scene.colors),
                draws: &scene.draws(),
                ..scene.unchanged()
            });
            assert!(!resized || !scene.glyphs.is_empty());
        }
        assert!(engine.texture_size() > first);
        assert_eq!(engine.generation(), 0);
        let grown = screen.read();
        engine.upload_again();
        scene.take_glyphs(&mut engine);
        let mut full = new_screen(name, size);
        scene.draw(&mut *full);
        assert!(grown == full.read(), "{name}");
        save(&format!("grown-{name}"), &grown, size);
        pictures.push(grown);
    }
    for (name, picture) in NAMES.iter().zip(&pictures) {
        assert_close(name, picture, "wgpu", &pictures[0], 1);
    }
}

/// A backend and its targets, for tests with several windows.
trait Offscreen: Sized {
    type Gpu: Backend;
    fn gpu() -> Self::Gpu;
    fn new(gpu: &mut Self::Gpu, size: [u32; 2]) -> Self;
    fn draw(
        &self,
        gpu: &mut Self::Gpu,
        scene: &mut <Self::Gpu as Backend>::Scene,
        frame: &Frame<'_>,
    ) -> Counts;
    fn read(&self, gpu: &mut Self::Gpu) -> Vec<u8>;
}
#[cfg(target_os = "macos")]
impl Offscreen for OffscreenTexture {
    type Gpu = Metal;
    fn gpu() -> Metal {
        Metal::new().unwrap()
    }
    fn new(gpu: &mut Metal, size: [u32; 2]) -> Self {
        OffscreenTexture::new(gpu, size).unwrap()
    }
    fn draw(&self, gpu: &mut Metal, scene: &mut MetalScene, frame: &Frame<'_>) -> Counts {
        gpu.draw(scene, frame, self.target()).unwrap()
    }
    fn read(&self, gpu: &mut Metal) -> Vec<u8> {
        self.read(gpu)
    }
}

/// One picture that always has the last frame.
struct CpuPicture(std::cell::RefCell<Vec<u32>>, [u32; 2]);
impl Offscreen for CpuPicture {
    type Gpu = Cpu;
    fn gpu() -> Cpu {
        Cpu::new()
    }
    fn new(_: &mut Cpu, size: [u32; 2]) -> Self {
        Self(vec![0; (size[0] * size[1]) as usize].into(), size)
    }
    fn draw(&self, cpu: &mut Cpu, scene: &mut CpuScene, frame: &Frame<'_>) -> Counts {
        let mut pixels = self.0.borrow_mut();
        let target = CpuTarget {
            pixels: bytemuck::cast_slice_mut(&mut pixels),
            stride: self.1[0] as usize * 4,
            format: Format::Rgba,
            age: 1,
            newest: None,
            is_layer: false,
        };
        cpu.draw(scene, frame, target).unwrap()
    }
    fn read(&self, _: &mut Cpu) -> Vec<u8> {
        bytemuck::cast_slice(&self.0.borrow()).to_vec()
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_replaced_glyph_does_not_change_running_frames_on_metal() {
    a_replaced_glyph_does_not_change_running_frames::<OffscreenTexture>();
}
/// An engine that empties its textures puts other glyphs where running frames read theirs.
#[cfg(target_os = "macos")]
fn a_replaced_glyph_does_not_change_running_frames<T: Offscreen>() {
    let size = [1024, 1024];
    let mut gpu = T::gpu();
    let textures = [(); 3].map(|()| T::new(&mut gpu, size));
    let mut scenes = [(); 3].map(|()| <T::Gpu as Backend>::Scene::default());
    let mut scene = Scene::new(size, 1.);
    // Each layer adds a little light, and there are enough of them that a frame is still
    // running when the next one is written.
    let glyph = Instance {
        rect: [0., 0., 1024., 1024.],
        // Away from the empty texels around the block.
        shape: [2., 2., 12., 12.],
        color: Color::rgba(255, 255, 255, 255),
        space_kind: Instance::pack(0, Kind::Glyph),
        ..Instance::default()
    };
    scene.instances = vec![glyph; 200];
    // Each picture belongs to another window of the same backend.
    for (step, (texture, window)) in textures.iter().zip(&mut scenes).enumerate() {
        let glyphs = [GlyphUpload {
            texture: rxui::render::scene::GlyphTexture::Mask,
            rect: [0, 0, 16, 16],
            pixels: vec![[0, 2, 3][step]; 256],
        }];
        gpu.set_glyphs(64, &glyphs).unwrap();
        scene.with_frame(|frame| texture.draw(&mut gpu, window, frame));
    }
    let light = textures.map(|texture| {
        let picture = texture.read(&mut gpu);
        assert!(
            picture.chunks(4).all(|p| p == &picture[..4]),
            "not one color"
        );
        picture[0]
    });
    // One layer of 200 covers 0, 2 or 3 of 255, in linear light.
    assert!(light[0] < light[1] && light[1] < light[2], "{light:?}");
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn spaces_move_scale_fade_and_clip() {
    let size = [100, 100];
    let mut scene = Scene::new(size, 2.);
    scene.background = [0., 0., 0., 1.];
    let white = Color::rgba(255, 255, 255, 255);
    scene.instances = vec![boxed([5., 5., 10., 10.], 0., white, 1)];
    // The box is at 10 + 5 * 2 = 20 to 40 in logical pixels, and at 40 to 80 in physical ones.
    // The clip leaves 45 to 71: it holds whole pixels, as a scissor.
    scene
        .spaces
        .push(space([10., 10.], 2., 0.5, [22.7, 0., 35.2, 50.]));
    for (name, picture) in scene.render() {
        // Half of white light is 188 in sRGB.
        let gray = [188, 188, 188, 255];
        let black = [0, 0, 0, 255];
        for (x, y, color) in [
            (44, 60, black),
            (45, 60, gray),
            (70, 60, gray),
            (71, 60, black),
            (60, 39, black),
            (60, 40, gray),
            (60, 79, gray),
            (60, 80, black),
        ] {
            let found = pixel(&picture, 100, [x, y]);
            assert_close(
                "found",
                &found,
                &format!("{name} at {x}, {y}"),
                &color,
                ROUNDING,
            );
        }
    }
    // One space changes and nothing else, in every buffer.
    for (name, mut screen) in screens(size) {
        scene.draw(&mut *screen);
        let mut scene = scene.clone();
        for step in 0..5 {
            scene.spaces[1].offset[1] = 10. + step as f32;
            let counts = screen.draw(&Frame {
                changed_spaces: &[1..2],
                draws: &scene.draws(),
                ..scene.unchanged()
            });
            assert_eq!(counts.instances, 0);
            let picture = screen.read();
            let top = 40 + step * 2;
            assert_eq!(pixel(&picture, 100, [60, top - 1])[0], 0, "{name}");
            let light = pixel(&picture, 100, [60, top]);
            assert_close(
                name,
                &light,
                "half of the light",
                &[188, 188, 188, 255],
                ROUNDING,
            );
        }
    }
    // An index outside of the table draws nothing.
    scene.instances[0].space_kind = Instance::pack(7, Kind::Box);
    for (_, picture) in scene.render() {
        assert!(picture.chunks(4).all(|p| p == [0, 0, 0, 255]));
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_new_theme_writes_only_the_colors() {
    let size = [16, 16];
    let mut scene = Scene::new(size, 1.);
    scene.colors = vec![[1., 0., 0., 1.], [0., 128. / 255., 0., 1.]];
    scene.instances = vec![
        boxed([0., 0., 8., 16.], 0., Color::theme(0), 0),
        boxed([8., 0., 8., 16.], 0., Color::theme(1), 0),
    ];
    for (name, mut screen) in screens(size) {
        scene.draw(&mut *screen);
        let picture = screen.read();
        assert_eq!(pixel(&picture, 16, [2, 2]), [255, 0, 0, 255], "{name}");
        assert_eq!(pixel(&picture, 16, [12, 2]), [0, 128, 0, 255], "{name}");
        let colors = [[0., 0., 1., 1.], [1., 1., 1., 0.]];
        let counts = screen.draw(&Frame {
            colors: Some(&colors),
            draws: &scene.draws(),
            ..scene.unchanged()
        });
        assert_eq!(counts.instances, 0);
        // The next frames use other buffers, which need the colors too.
        for _ in 0..4 {
            let picture = screen.read();
            assert_eq!(pixel(&picture, 16, [2, 2]), [0, 0, 255, 255], "{name}");
            assert_eq!(pixel(&picture, 16, [12, 2]), [26, 31, 38, 255], "{name}");
            screen.draw(&Frame {
                draws: &scene.draws(),
                ..scene.unchanged()
            });
        }
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_scene_can_shrink_in_every_buffer() {
    let size = [16, 16];
    let of = |count: usize, green: u8| {
        let mut scene = Scene::new(size, 1.);
        let paint = Color::rgba(0, green, 0, 255);
        scene.instances = vec![boxed([0., 0., 16., 16.], 0., paint, 0); count];
        scene
    };
    for (name, mut screen) in screens(size) {
        // The large scene reaches one buffer, while the next one still has the small size.
        for (step, count) in [4, 4, 400, 4, 4, 900, 3, 4, 5].into_iter().enumerate() {
            let green = 100 + step as u8;
            of(count, green).draw(&mut *screen);
            if step % 4 == 3 {
                let picture = screen.read();
                assert_eq!(pixel(&picture, 16, [8, 8]), [0, green, 0, 255], "{name}");
            }
        }
    }
}

/// A picture of one color, given as brightness, blue and red difference.
struct Plain {
    size: [u32; 2],
    luma: Vec<u8>,
    chroma: Vec<u8>,
}
impl Plain {
    fn new(size: [u32; 2], [y, u, v]: [u8; 3]) -> Self {
        let pixels = (size[0] * size[1]) as usize;
        Self {
            size,
            luma: vec![y; pixels],
            chroma: [u, v].repeat(pixels / 4),
        }
    }
    fn nv12(&self) -> Nv12<'_> {
        Nv12 {
            size: self.size,
            luma: &self.luma,
            chroma: &self.chroma,
        }
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn video_keeps_its_aspect_and_colors() {
    let size = [100, 100];
    let stream = VideoId(3);
    let mut scene = Scene::new(size, 1.);
    let video = Draw::Video {
        video: stream,
        rect: [0., 0., 100., 100.],
        space: 0,
    };
    scene.instances = vec![boxed(
        [40., 40., 20., 20.],
        0.,
        Color::rgba(0, 0, 255, 255),
        0,
    )];
    scene.draws = vec![video, Draw::Instances(0..1)];
    let mut pictures = Vec::new();
    for (name, mut screen) in screens(size) {
        // Without a picture, nothing is drawn below the box.
        assert_eq!(scene.draw(&mut *screen).draws, 1);
        assert_eq!(pixel(&screen.read(), 100, [5, 50]), [26, 31, 38, 255]);
        // BT.709 in limited range. The exact red is 62.6, 102.3 and 240.
        for (yuv, rgb) in [
            ([16, 128, 128], [0, 0, 0]),
            ([235, 128, 128], [255, 255, 255]),
            ([63, 102, 240], [255, 0, 0]),
            ([126, 128, 128], [128, 128, 128]),
        ] {
            screen.video(stream, &Plain::new([64, 32], yuv).nv12());
            let counts = screen.draw(&Frame {
                draws: &scene.draws,
                ..scene.unchanged()
            });
            assert_eq!((counts.draws, counts.instances), (2, 0));
            let picture = screen.read();
            // The picture is twice as wide as high, so it covers rows 25 to 75.
            for y in [25, 74] {
                let found = pixel(&picture, 100, [5, y]);
                let near = found.iter().zip(rgb).all(|(a, b)| a.abs_diff(b) <= 1);
                assert!(near, "{name}: {yuv:?} gives {found:?}, not {rgb:?}");
            }
            for y in [24, 75] {
                assert_eq!(pixel(&picture, 100, [5, y]), [26, 31, 38, 255], "{name}");
            }
            assert_eq!(pixel(&picture, 100, [50, 50]), [0, 0, 255, 255], "{name}");
        }
        // Several pictures per frame, and more frames than buffers without reading.
        let mut gradient = Plain::new([128, 64], [0, 128, 128]);
        for step in 0..9u32 {
            for (i, y) in gradient.luma.iter_mut().enumerate() {
                *y = 16 + ((i as u32 % 128 + step * 8) % 200) as u8;
            }
            for (i, c) in gradient.chroma.iter_mut().enumerate() {
                *c = 100 + (i as u32 / 128 + step) as u8;
            }
            screen.video(stream, &gradient.nv12());
            if step % 2 == 0 {
                screen.draw(&Frame {
                    draws: &scene.draws,
                    ..scene.unchanged()
                });
            }
        }
        let picture = screen.read();
        save(&format!("video-{name}"), &picture, size);
        pictures.push(picture);
    }
    for (name, picture) in NAMES.iter().zip(&pictures) {
        assert_close(name, picture, "wgpu", &pictures[0], 1);
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_new_backend_restores_the_picture_after_a_lost_device() {
    let mut engine = engine();
    let mut scene = mixed(&mut engine, 1.);
    let mut screen = WgpuScreen::new(scene.size, false);
    scene.draw(&mut screen);
    let before = screen.read();
    screen.device.destroy();
    screen.device.poll(wgpu::PollType::Poll).ok();
    let lost = scene.with_frame(|frame| screen.try_draw(frame));
    assert!(matches!(lost, Err(WebGpuError::DeviceLost(_))), "{lost:?}");
    engine.upload_again();
    scene.take_glyphs(&mut engine);
    for (name, mut screen) in screens(scene.size) {
        scene.draw(&mut *screen);
        assert_close(name, &screen.read(), "the lost device", &before, 1);
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_frame_with_everything_restores_the_picture_after_an_error() {
    let mut engine = engine();
    let scene = mixed(&mut engine, 1.);
    let bad = [Draw::Instances(0..10_000)];
    let mut screen = WgpuScreen::new(scene.size, false);
    // A frame without the tables cannot be the first one.
    let first = screen.try_draw(&scene.unchanged());
    assert_eq!(first, Err(WebGpuError::IncompleteFrame));
    scene.draw(&mut screen);
    let before = screen.read();
    let frame = Frame {
        draws: &bad,
        ..scene.unchanged()
    };
    assert_eq!(screen.try_draw(&frame), Err(WebGpuError::InvalidFrame));
    let partial = screen.try_draw(&scene.unchanged());
    assert_eq!(partial, Err(WebGpuError::IncompleteFrame));
    scene.draw(&mut screen);
    assert!(screen.read() == before);
    {
        let mut screen = CpuScreen::new(scene.size, Format::Rgba);
        let first = screen.try_draw(&scene.unchanged());
        assert_eq!(first, Err(CpuError::IncompleteFrame));
        scene.draw(&mut screen);
        let before = screen.read();
        let frame = Frame {
            draws: &bad,
            ..scene.unchanged()
        };
        assert_eq!(screen.try_draw(&frame), Err(CpuError::InvalidFrame));
        let partial = screen.try_draw(&scene.unchanged());
        assert_eq!(partial, Err(CpuError::IncompleteFrame));
        scene.draw(&mut screen);
        assert!(screen.read() == before);
    }
    #[cfg(target_os = "macos")]
    {
        let mut screen = MetalScreen::new(scene.size);
        let first = screen.try_draw(&scene.unchanged());
        assert_eq!(first, Err(MetalError::IncompleteFrame));
        scene.draw(&mut screen);
        let before = screen.read();
        let frame = Frame {
            draws: &bad,
            ..scene.unchanged()
        };
        let error = screen.try_draw(&frame);
        assert_eq!(error, Err(MetalError::InvalidFrame));
        let partial = screen.try_draw(&scene.unchanged());
        assert_eq!(partial, Err(MetalError::IncompleteFrame));
        scene.draw(&mut screen);
        assert!(screen.read() == before);
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn ready_does_not_wait() {
    let scene = mixed(&mut engine(), 1.);
    #[cfg(target_os = "macos")]
    {
        let mut screen = MetalScreen::new(scene.size);
        let mut refused = 0;
        for _ in 0..200 {
            if screen.metal.ready(&mut screen.scene) {
                scene.draw(&mut screen);
            } else {
                refused += 1;
            }
        }
        println!("Metal was busy {refused} times of 200");
        screen.metal.wait();
        assert!(screen.metal.ready(&mut screen.scene));
    }
    let mut screen = WgpuScreen::new(scene.size, false);
    let mut refused = 0;
    for _ in 0..200 {
        if screen.gpu.ready(&mut screen.scene) {
            scene.draw(&mut screen);
        } else {
            refused += 1;
        }
    }
    println!("wgpu was busy {refused} times of 200");
    screen.gpu.wait();
    assert!(screen.gpu.ready(&mut screen.scene));
}

/// The same content drawn by 0.2.
struct Old {
    graphics: GraphicsContext,
    painter: Painter,
    fonts: TextSystem,
}
impl Old {
    fn new(fonts: &[&[u8]]) -> Self {
        let graphics = pollster::block_on(GraphicsContext::headless()).unwrap();
        let mut system = TextSystem::new();
        for font in fonts {
            system.load_font(font).unwrap();
        }
        Self {
            painter: Painter::new(&graphics),
            graphics,
            fonts: system,
        }
    }
    fn draw(
        &mut self,
        scene: &Scene,
        shapes: &[ShapeDraw],
        texts: &[(&str, rxui_draw_02::TextStyle, [f32; 2])],
    ) -> Vec<u8> {
        let scale = scene.scale;
        let [width, height] = scene.size;
        let options = FramebufferOptions::new(width, height)
            .format(wgpu::TextureFormat::Rgba8UnormSrgb)
            .usage(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let mut target = self.graphics.create_framebuffer(options).unwrap();
        self.painter.prepare(&target.render_format()).unwrap();
        let texts: Vec<_> = texts
            .iter()
            .map(|(text, style, at)| {
                let mut buffer = TextBuffer::new();
                buffer.set_text(text, style.clone()).unwrap();
                let layout = buffer.layout(&mut self.fonts).unwrap();
                let options = TextRasterOptions::new()
                    .raster_scale(scale)
                    .physical_origin(at.map(|v| v * scale));
                (self.painter.prepare_text(&layout, options).unwrap(), *at)
            })
            .collect();
        let [r, g, b, a] = linear(scene.background).map(f64::from);
        let mut frame = target.begin_frame().unwrap();
        {
            let clear = wgpu::Color { r, g, b, a };
            let mut pass = frame.render_pass().clear_color(clear).begin().unwrap();
            let mut paint = self.painter.begin(&mut pass).unwrap();
            let mut paint = paint.transformed(Transform2D::scale(scale, scale)).unwrap();
            for shape in shapes {
                paint.draw_shape(*shape).unwrap();
            }
            for (text, at) in &texts {
                let draw = TextDraw::new(*at).color([1.; 4]);
                paint.draw_text(text, draw).unwrap();
            }
        }
        frame.finish().unwrap();
        target.read_rgba8().unwrap()
    }
}
fn linear([r, g, b, a]: [f32; 4]) -> [f32; 4] {
    let light = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    [light(r), light(g), light(b), a]
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn boxes_and_shadows_look_as_in_0_2() {
    let mut old = Old::new(&[]);
    for scale in [1., 1.5, 2.] {
        let mut scene = Scene::new([300, 260], scale);
        let mut shapes = Vec::new();
        let fill = [0.2, 0.6, 0.9, 1.];
        let border = [1., 0.8, 0.1, 0.6];
        scene.colors = vec![fill, border, [0., 0., 0., 0.6]];
        for (i, (rect, radii, width)) in [
            ([10., 10., 50., 30.], [0.; 4], 0.),
            ([70.3, 10.6, 40.2, 30.7], [8.; 4], 1.),
            ([10., 60., 60., 30.], [4., 40., 0., 10.], 2.5),
            ([80., 60., 30., 30.], [15.; 4], 0.75),
            ([10., 100., 80., 0.3], [0.; 4], 0.),
            ([100., 100., 9., 9.], [3.; 4], 20.),
        ]
        .into_iter()
        .enumerate()
        {
            let area = Rect::new(rect[0], rect[1], rect[2], rect[3]);
            let [a, b, c, d] = radii;
            let corners = CornerRadii::new(a, b, c, d);
            if i < 4 {
                scene.instances.push(Instance {
                    rect,
                    shape: radii,
                    color: Color::theme(2),
                    border: 3. + i as f32,
                    space_kind: Instance::pack(0, Kind::Shadow),
                    ..Instance::default()
                });
                let blur = 2. * (3. + i as f32);
                let color = linear(scene.colors[2]);
                shapes.push(ShapeDraw::box_shadow(
                    area,
                    corners,
                    BoxShadow::new(color).blur(blur),
                ));
            }
            scene.instances.push(Instance {
                rect,
                shape: radii,
                color: Color::theme(0),
                border_color: Color::theme(1),
                border: width,
                space_kind: Instance::pack(0, Kind::Box),
            });
            let shape = |color| ShapeDraw::rounded_rect_corners(area, corners, color);
            shapes.push(shape(linear(fill)));
            if width > 0. {
                shapes.push(shape(linear(border)).stroke(Stroke::new(width).inside()));
            }
        }
        let mut expected = old.draw(&scene, &shapes, &[]);
        save(&format!("boxes-0.2-{scale}"), &expected, scene.size);
        // 0.2 draws some corner pixels of a square box paler than its edges.
        let [left, top, right, bottom] = [10., 10., 60., 40.].map(|v| (v * scale) as u32);
        for corner in [[left, top], [right - 1, bottom - 1]]
            .into_iter()
            .chain([[right - 1, top], [left, bottom - 1]])
        {
            let start = ((corner[1] * scene.size[0] + corner[0]) * 4) as usize;
            let middle = pixel(&expected, scene.size[0], [left + 9, top + 9]);
            expected[start..start + 4].copy_from_slice(&middle);
        }
        // An Intel GPU blends dark shadows less exactly: up to one of 361 pixels is two steps away.
        let few = if ROUNDING == 0 { 1000 } else { 350 };
        for (name, picture) in scene.render_near(few) {
            save(&format!("boxes-{name}-{scale}"), &picture, scene.size);
            println!("{name} at {scale}: {:?}", difference(&picture, &expected));
            if ROUNDING == 0 {
                assert_close(name, &picture, "0.2", &expected, 2);
                continue;
            }
            // The released 0.2 asks for `fwidth`, which such a GPU may answer once for four pixels.
            // So a few pixels at its round corners are wrong.
            let far = far_pixels(&picture, &expected, 2 + ROUNDING);
            let all = expected.len() / 4;
            assert!(
                far <= all / 1000,
                "{name} and 0.2: {far} of {all} are too far"
            );
        }
    }
}

struct Line(&'static str, f32, u16, bool);

/// Compares lines of text that start `x` logical pixels from the left. At whole physical pixels
/// they must match with this tolerance.
fn compare_text(name: &str, fonts: &[&[u8]], family: &str, lines: &[Line], tolerance: u8) {
    let mut old = Old::new(fonts);
    // At a scale of 1.25, four logical pixels are five physical ones.
    for (scale, x, exact) in [
        (1., 8., true),
        (1.25, 8., true),
        (2., 8., true),
        (1., 8.4, false),
        (1.25, 9., false),
    ] {
        let mut engine = Engine::new();
        for font in fonts {
            engine.load_font(font.to_vec()).unwrap();
        }
        engine.set_family(family);
        let mut scene = Scene::new([700, 480], scale);
        let mut texts = Vec::new();
        let mut y = 4.;
        for &Line(text, size, weight, tabular) in lines {
            let line_height = (size * 1.4).round();
            let style = FontStyle {
                size,
                line_height,
                weight,
                tabular,
                ..FontStyle::default()
            };
            scene.text(&mut engine, text, &style, [x, y]);
            let mut style = rxui_draw_02::TextStyle::new()
                .family(family)
                .font_size(size)
                .weight(weight)
                .line_height(line_height);
            if tabular {
                style = style.feature(*b"tnum", 1);
            }
            texts.push((text, style, [x, y]));
            y += (line_height / 4.).ceil() * 4.;
        }
        scene.take_glyphs(&mut engine);
        let expected = old.draw(&scene, &[], &texts);
        save(&format!("{name}-0.2-{scale}-{x}"), &expected, scene.size);
        for (backend, picture) in scene.render() {
            save(
                &format!("{name}-{backend}-{scale}-{x}"),
                &picture,
                scene.size,
            );
            let found = difference(&picture, &expected);
            println!("{name}, {backend} at {scale}, {x}: {found:?}");
            // An engine does not know where text will be. At a part of a pixel, the glyphs are
            // up to half a pixel from their place in 0.2.
            if exact {
                assert_close(backend, &picture, "0.2", &expected, tolerance);
            }
        }
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn text_looks_as_in_0_2() {
    let lines = [
        Line("The quick brown fox, 0123456789 (AV To)", 11., 400, false),
        Line("Office ffi: 12:30, 1/2 + 3.25 V", 13., 400, false),
        Line("Tabular 1,111.11 and 7,777.77", 14., 400, true),
        Line("Größe “naïve” – 20 €", 18., 400, false),
        Line("مرحبا 12 abc", 20., 400, false),
        Line("Large 42", 40., 400, false),
    ];
    compare_text("text", &[SOURCE_SANS, ARABIC], FAMILY, &lines, 0);
    // The colors of 0.2 are linear in eight bits, and here they are encoded.
    let lines = [
        Line("a \u{1f600} b \u{1f601} c", 24., 400, false),
        Line("\u{1f600}\u{1f601}", 60., 400, false),
    ];
    compare_text("color", &[SOURCE_SANS, COLOR], FAMILY, &lines, 2 + ROUNDING);
    let lines =
        [100, 300, 400, 600, 700, 900].map(|w| Line("مرحبا بالعالم ١٢٣ 123", 22., w, false));
    compare_text("weights", &[ARABIC], "Noto Sans Arabic", &lines, 0);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a native GPU"]
fn metal_scene_rejects_another_queue() {
    let mut a = MetalScreen::new([32, 32]);
    let mut b = Metal::with_device(a.metal.device().clone()).unwrap();
    let scene = Scene::new([32, 32], 1.);
    scene.with_frame(|frame| {
        a.draw(frame);
        assert!(b.draw(&mut a.scene, frame, a.texture.target()).is_err());
        a.draw(frame);
    });
}
