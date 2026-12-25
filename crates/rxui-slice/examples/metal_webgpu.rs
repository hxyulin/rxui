//! Measures the text engine and both backends without a window, on macOS.
//!
//! ```sh
//! cargo run --release -p rxui-slice --example metal_webgpu
//! ```
//!
//! Each line comes from a process of its own, because memory is measured per process. All
//! instructions of the process count, on every thread and in the kernel. As in the measurements
//! of 0.2, each frame waits for the GPU before the next one starts.
//!
//! - `shape`: text to glyphs, with measuring them first as layout does.
//! - `write`: what `draw` takes on top of a frame without changes.
//! - `submit`: `draw` of a frame without changes.
//! - `wait`: until the GPU is done, including the work of the driver on other threads.
//! - `busy`: time per frame without changes while the GPU always has another one to draw.
#![allow(unsafe_code)]

#[cfg(all(target_os = "macos", feature = "wgpu"))]
fn main() {
    measure::main();
}
#[cfg(not(all(target_os = "macos", feature = "wgpu")))]
fn main() {
    println!("this example needs macOS and the feature `wgpu`");
}

#[cfg(all(target_os = "macos", feature = "wgpu"))]
mod measure {
    use rxui_slice::{
        engine::Engine,
        metal::{Metal, OffscreenTexture},
        scene::{Backend, Draw, Frame, Instance, Kind, Nv12, Paint, Space, VideoId, Write},
        text::{Fit, Glyph, TextEngine, TextStyle},
        webgpu::WebGpu,
    };
    use std::time::Instant;

    unsafe extern "C" {
        fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut u64) -> i32;
    }
    /// Instructions so far, and the physical footprint in bytes.
    fn usage() -> (u64, u64) {
        // More than `rusage_info_v6` has.
        let mut words = [0u64; 128];
        // SAFETY: flavor 6 writes one `rusage_info_v6`, which is smaller than `words`.
        let result = unsafe { proc_pid_rusage(std::process::id() as i32, 6, words.as_mut_ptr()) };
        assert_eq!(result, 0, "cannot read the usage of this process");
        (words[31], words[9])
    }

    const WARM: usize = 60;

    enum Gpu {
        Metal(Box<Metal>, OffscreenTexture),
        Wgpu(Box<WebGpu>, wgpu::TextureView),
    }
    impl Gpu {
        fn new(name: &str, size: [u32; 2]) -> Self {
            if name == "Metal" {
                let metal = Metal::new().unwrap();
                let texture = OffscreenTexture::new(&metal, size).unwrap();
                return Self::Metal(Box::new(metal), texture);
            }
            // The same device as in 0.2.
            let instance = wgpu::Instance::default();
            let adapter = pollster::block_on(instance.request_adapter(&Default::default()));
            let descriptor = wgpu::DeviceDescriptor {
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            };
            let (device, queue) =
                pollster::block_on(adapter.unwrap().request_device(&descriptor)).unwrap();
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let gpu = WebGpu::new(&device, &queue);
            Self::Wgpu(Box::new(gpu), texture.create_view(&Default::default()))
        }
        fn draw(&mut self, frame: &Frame<'_>) {
            match self {
                Self::Metal(gpu, texture) => drop(gpu.draw(frame, texture.target()).unwrap()),
                Self::Wgpu(gpu, view) => drop(gpu.draw(frame, view).unwrap()),
            }
        }
        fn set_video(&mut self, picture: &Nv12<'_>) {
            match self {
                Self::Metal(gpu, _) => gpu.set_video(VideoId(1), picture).unwrap(),
                Self::Wgpu(gpu, _) => gpu.set_video(VideoId(1), picture).unwrap(),
            }
        }
        fn ready(&mut self) -> bool {
            match self {
                Self::Metal(gpu, _) => gpu.ready(),
                Self::Wgpu(gpu, _) => gpu.ready(),
            }
        }
        fn wait(&mut self) {
            match self {
                Self::Metal(gpu, _) => gpu.wait(),
                Self::Wgpu(gpu, _) => gpu.wait(),
            }
        }
    }

    struct Content {
        size: [u32; 2],
        instances: Vec<Instance>,
        spaces: Vec<Space>,
        draws: Vec<Draw>,
    }
    impl Content {
        fn new(size: [u32; 2]) -> Self {
            let everywhere = Space {
                offset: [0.; 2],
                scale: 1.,
                opacity: 1.,
                clip: [0., 0., size[0] as f32, size[1] as f32],
            };
            Self {
                size,
                instances: Vec::new(),
                spaces: vec![everywhere],
                draws: Vec::new(),
            }
        }
        /// A frame without changes.
        fn frame<'a>(&'a self, engine: &Engine) -> Frame<'a> {
            Frame {
                size: self.size,
                scale_factor: 1.,
                background: [0.1, 0.1, 0.12, 1.],
                instances: self.instances.len() as u32,
                writes: &[],
                data: &[],
                spaces: None,
                colors: None,
                glyph_texture_size: engine.texture_size(),
                glyphs: &[],
                draws: &self.draws,
            }
        }
        /// Sends everything.
        fn first(&self, engine: &mut Engine, gpu: &mut Gpu) {
            let count = self.instances.len() as u32;
            let glyphs = engine.take_uploads();
            gpu.draw(&Frame {
                writes: &[Write {
                    at: 0,
                    data: 0..count,
                }],
                data: &self.instances,
                spaces: Some(&self.spaces),
                colors: Some(&[[1.; 4]]),
                glyphs: &glyphs,
                ..self.frame(engine)
            });
            gpu.wait();
        }
    }

    fn style(size: f32, weight: u16) -> TextStyle {
        TextStyle {
            size,
            line_height: (size * 1.3).round(),
            weight,
            tabular: false,
        }
    }
    fn glyph(glyph: &Glyph, [x, y]: [f32; 2]) -> Instance {
        let [left, top, w, h] = glyph.rect;
        Instance {
            rect: [x + left, y + top, w, h],
            shape: glyph.texels,
            color: Paint::theme(0),
            space_kind: Instance::pack(0, glyph.kind),
            ..Instance::default()
        }
    }
    /// Six characters that differ in each frame.
    fn value(frame: usize, label: usize) -> String {
        let n = 10_000 + (frame * 401 + label * 7919) % 90_000;
        format!("{}.{:02}", n / 100, n % 100)
    }
    /// Twenty labels in a row. Rows beyond the window start at its top again, so that the GPU
    /// draws all labels.
    fn place(label: usize) -> [f32; 2] {
        let row = label / 20 % 26;
        [(label % 20 * 54 + 10) as f32, (row * 19 + 10) as f32]
    }
    fn engine() -> Engine {
        let mut engine = Engine::new();
        let font = std::fs::read("/System/Library/Fonts/SFNS.ttf").unwrap();
        engine.load_font(font).unwrap();
        engine.set_family("System Font");
        engine
    }

    /// Sums of instructions and time per part of a frame.
    #[derive(Default)]
    struct Parts {
        instructions: [u64; 3],
        seconds: [f64; 3],
    }
    struct Clock(u64, Instant);
    impl Clock {
        fn start() -> Self {
            Self(usage().0, Instant::now())
        }
        fn end(self, parts: &mut Parts, part: usize) {
            parts.seconds[part] += self.1.elapsed().as_secs_f64();
            parts.instructions[part] += usage().0 - self.0;
        }
    }

    fn labels(gpu: &mut Gpu, count: usize, changed: usize, frames: usize) -> (Parts, f64) {
        let mut engine = engine();
        let mut content = Content::new([1100, 520]);
        let style = style(14., 400);
        let mut out = Vec::new();
        for label in 0..count {
            out.clear();
            engine.glyphs(&value(0, label), &style, Fit::Line, 1., &mut out);
            assert_eq!(out.len(), 6, "each label has six glyphs");
            let at = place(label);
            content.instances.extend(out.iter().map(|g| glyph(g, at)));
        }
        content.draws = vec![Draw::Instances(0..count as u32 * 6)];
        content.first(&mut engine, gpu);
        let mut data = Vec::new();
        let mut writes = Vec::new();
        let parts = run(gpu, frames, |gpu, frame, parts| {
            let texts: Vec<_> = (0..changed)
                .map(|i| (i + frame * changed) % count)
                .map(|label| (label, value(frame, label)))
                .collect();
            let clock = Clock::start();
            data.clear();
            writes.clear();
            for (label, text) in &texts {
                out.clear();
                engine.measure(text, &style, Fit::Line);
                engine.glyphs(text, &style, Fit::Line, 1., &mut out);
                let start = data.len() as u32;
                let at = place(*label);
                data.extend(out.iter().map(|g| glyph(g, at)));
                writes.push(Write {
                    at: *label as u32 * 6,
                    data: start..data.len() as u32,
                });
            }
            let glyphs = engine.take_uploads();
            if changed > 0 {
                clock.end(parts, 0);
            }
            assert_eq!(engine.generation(), 0);
            let clock = Clock::start();
            gpu.draw(&Frame {
                writes: &writes,
                data: &data,
                glyphs: &glyphs,
                ..content.frame(&engine)
            });
            clock.end(parts, 1);
        });
        (parts, busy(gpu, &content.frame(&engine)))
    }

    /// Eight panels with a shadow, a bar of 13 cells and six numbers: 304 instances.
    fn hud(engine: &mut Engine) -> Content {
        let mut content = Content::new([1920, 1080]);
        let mut out = Vec::new();
        for panel in 0..8 {
            let x = 40. + (panel % 4) as f32 * 460.;
            let y = if panel < 4 { 30. } else { 900. };
            let boxed = |[left, top, w, h]: [f32; 4], radius, color, kind, border| Instance {
                rect: [x + left, y + top, w, h],
                shape: [radius; 4],
                color,
                border_color: Paint::rgba(128, 153, 182, 90),
                border,
                space_kind: Instance::pack(0, kind),
            };
            let instances = &mut content.instances;
            let shadow = Paint::rgba(0, 0, 0, 120);
            instances.push(boxed([0., 3., 400., 120.], 8., shadow, Kind::Shadow, 4.));
            let panel_color = Paint::rgba(14, 22, 34, 231);
            instances.push(boxed(
                [0., 0., 400., 120.],
                8.,
                panel_color,
                Kind::Box,
                0.75,
            ));
            for i in 0..13 {
                let color = Paint::rgba(91, 160, 255, if i < 8 { 255 } else { 60 });
                let rect = [10. + i as f32 * 29., 42., 26., 12.];
                instances.push(boxed(rect, 1., color, Kind::Box, 0.));
            }
            for i in 0..5 {
                let rect = [10. + i as f32 * 72., 66., 66., 30.];
                instances.push(boxed(rect, 4., Paint::rgba(34, 46, 60, 255), Kind::Box, 0.));
            }
            let mut text = |text: &str, size, at: [f32; 2]| {
                out.clear();
                engine.glyphs(text, &style(size, 600), Fit::Line, 1., &mut out);
                (content.instances).extend(out.iter().map(|g| glyph(g, [x + at[0], y + at[1]])));
            };
            text(&format!("HP {panel}"), 22., [10., 8.]);
            for i in 0..5 {
                text(&(400 + i).to_string(), 19., [17. + i as f32 * 72., 71.]);
            }
        }
        assert_eq!(content.instances.len(), 304);
        content
    }
    fn video(gpu: &mut Gpu, upload: bool, frames: usize) -> (Parts, f64) {
        let mut engine = engine();
        let mut content = hud(&mut engine);
        content.draws = vec![
            Draw::Video {
                video: VideoId(1),
                rect: [0., 0., 1920., 1080.],
                space: 0,
            },
            Draw::Instances(0..content.instances.len() as u32),
        ];
        let (luma, chroma) = (vec![120; 1920 * 1080], vec![128; 1920 * 540]);
        let picture = Nv12 {
            size: [1920, 1080],
            luma: &luma,
            chroma: &chroma,
        };
        gpu.set_video(&picture);
        content.first(&mut engine, gpu);
        let parts = run(gpu, frames, |gpu, _, parts| {
            if upload {
                let clock = Clock::start();
                gpu.set_video(&picture);
                clock.end(parts, 0);
            }
            let clock = Clock::start();
            gpu.draw(&content.frame(&engine));
            clock.end(parts, 1);
        });
        (parts, busy(gpu, &content.frame(&engine)))
    }
    fn run(
        gpu: &mut Gpu,
        frames: usize,
        mut frame: impl FnMut(&mut Gpu, usize, &mut Parts),
    ) -> Parts {
        let mut parts = Parts::default();
        for index in 0..WARM + frames {
            if index == WARM {
                parts = Parts::default();
            }
            frame(gpu, index, &mut parts);
            let clock = Clock::start();
            gpu.wait();
            clock.end(&mut parts, 2);
        }
        parts
    }
    /// Seconds per frame while the GPU always has another one to draw. Waiting for each frame
    /// would let its clock slow down.
    fn busy(gpu: &mut Gpu, frame: &Frame<'_>) -> f64 {
        const FRAMES: u32 = 2000;
        let mut start = Instant::now();
        for index in 0..FRAMES * 3 / 2 {
            if index == FRAMES / 2 {
                start = Instant::now();
            }
            while !gpu.ready() {
                std::hint::spin_loop();
            }
            gpu.draw(frame);
        }
        gpu.wait();
        start.elapsed().as_secs_f64() / f64::from(FRAMES)
    }

    const CASES: [&str; 9] = [
        "400 labels, none change",
        "400 labels, one changes",
        "400 labels, all change",
        "25600 labels, none change",
        "25600 labels, one changes",
        "25600 labels, all change",
        "HUD over video, no upload",
        "HUD over video, upload",
        "no frame",
    ];
    fn case(index: usize, backend: &str) {
        let size = if index < 6 { [1100, 520] } else { [1920, 1080] };
        let start = Instant::now();
        let mut gpu = Gpu::new(backend, size);
        match &mut gpu {
            Gpu::Metal(gpu, texture) => {
                use objc2_metal::MTLTexture;
                let format = texture.target().texture.pixelFormat();
                gpu.prepare(format).unwrap();
            }
            Gpu::Wgpu(gpu, _) => gpu.prepare(wgpu::TextureFormat::Rgba8UnormSrgb).unwrap(),
        }
        let created = start.elapsed().as_secs_f64();
        let frames = if index == 5 { 100 } else { 500 };
        let (parts, busy) = match index {
            0 => labels(&mut gpu, 400, 0, frames),
            1 => labels(&mut gpu, 400, 1, frames),
            2 => labels(&mut gpu, 400, 400, frames),
            3 => labels(&mut gpu, 25_600, 0, frames),
            4 => labels(&mut gpu, 25_600, 1, frames),
            5 => labels(&mut gpu, 25_600, 25_600, frames),
            6 => video(&mut gpu, false, frames),
            7 => video(&mut gpu, true, frames),
            _ => (Parts::default(), created),
        };
        let frames = frames as f64;
        let numbers = (parts
            .instructions
            .map(|v| v as f64 / frames / 1e6)
            .into_iter())
        .chain(parts.seconds.map(|v| v / frames * 1e6))
        .chain([busy * 1e6, usage().1 as f64 / 1e6]);
        println!(
            "{}",
            numbers.map(|v| v.to_string()).collect::<Vec<_>>().join(" ")
        );
    }
    fn child(index: usize, backend: &str) -> [f64; 8] {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([&*index.to_string(), backend])
            .stderr(std::process::Stdio::inherit())
            .output()
            .unwrap();
        assert!(output.status.success(), "{} failed", CASES[index]);
        let text = String::from_utf8(output.stdout).unwrap();
        let numbers: Vec<f64> = text
            .split_whitespace()
            .map(|v| v.parse().unwrap())
            .collect();
        numbers.try_into().unwrap()
    }

    pub fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if let [index, backend] = &*args {
            return case(index.parse().unwrap(), backend);
        }
        println!(
            "millions of instructions and microseconds of the calling thread per frame, \
             \
             microseconds per frame of a busy GPU without changes, MB of the process\n\
             {:26} {:6} {:>7} {:>7} {:>7} {:>7} {:>7} | {:>6} {:>6} | {:>6} {:>6}",
            "", "", "shape", "write", "submit", "wait", "total", "shape", "draw", "busy", "memory"
        );
        for (index, name) in CASES.iter().enumerate() {
            for backend in ["Metal", "wgpu"] {
                let [first, draw, wait, first_us, draw_us, _, gpu, memory] = child(index, backend);
                if *name == "no frame" {
                    println!("{name:26} {backend:6} {gpu:.0} us to create, {memory:.0} MB");
                    continue;
                }
                // The same scene without changes, from a process of its own.
                let submit = match index {
                    0..=5 if index % 3 > 0 => child(index / 3 * 3, backend)[1],
                    7 => child(6, backend)[1],
                    _ => draw,
                };
                println!(
                    "{name:26} {backend:6} {first:7.3} {:7.3} {submit:7.3} {wait:7.3} {:7.3} \
                     | {first_us:6.0} {draw_us:6.0} | {gpu:6.0} {memory:6.0}",
                    draw - submit,
                    first + draw + wait,
                );
            }
        }
        println!("With the upload, `shape` is the upload of the video.");
    }
}
