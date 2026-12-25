//! The layers of a window without a window: `CARenderer` draws them into a texture.
#![allow(unsafe_code)]
use super::{
    Importer,
    stage::Stage,
    surface::{Surface, srgb},
};
use crate::{
    Entity, FrameCounts, Movable, Rendering, Ui, Value, View, Window,
    cpu::CpuError,
    engine::Engine,
    host::{
        Contents, GraphicsError, Renderer, VideoError, WindowCanvas,
        surfaces::Surfaces,
        video::{Follower, Picture, Spot, VideoStream, VideoWriter},
    },
    metal::{Metal, OffscreenTexture},
    scene::{Color, VideoId},
};
use objc2::{
    rc::{Retained, autoreleasepool},
    runtime::AnyObject,
};
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
    CVPixelBufferGetIOSurface, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferPool, CVPixelBufferUnlockBaseAddress, kCVImageBufferTransferFunction_ITU_R_709_2,
    kCVImageBufferTransferFunctionKey, kCVPixelBufferHeightKey,
    kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey,
};
use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};
use objc2_metal::{
    MTLCommandBuffer, MTLCommandQueue, MTLDevice, MTLOrigin, MTLPixelFormat, MTLRegion, MTLSize,
    MTLStorageMode, MTLTexture, MTLTextureDescriptor, MTLTextureUsage,
};
use objc2_quartz_core::{
    CALayer, CARenderer, CATransaction, kCARendererColorSpace, kCARendererMetalCommandQueue,
};
use std::{
    collections::HashSet,
    ptr::NonNull,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

const FONT: &[u8] = include_bytes!("../../../../rxui-draw/tests/fonts/SourceSans3-Regular.otf");
const SCALE: f32 = 2.;
const SIZE: [u32; 2] = [640, 360];

/// Draws layers as the window server does. Gives blue, green, red and alpha.
fn render(layer: &CALayer, size: [u32; 2]) -> Vec<[u8; 4]> {
    let device = Metal::new().unwrap().device().clone();
    let queue = device.newCommandQueue().unwrap();
    let [width, height] = size.map(|v| v as usize);
    // SAFETY: The tests use small sizes.
    let descriptor = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            MTLPixelFormat::BGRA8Unorm,
            width,
            height,
            false,
        )
    };
    descriptor.setStorageMode(MTLStorageMode::Shared);
    descriptor.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
    let texture = device.newTextureWithDescriptor(&descriptor).unwrap();
    let space = srgb().unwrap();
    let values: [&AnyObject; 2] = [(*space).as_ref(), (*queue).as_ref()];
    let points = |v: u32| f64::from(v) / f64::from(SCALE);
    let bounds = NSRect::new(
        NSPoint::new(0., 0.),
        NSSize::new(points(size[0]), points(size[1])),
    );
    // The texture has one unit per pixel.
    let holder = CALayer::new();
    holder.setFrame(NSRect::new(
        NSPoint::new(0., 0.),
        NSSize::new(width as f64, height as f64),
    ));
    holder.setSublayerTransform(objc2_quartz_core::CATransform3D {
        m11: f64::from(SCALE),
        m22: f64::from(SCALE),
        m33: 1.,
        m44: 1.,
        m12: 0.,
        m13: 0.,
        m14: 0.,
        m21: 0.,
        m23: 0.,
        m24: 0.,
        m31: 0.,
        m32: 0.,
        m34: 0.,
        m41: 0.,
        m42: 0.,
        m43: 0.,
    });
    holder.setAnchorPoint(NSPoint::new(0., 0.));
    holder.setPosition(NSPoint::new(0., 0.));
    layer.setAnchorPoint(NSPoint::new(0., 0.));
    layer.setPosition(NSPoint::new(0., 0.));
    assert_eq!(layer.bounds().size, bounds.size);
    holder.addSublayer(layer);
    let mut pixels = vec![[0u8; 4]; width * height];
    autoreleasepool(|_| {
        // SAFETY: The keys have values of the documented types. The texture outlives the
        // renderer, and the time stamp may be null.
        unsafe {
            let keys: [&NSString; 2] = [kCARendererColorSpace, kCARendererMetalCommandQueue];
            let options = NSDictionary::from_slices(&keys, &values);
            let options = Retained::cast_unchecked::<NSDictionary>(options);
            let renderer = CARenderer::rendererWithMTLTexture_options(&texture, Some(&options));
            renderer.setLayer(Some(&holder));
            renderer.setBounds(holder.bounds());
            CATransaction::flush();
            renderer.beginFrameAtTime_timeStamp(super::now(), std::ptr::null_mut());
            renderer.addUpdateRect(holder.bounds());
            renderer.render();
            renderer.endFrame();
        }
        let commands = queue.commandBuffer().unwrap();
        commands.commit();
        commands.waitUntilCompleted();
        // SAFETY: The slice has all rows of the texture, and the GPU has finished.
        unsafe {
            texture.getBytes_bytesPerRow_fromRegion_mipmapLevel(
                NonNull::from(pixels.as_mut_slice()).cast(),
                width * 4,
                MTLRegion {
                    origin: MTLOrigin { x: 0, y: 0, z: 0 },
                    size: MTLSize {
                        width,
                        height,
                        depth: 1,
                    },
                },
                0,
            );
        }
    });
    layer.removeFromSuperlayer();
    // The first row of the texture is the bottom of the layer.
    pixels.chunks(width).rev().flatten().copied().collect()
}
fn stage_of(size: [u32; 2]) -> Stage {
    let stage = Stage::new();
    set_size(&stage, size);
    stage
}
fn set_size(stage: &Stage, size: [u32; 2]) {
    let [width, height] = size.map(|v| f64::from(v) / f64::from(SCALE));
    let bounds = NSRect::new(NSPoint::new(0., 0.), NSSize::new(width, height));
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    stage.root.setBounds(bounds);
    CATransaction::commit();
}

/// Panels that cover all, a part and nothing of what is below.
struct Hud {
    text: Value<String>,
    width: Value<f32>,
}
impl Hud {
    fn new() -> Self {
        Self {
            text: Value::new("HP 100".into()),
            width: Value::new(40.),
        }
    }
}
impl View for Hud {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.row().padding(10.).gap(20.).show(|ui| {
            for alpha in [255, 231, 128] {
                ui.column()
                    .width(80.)
                    .height(80.)
                    .padding(8.)
                    .gap(6.)
                    .radius(8.)
                    .border(0.75)
                    .border_color(Color::rgba(128, 153, 182, 90))
                    .background(Color::rgba(14, 22, 34, alpha))
                    .shadow(crate::Shadow::new(Color::rgba(0, 0, 0, 120)).blur(8.))
                    .show(|ui| {
                        ui.label(&self.text).color(Color::rgba(255, 255, 255, 255));
                        ui.block()
                            .width(&self.width)
                            .height(12.)
                            .radius(1.)
                            .background(Color::rgba(91, 160, 255, 255));
                    });
            }
        });
    }
}
fn engine() -> Engine {
    let mut engine = Engine::new();
    engine.load_font(FONT.to_vec()).unwrap();
    engine
}
/// Grays from dark to bright from left to right, with some color from top to bottom.
fn picture(size: [u32; 2]) -> Picture {
    let [width, height] = size.map(|v| v as usize);
    let luma = (0..width * height).map(|i| (30 + i % width * 190 / width) as u8);
    let chroma = (0..width * height / 2).map(|i| {
        let y = i / width;
        let part = (y * 2 * 60 / height) as u8;
        if i % 2 == 0 { 98 + part } else { 158 - part }
    });
    Picture {
        size,
        luma: luma.collect(),
        chroma: chroma.collect(),
    }
}

/// One window on the CPU backend, as the host has it.
struct Cpu {
    renderer: Renderer,
    window: Window,
    canvas: WindowCanvas,
    surfaces: Surfaces,
    stage: Stage,
}
impl Cpu {
    fn new<V: View>(view: &Entity<V>, stream: Option<VideoStream>) -> Self {
        Self {
            renderer: Renderer::new(engine(), Rendering::Cpu).unwrap(),
            window: window(view),
            canvas: WindowCanvas::with_video(stream.map(Rc::new)),
            surfaces: Surfaces::default(),
            stage: stage_of(SIZE),
        }
    }
    /// Draws into a surface. Returns it if it has something new.
    fn draw(&mut self, size: [u32; 2]) -> Result<Option<Arc<Surface>>, GraphicsError> {
        let at = self
            .surfaces
            .take(size, Surface::bgra)
            .unwrap()
            .expect("one is free");
        let (renderer, canvas) = (&mut self.renderer, &mut self.canvas);
        let window = &mut self.window;
        let drawn: Option<FrameCounts> = (self.surfaces).draw(at, |target| {
            renderer.draw(canvas, window, size, SCALE, target)
        })?;
        Ok((drawn.is_some() && !self.canvas.damage().is_empty()).then(|| self.surfaces.share(at)))
    }
    fn show(&mut self) {
        let content = self.draw(SIZE).unwrap();
        let follower = self.canvas.follower.as_mut();
        let spot = follower.as_ref().map(|f| f.spot());
        let video = follower.and_then(Follower::take);
        self.stage
            .show(content, spot, video.map(|(surface, _)| surface), SCALE);
    }
}
fn window<V: View>(view: &Entity<V>) -> Window {
    let mut window = Window::new(view, SIZE.map(|v| v as f32 / SCALE), SCALE);
    window.set_background(Color::rgb(26, 51, 77));
    window
}
/// The same on the Metal backend, as blue, green, red and alpha.
fn metal(view: &Entity<Hud>, video: Option<Picture>) -> Vec<[u8; 4]> {
    let mut renderer = Renderer::new(engine(), Rendering::Gpu).unwrap();
    let (stream, writer) = VideoStream::new(VideoId(1), || ());
    let has_video = video.is_some();
    video.map(|picture| writer.send(picture));
    let mut canvas = WindowCanvas::new(has_video.then(|| Rc::new(stream)));
    let texture = OffscreenTexture::new(renderer.metal().unwrap(), SIZE).unwrap();
    renderer
        .draw(
            &mut canvas,
            &mut window(view),
            SIZE,
            SCALE,
            texture.target(),
        )
        .unwrap();
    let pixels = texture.read(renderer.metal().unwrap());
    let (pixels, _) = pixels.as_chunks::<4>();
    pixels.iter().map(|&[r, g, b, a]| [b, g, r, a]).collect()
}
/// The most and the mean difference of the colors of some pixels, in steps of 255.
fn difference(pairs: impl Iterator<Item = ([u8; 4], [u8; 4])>) -> (u8, f64) {
    let (mut most, mut sum, mut count) = (0, 0., 0.);
    for (a, b) in pairs {
        for i in 0..3 {
            most = most.max(a[i].abs_diff(b[i]));
            sum += f64::from(a[i].abs_diff(b[i]));
            count += 1.;
        }
    }
    (most, sum / count)
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn content_in_a_layer_has_the_colors_of_metal() {
    let view = Entity::new(Hud::new());
    let mut cpu = Cpu::new(&view, None);
    cpu.show();
    let shown = render(&cpu.stage.root, SIZE);
    let (most, _) = difference(shown.iter().copied().zip(metal(&view, None)));
    println!("most {most}");
    assert!(most <= 2, "{most}");
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_video_layer_looks_as_a_metal_frame() {
    // Two pixels of the screen for each one of the picture, and the size of the screen.
    for size in [SIZE, SIZE.map(|v| v / 2)] {
        let view = Entity::new(Hud::new());
        let (stream, writer): (_, VideoWriter) =
            VideoStream::for_layers(VideoId(1), Box::new(Surface::nv12), Importer::Layer, || ());
        let mut cpu = Cpu::new(&view, Some(stream));
        writer.send(picture(size));
        cpu.show();
        let shown = render(&cpu.stage.root, SIZE);
        let right = metal(&view, Some(picture(size)));
        // The alpha of the content without a video tells what is where.
        let content = cpu.stage.content_pixels();
        let all = || {
            shown
                .iter()
                .copied()
                .zip(right.iter().copied())
                .zip(&content)
        };
        let part = |is_part: fn(u8) -> bool| {
            difference(all().filter(|(_, c)| is_part(c[3])).map(|(pair, _)| pair))
        };
        let (video, opaque) = (part(|a| a == 0), part(|a| a == 255));
        let between = part(|a| a != 0 && a != 255);
        println!("{size:?}: video {video:?}, opaque {opaque:?}, between {between:?}");
        for x in [120, 320, 520] {
            // The free part of each panel.
            let at = 150 * SIZE[0] as usize + x - 40;
            println!("  {:?} is {:?} with metal", shown[at], right[at]);
        }
        assert!(video.0 <= 3 && opaque.0 <= 2 && between.0 <= 30 && between.1 < 12.);
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_picture_and_a_value_can_change_alone() {
    let hud = Hud::new();
    let text = hud.text.clone();
    let view = Entity::new(hud);
    let (stream, writer) =
        VideoStream::for_layers(VideoId(1), Box::new(Surface::nv12), Importer::Layer, || ());
    let mut cpu = Cpu::new(&view, Some(stream));
    let gray = |luma| {
        let mut picture = picture(SIZE);
        picture.luma.fill(luma);
        picture.chroma.fill(128);
        picture
    };
    let compare = |cpu: &Cpu, luma: u8| {
        let shown = render(&cpu.stage.root, SIZE);
        let right = metal(&view, Some(gray(luma)));
        let (most, mean) = difference(shown.into_iter().zip(right));
        assert!(most <= 30 && mean < 3., "{most} {mean}");
    };
    writer.send(gray(60));
    cpu.show();
    compare(&cpu, 60);
    for index in 0..4 {
        // Only a picture, as the host does it without a surface for the content.
        let luma = 90 + index * 30;
        writer.send(gray(luma));
        let (surface, _) = cpu.canvas.follower.as_mut().unwrap().take().unwrap();
        cpu.stage.show(None, Some(Spot::Fill), Some(surface), SCALE);
        compare(&cpu, luma);
        text.set(format!("HP {index}"));
        cpu.show();
        compare(&cpu, luma);
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn content_stays_at_the_top_left_while_the_window_changes() {
    for is_flipped in [false, true] {
        let view = Entity::new(Hud::new());
        let (stream, writer) =
            VideoStream::for_layers(VideoId(1), Box::new(Surface::nv12), Importer::Layer, || ());
        let mut cpu = Cpu::new(&view, Some(stream));
        writer.send(picture(SIZE));
        cpu.stage.root.setGeometryFlipped(is_flipped);
        cpu.show();
        let before = render(&cpu.stage.root, SIZE);
        // The window is larger, and its content still has the old size.
        let larger = [SIZE[0] + 100, SIZE[1] + 60];
        set_size(&cpu.stage, larger);
        let after = render(&cpu.stage.root, larger);
        let rows = after
            .chunks(larger[0] as usize)
            .map(|row| &row[..SIZE[0] as usize]);
        let same = rows
            .zip(before.chunks(SIZE[0] as usize))
            .all(|(a, b)| a == b);
        assert!(same, "flipped: {is_flipped}");
        assert_eq!(after[SIZE[0] as usize], [0; 4]);
    }
}

#[test]
fn each_surface_shows_the_newest_frame() {
    let hud = Hud::new();
    let (text, width) = (hud.text.clone(), hud.width.clone());
    let view = Entity::new(hud);
    let mut cpu = Cpu::new(&view, None);
    let mut shown: Vec<Arc<Surface>> = Vec::new();
    let mut unchanged = 0;
    for index in 0..120u32 {
        match index % 5 {
            0 => text.set(format!("HP {index}")),
            1 => width.set((index % 60) as f32),
            // Changes nothing that anyone sees.
            2 => width.set(width.get() + 0.0001),
            3 => cpu
                .window
                .set_background(Color::rgb(26, 51, (index % 7 * 36) as u8)),
            _ => {}
        }
        // The window server can keep one or two frames.
        shown.truncate(1 + (index / 7 % 2) as usize);
        if index % 23 == 22 {
            let at = cpu.surfaces.take(SIZE, Surface::bgra).unwrap().unwrap();
            let broken: Result<Option<()>, _> = cpu.surfaces.draw(at, |target| {
                target.pixels.fill(77);
                Err(CpuError::InvalidFrame.into())
            });
            // The second time, this also creates a new backend.
            (cpu.renderer.recover(broken.unwrap_err(), [&mut cpu.canvas])).unwrap();
        }
        let size = if index / 40 == 1 { [600, 300] } else { SIZE };
        let Some(surface) = cpu.draw(size).unwrap() else {
            unchanged += 1;
            continue;
        };
        let mut other = Cpu::new(&view, None);
        let [r, g, b, _] = cpu.canvas.background().map(|v| (v * 255.).round() as u8);
        other.window.set_background(Color::rgb(r, g, b));
        let right = other.draw(size).unwrap().unwrap();
        assert!(surface.pixels() == right.pixels(), "frame {index}");
        shown.insert(0, surface);
        if index == 60 {
            cpu.surfaces.free_unused();
        }
    }
    assert!((20..60).contains(&unchanged), "{unchanged}");
}

#[test]
fn a_window_without_a_free_surface_waits() {
    let mut surfaces = Surfaces::default();
    let mut shown = Vec::new();
    for _ in 0..3 {
        let at = surfaces.take([64, 32], Surface::bgra).unwrap().unwrap();
        shown.push(surfaces.share(at));
    }
    assert_eq!(surfaces.take([64, 32], Surface::bgra), Ok(None));
    shown.remove(1);
    assert_eq!(surfaces.take([64, 32], Surface::bgra), Ok(Some(1)));
    // Surfaces of another size do not count.
    assert_eq!(surfaces.take([32, 32], Surface::bgra), Ok(Some(0)));
    surfaces.free_unused();
    assert_eq!(surfaces.take([32, 32], Surface::bgra), Ok(Some(0)));
}

/// Buffers in the memory of others, as VideoToolbox uses them.
struct Decoder(CFRetained<CVPixelBufferPool>);
impl Decoder {
    fn new(size: [u32; 2], format: &[u8; 4]) -> Self {
        let number = |v| CFNumber::new_i64(i64::from(v));
        let (width, height) = (number(size[0]), number(size[1]));
        let format = number(u32::from_be_bytes(*format));
        let surface = CFDictionary::<CFString, CFType>::empty();
        let mut pool = std::ptr::null_mut();
        // SAFETY: The keys have values of the documented types. The call writes one pointer, which
        // this function then owns.
        unsafe {
            let attributes = CFDictionary::<CFString, CFType>::from_slices(
                &[
                    kCVPixelBufferWidthKey,
                    kCVPixelBufferHeightKey,
                    kCVPixelBufferPixelFormatTypeKey,
                    kCVPixelBufferIOSurfacePropertiesKey,
                ],
                &[
                    width.as_ref(),
                    height.as_ref(),
                    format.as_ref(),
                    surface.as_ref(),
                ],
            );
            let attributes = Some(attributes.as_opaque());
            CVPixelBufferPool::create(None, None, attributes, NonNull::from(&mut pool));
            Self(CFRetained::from_raw(NonNull::new(pool).unwrap()))
        }
    }
    fn buffer(&self) -> CFRetained<CVPixelBuffer> {
        let mut buffer = std::ptr::null_mut();
        // SAFETY: As in `new`.
        unsafe {
            CVPixelBufferPool::create_pixel_buffer(None, &self.0, NonNull::from(&mut buffer));
            CFRetained::from_raw(NonNull::new(buffer).unwrap())
        }
    }
    /// Writes a picture as the hardware would do it.
    fn decode(&self, picture: &Picture) -> CFRetained<CVPixelBuffer> {
        let buffer = self.buffer();
        let width = picture.size[0] as usize;
        // SAFETY: The memory has all rows of both planes, and stays at its place while it is
        // locked. Nobody else uses it, because the pool gives out only free buffers.
        unsafe {
            CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags(0));
            for (plane, from) in [&picture.luma, &picture.chroma].into_iter().enumerate() {
                let to = CVPixelBufferGetBaseAddressOfPlane(&buffer, plane).cast::<u8>();
                let stride = CVPixelBufferGetBytesPerRowOfPlane(&buffer, plane);
                for (y, row) in from.chunks_exact(width).enumerate() {
                    std::ptr::copy_nonoverlapping(row.as_ptr(), to.add(y * stride), width);
                }
            }
            CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0));
        }
        buffer
    }
}
fn surface_id(buffer: &CVPixelBuffer) -> u32 {
    CVPixelBufferGetIOSurface(Some(buffer)).unwrap().id()
}
/// Counts how often it was dropped.
struct Counted(Arc<AtomicU32>);
impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
fn a_decoder_gets_its_buffers_back_and_nobody_copies() {
    let (stream, writer) = VideoStream::for_layers(
        VideoId(1),
        Box::new(|_| panic!("a copy")),
        Importer::Layer,
        || (),
    );
    let mut follower = Follower::new(Rc::new(stream));
    let mut stage = stage_of(SIZE);
    let decoder = Decoder::new([64, 32], b"420v");
    let returned = Arc::new(AtomicU32::new(0));
    let count = || returned.load(Ordering::Relaxed);
    let mut all = HashSet::new();
    let mut send = || {
        let pixels = decoder.buffer();
        all.insert(surface_id(&pixels));
        let buffer = writer.import(&pixels).unwrap();
        writer.show(&buffer, Counted(returned.clone())).unwrap();
        pixels
    };
    // A picture that nobody has seen returns at once.
    drop([send(), send(), send()]);
    assert_eq!(count(), 2);
    for index in 0..100 {
        let pixels = send();
        let (image, arrival) = follower.take().unwrap();
        assert_eq!(arrival.skipped, if index == 0 { 3 } else { 0 });
        // The layer has the very memory of the decoder.
        let wanted = CVPixelBufferGetIOSurface(Some(&pixels)).unwrap();
        assert!(std::ptr::eq(image.contents(), (*wanted).as_ref()));
        stage.show(None, Some(Spot::Fill), Some(image), SCALE);
        // One is on the screen.
        assert_eq!(count(), 3 + index);
    }
    // A window that closes gives everything back.
    drop((stage, follower));
    assert_eq!(count(), 103);
    println!("{} buffers for 103 pictures", all.len());
    assert!(all.len() <= 6, "{}", all.len());
}

#[test]
fn a_picture_that_cannot_be_shown_is_refused() {
    let buffer = |size, format| Decoder::new(size, format).buffer();
    let layer = |b: &CVPixelBuffer| Importer::Layer.import(b).map(drop);
    let metal = |b: &CVPixelBuffer| Importer::Metal.import(b).map(drop);
    let good = buffer([64, 32], b"420v");
    assert_eq!((layer(&good), metal(&good)), (Ok(()), Ok(())));
    let full = buffer([64, 32], b"420f");
    assert_eq!(
        (layer(&full), metal(&full)),
        (Ok(()), Err(VideoError::Colors))
    );
    let ten_bits = buffer([64, 32], b"x420");
    assert_eq!(layer(&ten_bits), Err(VideoError::Format));
    let odd = buffer([63, 32], b"420v");
    assert_eq!(layer(&odd), Err(VideoError::Invalid));
    // A stream without a host has no place for it.
    let (_stream, writer) = VideoStream::new(VideoId(1), || ());
    assert_eq!(writer.import(&good).unwrap_err(), VideoError::NoPlace);
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_picture_of_a_decoder_looks_as_its_copy() {
    let shot = picture(SIZE);
    let decoder = Decoder::new(SIZE, b"420v");
    let show = |is_lent: bool, transfer: Option<&CFString>| {
        let view = Entity::new(Hud::new());
        let create = Box::new(Surface::nv12);
        let (stream, writer) = VideoStream::for_layers(VideoId(1), create, Importer::Layer, || ());
        let mut cpu = Cpu::new(&view, Some(stream));
        if is_lent {
            let pixels = decoder.decode(&shot);
            if let Some(transfer) = transfer {
                // SAFETY: The value is one of the documented ones for this key.
                unsafe {
                    pixels.set_attachment(
                        kCVImageBufferTransferFunctionKey,
                        transfer,
                        objc2_core_video::CVAttachmentMode::ShouldPropagate,
                    );
                }
            }
            writer.show(&writer.import(&pixels).unwrap(), ()).unwrap();
        } else {
            writer.send(shot.clone());
        }
        cpu.show();
        render(&cpu.stage.root, SIZE)
    };
    let copy = show(false, None);
    assert!(copy == show(true, None));
    // The curve of BT.709, as many decoders tell it, makes dark parts look different.
    // SAFETY: The constant is a valid string for the whole life of the process.
    let bt709 = unsafe { kCVImageBufferTransferFunction_ITU_R_709_2 };
    let tagged = show(true, Some(bt709));
    println!(
        "with the curve of BT.709: {:?}",
        difference(copy.into_iter().zip(tagged))
    );
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn metal_draws_the_memory_of_a_decoder() {
    let shot = picture(SIZE);
    let decoder = Decoder::new(SIZE, b"420v");
    let view = Entity::new(Hud::new());
    let right = metal(&view, Some(shot.clone()));
    let mut renderer = Renderer::new(engine(), Rendering::Gpu).unwrap();
    let (stream, writer) = VideoStream::for_content(VideoId(1), Importer::Metal, || ());
    let mut canvas = WindowCanvas::new(Some(Rc::new(stream)));
    let mut window = window(&view);
    let texture = OffscreenTexture::new(renderer.metal().unwrap(), SIZE).unwrap();
    let returned = Arc::new(AtomicU32::new(0));
    let count = || returned.load(Ordering::Relaxed);
    for index in 0..20 {
        let pixels = decoder.decode(&shot);
        writer
            .show(&writer.import(&pixels).unwrap(), Counted(returned.clone()))
            .unwrap();
        drop(pixels);
        (renderer.draw(&mut canvas, &mut window, SIZE, SCALE, texture.target())).unwrap();
        renderer.metal().unwrap().wait();
        renderer.free_finished();
        // Only the last one is still needed.
        assert_eq!(count(), index);
    }
    let pixels = texture.read(renderer.metal().unwrap());
    let pixels = pixels.as_chunks::<4>().0.iter();
    let (most, _) = difference(pixels.map(|&[r, g, b, a]| [b, g, r, a]).zip(right));
    assert_eq!(most, 0);
    // A copy takes its place.
    writer.send(shot);
    (renderer.draw(&mut canvas, &mut window, SIZE, SCALE, texture.target())).unwrap();
    renderer.metal().unwrap().wait();
    assert_eq!(count(), 20);
}

#[test]
fn a_pool_waits_for_the_window_server() {
    let decoder = Decoder::new([64, 32], b"420v");
    let first = decoder.buffer();
    let (id, surface) = (
        surface_id(&first),
        CVPixelBufferGetIOSurface(Some(&first)).unwrap(),
    );
    // As the window server does while it reads.
    surface.increment_use_count();
    drop(first);
    let next: Vec<_> = (0..4).map(|_| decoder.buffer()).collect();
    assert!(next.iter().all(|buffer| surface_id(buffer) != id));
    drop(next);
    surface.decrement_use_count();
    let next: Vec<_> = (0..5).map(|_| decoder.buffer()).collect();
    assert!(next.iter().any(|buffer| surface_id(buffer) == id));
}

/// A video between other elements.
struct Inside {
    video: VideoId,
    /// A second one for the same window.
    other: Option<VideoId>,
    is_shown: Value<bool>,
    /// Moves the video below the edge of its box.
    top: Value<f32>,
    opacity: Value<f32>,
}
impl Inside {
    fn new(video: VideoId) -> Self {
        Self {
            video,
            other: None,
            is_shown: Value::new(true),
            top: Value::new(0.),
            opacity: Value::new(1.),
        }
    }
}
impl View for Inside {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let panel = Color::rgba(40, 90, 70, 255);
        ui.stack().padding(21.5).background(panel).show(|ui| {
            ui.column().width(171.).height(113.).show(|ui| {
                ui.scroll().height(100.).show(|ui| {
                    ui.block().height(&self.top);
                    ui.when(
                        |this| this.is_shown.get(),
                        |this, ui| {
                            ui.stack().height(96.).opacity(&this.opacity).show(|ui| {
                                ui.video(&this.video);
                            });
                        },
                    );
                });
            });
            if let Some(other) = &self.other {
                ui.video(other).width(30.).height(20.);
            }
            // Over the video.
            ui.label("REC 00:12").color(Color::rgba(255, 255, 255, 255));
        });
    }
}
fn layered(id: u32) -> (Rc<VideoStream>, VideoWriter) {
    let create = Box::new(Surface::nv12);
    let (stream, writer) = VideoStream::for_layers(VideoId(id), create, Importer::Layer, || ());
    (Rc::new(stream), writer)
}
#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_video_in_the_content_looks_as_with_metal() {
    let view = Entity::new(Inside::new(VideoId(1)));
    let (is_shown, top, opacity) =
        view.read(|v| (v.is_shown.clone(), v.top.clone(), v.opacity.clone()));
    let (stream, writer) = layered(1);
    let mut cpu = Cpu::new(&view, None);
    cpu.renderer.add_video(&stream);
    let mut renderer = Renderer::new(engine(), Rendering::Gpu).unwrap();
    let (planes, planes_writer) = VideoStream::new(VideoId(1), || ());
    let planes = Rc::new(planes);
    renderer.add_video(&planes);
    let (mut canvas, mut window) = (WindowCanvas::new(None), window(&view));
    let texture = OffscreenTexture::new(renderer.metal().unwrap(), SIZE).unwrap();
    let mut compare = |cpu: &mut Cpu, what: &str, limits: (u8, f64, usize)| {
        let (most_allowed, mean_allowed, far_allowed) = limits;
        cpu.show();
        assert!(!cpu.canvas.needs_frame(&cpu.window), "{what}");
        let shown = render(&cpu.stage.root, SIZE);
        (renderer.draw(&mut canvas, &mut window, SIZE, SCALE, texture.target())).unwrap();
        let right = texture.read(renderer.metal().unwrap());
        let right = right
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&[r, g, b, a]| [b, g, r, a]);
        // The system scales a picture in another way, which shows at its edges.
        let pairs = shown.into_iter().zip(right);
        let far = pairs
            .clone()
            .filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > most_allowed));
        let far = far.count();
        let (most, mean) = difference(pairs);
        println!("{what}: most {most}, mean {mean:.3}, {far} pixels");
        assert!(
            mean < mean_allowed && far <= far_allowed,
            "{what}: {most} {mean} {far}"
        );
    };
    compare(&mut cpu, "no picture", (2, 0.1, 0));
    assert!(cpu.stage.video_frame().is_some());
    for writer in [&writer, &planes_writer] {
        writer.send(picture([320, 180]));
    }
    compare(&mut cpu, "a picture", (6, 0.2, 900));
    for writer in [&writer, &planes_writer] {
        writer.send(picture([200, 180]));
    }
    compare(&mut cpu, "another aspect", (6, 0.2, 900));
    top.set(40.25);
    compare(&mut cpu, "clipped", (6, 0.2, 0));
    opacity.set(0.5);
    // The window server mixes sRGB values, so this is only near.
    compare(&mut cpu, "faded", (30, 2., 0));
    opacity.set(1.);
    is_shown.set(false);
    compare(&mut cpu, "gone", (2, 0.1, 0));
    assert!(cpu.stage.video_frame().is_none());
    is_shown.set(true);
    top.set(0.);
    compare(&mut cpu, "back", (6, 0.2, 900));
}
#[test]
fn a_new_picture_in_a_hole_draws_no_content() {
    let view = Entity::new(Inside::new(VideoId(1)));
    let (stream, writer) = layered(1);
    let mut cpu = Cpu::new(&view, None);
    cpu.renderer.add_video(&stream);
    cpu.show();
    writer.send(picture([320, 180]));
    assert!(cpu.canvas.needs_content(&cpu.window));
    cpu.show();
    let place = cpu.stage.video_frame().unwrap();
    // 171 points are less than 96 points high with this aspect.
    assert_eq!(place[2], 171.);
    let content = cpu.stage.content_pixels();
    let at = |x: f64, y: f64| content[(y * 2.) as usize * SIZE[0] as usize + (x * 2.) as usize];
    let middle = [place[0] + place[2] / 2., 60.];
    assert_eq!(at(middle[0], middle[1]), [0; 4]);
    assert_eq!(at(5., 5.)[3], 255);
    for _ in 0..3 {
        writer.send(picture([320, 180]));
        assert!(!cpu.canvas.needs_content(&cpu.window));
        assert!(cpu.canvas.needs_frame(&cpu.window));
        let new = cpu.canvas.follower.as_mut().unwrap().take();
        assert!(new.is_some() && !cpu.canvas.needs_frame(&cpu.window));
    }
    // A picture with another size waits until the content has another hole.
    writer.send(picture([100, 180]));
    assert!(cpu.canvas.follower.as_mut().unwrap().take().is_none());
    assert!(cpu.canvas.needs_content(&cpu.window));
    cpu.show();
    assert!(cpu.stage.video_frame().unwrap()[2] < 60.);
    assert!(!cpu.canvas.needs_frame(&cpu.window));
}
#[test]
fn one_window_has_one_layer_and_no_black_area() {
    let mut inside = Inside::new(VideoId(1));
    inside.other = Some(VideoId(2));
    let view = Entity::new(inside);
    let (streams, writers): (Vec<_>, Vec<_>) = [layered(1), layered(2)].into_iter().unzip();
    let mut cpu = Cpu::new(&view, None);
    streams.iter().for_each(|s| cpu.renderer.add_video(s));
    writers
        .iter()
        .for_each(|w| drop(w.send(picture([320, 180]))));
    cpu.show();
    let transparent = |cpu: &Cpu| {
        let pixels = cpu.stage.content_pixels();
        pixels.iter().filter(|p| p[3] == 0).count()
    };
    // The second one leaves no hole.
    let area = cpu.canvas.scene_area(VideoId(1)).unwrap();
    assert!(transparent(&cpu) <= area.pixels() && transparent(&cpu) > area.pixels() / 2);
    assert!(cpu.canvas.scene_area(VideoId(2)).is_none());
    // Nor does one that is gone.
    let is_shown = view.read(|v| v.is_shown.clone());
    drop(streams);
    cpu.show();
    assert!(
        cpu.canvas.scene_area(VideoId(1)).is_some(),
        "the window still shows it"
    );
    is_shown.set(false);
    cpu.show();
    is_shown.set(true);
    cpu.show();
    assert_eq!(transparent(&cpu), 0);
    assert!(cpu.stage.video_frame().is_none());
}

/// Shows a movable panel in the window with a number.
struct Desk {
    number: usize,
    place: Value<usize>,
    panel: Movable,
}
impl View for Desk {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let number = self.number;
        ui.when(
            move |this| this.place.get() == number,
            |this, ui| {
                ui.movable(&this.panel);
            },
        );
    }
}
#[test]
fn a_video_moves_with_its_panel_to_another_window() {
    let mut renderer = Renderer::new(engine(), Rendering::Cpu).unwrap();
    let (stream, writer) = layered(1);
    renderer.add_video(&stream);
    let panel = Movable::new(&Entity::new(Inside::new(VideoId(1))));
    let place = Value::new(0);
    let mut contents = Contents::default();
    let mut windows = [0, 1].map(|number| {
        let desk = Entity::new(Desk {
            number,
            place: place.clone(),
            panel: panel.clone(),
        });
        let id = contents
            .0
            .open(&desk, SIZE.map(|v| v as f32 / SCALE), SCALE);
        (
            id,
            WindowCanvas::new(None),
            Surfaces::default(),
            stage_of(SIZE),
        )
    });
    // What the host does in one turn. Returns which windows had a frame.
    let mut turn = |contents: &mut Contents, renderer: &mut Renderer| {
        windows.each_mut().map(|(id, canvas, surfaces, stage)| {
            let window = contents.get(*id);
            if !canvas.needs_frame(window) {
                return (false, stage.video_frame().is_some());
            }
            let at = surfaces.take(SIZE, Surface::bgra).unwrap().unwrap();
            surfaces
                .draw(at, |target| {
                    renderer.draw(canvas, window, SIZE, SCALE, target)
                })
                .unwrap();
            let content = (!canvas.damage().is_empty()).then(|| surfaces.share(at));
            let follower = canvas.follower.as_mut();
            let spot = follower.as_ref().map(|f| f.spot());
            let picture = follower.and_then(Follower::take).map(|(image, _)| image);
            stage.show(content, spot, picture, SCALE);
            (true, stage.video_frame().is_some())
        })
    };
    writer.send(picture([320, 180]));
    assert_eq!(
        turn(&mut contents, &mut renderer),
        [(true, true), (true, false)]
    );
    assert_eq!(
        turn(&mut contents, &mut renderer),
        [(false, true), (false, false)]
    );
    // Both need a frame. The stream sends nothing new, and its last picture goes along.
    place.set(1);
    assert_eq!(
        turn(&mut contents, &mut renderer),
        [(true, false), (true, true)]
    );
    assert_eq!(
        turn(&mut contents, &mut renderer),
        [(false, false), (false, true)]
    );
    // Back to the window that comes first, so it takes the panel before the other one lost it.
    place.set(0);
    assert_eq!(
        turn(&mut contents, &mut renderer),
        [(true, true), (true, false)]
    );
    writer.send(picture([320, 180]));
    assert_eq!(
        turn(&mut contents, &mut renderer),
        [(true, true), (false, false)]
    );
}
/// The layer of an element also has the very memory of the decoder.
#[test]
fn an_element_shows_the_memory_of_a_decoder() {
    let view = Entity::new(Inside::new(VideoId(1)));
    let create = Box::new(|_| panic!("a copy"));
    let (stream, writer) = VideoStream::for_layers(VideoId(1), create, Importer::Layer, || ());
    let stream = Rc::new(stream);
    let mut cpu = Cpu::new(&view, None);
    cpu.renderer.add_video(&stream);
    let decoder = Decoder::new([64, 36], b"420v");
    let returned = Arc::new(AtomicU32::new(0));
    for index in 0..5 {
        let pixels = decoder.buffer();
        let buffer = writer.import(&pixels).unwrap();
        writer.show(&buffer, Counted(returned.clone())).unwrap();
        assert_eq!(cpu.canvas.needs_content(&cpu.window), index == 0);
        cpu.show();
        assert_eq!(cpu.stage.video_frame().unwrap()[2], 171.);
        // One is on the screen.
        assert_eq!(returned.load(Ordering::Relaxed), index);
    }
}
