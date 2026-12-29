//! A backend on Metal itself, without wgpu.
//!
//! Instances are in buffers that the CPU and the GPU share. The backend writes one while the
//! GPU can still read the others, and takes the next one for each frame. A buffer then lacks
//! the changes of the frames in between, and copies them from the newest buffer. So no other
//! copy of the instances exists.
//!
//! Shaders are compiled when the backend is created. See [`Metal::new`].
#![allow(unsafe_code)]

mod buffer;
mod glyphs;
mod images;
mod offscreen;
mod video;

use crate::{
    image::{Image, Textures},
    scene::{
        Backend, Counts, Draw, Frame, GlyphTexture, GlyphUpload, Instance, Nv12, Space, VideoId,
    },
    valid::{image_levels_are_valid, spaces_are_valid, tables_are_complete},
};
use buffer::SharedBuffer;
use glyphs::Glyphs;
use objc2::{
    rc::{Retained, autoreleasepool},
    runtime::ProtocolObject,
};
use objc2_foundation::{NSError, NSString};
use objc2_metal::{
    MTLBlendFactor, MTLBuffer, MTLClearColor, MTLCommandBuffer, MTLCommandBufferStatus,
    MTLCommandEncoder, MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice, MTLDrawable,
    MTLFunction, MTLLibrary, MTLLoadAction, MTLMutability, MTLPixelFormat, MTLPrimitiveType,
    MTLRenderCommandEncoder, MTLRenderPassDescriptor, MTLRenderPipelineDescriptor,
    MTLRenderPipelineState, MTLResource, MTLStorageMode, MTLStoreAction, MTLTexture,
    MTLTextureDescriptor, MTLTextureType, MTLTextureUsage,
};
pub use offscreen::OffscreenTexture;
use rustc_hash::FxHashMap;
use std::{collections::VecDeque, ffi::c_void, ops::Range, ptr::NonNull, rc::Rc, sync::Arc};
use video::{Keep, Video};

type Device = ProtocolObject<dyn MTLDevice>;
type Texture = Retained<ProtocolObject<dyn MTLTexture>>;
type Pipeline = Retained<ProtocolObject<dyn MTLRenderPipelineState>>;
type Encoder = ProtocolObject<dyn MTLRenderCommandEncoder>;

/// Frames that the GPU can have at the same time, as a `CAMetalLayer` has images.
const BUFFERS: usize = 3;
/// Offsets of tables need this alignment on some Macs.
const TABLE_ALIGNMENT: usize = 256;
const INSTANCE: usize = size_of::<Instance>();
const SPACE: usize = size_of::<Space>();

/// Why the Metal backend could not draw.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MetalError {
    /// This Mac has no Metal device.
    NoDevice,
    /// The shaders did not compile, or a pipeline could not be created.
    Shader(String),
    /// Metal could not create a buffer, a texture or a command buffer.
    OutOfMemory,
    /// The GPU stopped an earlier frame.
    Gpu(String),
    /// The target has another size or device, or is not a texture to draw to in an sRGB format.
    InvalidTarget,
    /// A range or a glyph of the frame is outside of its buffer or texture.
    InvalidFrame,
    /// After the start or an error, a frame needs the spaces and colors.
    IncompleteFrame,
    /// A picture has an odd or unsupported size, or planes of another size.
    InvalidPicture,
}
impl std::fmt::Display for MetalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoDevice => f.write_str("no metal device"),
            Self::Shader(message) => write!(f, "shader error: {message}"),
            Self::OutOfMemory => f.write_str("metal could not create a resource"),
            Self::Gpu(message) => write!(f, "the gpu stopped a frame: {message}"),
            Self::InvalidTarget => f.write_str("target does not match the frame or the device"),
            Self::InvalidFrame => f.write_str("frame has a range outside of its data"),
            Self::IncompleteFrame => f.write_str("first frame lacks the spaces or colors"),
            Self::InvalidPicture => f.write_str("video picture has an invalid size"),
        }
    }
}
impl std::error::Error for MetalError {}

/// What a frame is drawn to.
///
/// For a `CAMetalLayer`, `texture` is the texture of the next drawable and `present` is the
/// drawable. The layer needs the device of [`Metal::device`] and one of the formats
/// `BGRA8Unorm_sRGB` and `RGBA8Unorm_sRGB`.
#[derive(Clone, Copy, Debug)]
pub struct MetalTarget<'a> {
    /// Gets the picture.
    pub texture: &'a ProtocolObject<dyn MTLTexture>,
    /// Shown when the frame has ended.
    pub present: Option<&'a ProtocolObject<dyn MTLDrawable>>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    size: [f32; 2],
    scale: f32,
    texture: f32,
    spaces: u32,
    colors: u32,
    instances: u32,
    padding: u32,
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct VideoDraw {
    rect: [f32; 4],
    size: [f32; 2],
    space: u32,
    padding: u32,
}

#[derive(Debug)]
struct Pipelines {
    format: MTLPixelFormat,
    instances: Pipeline,
    /// Only a frame with a video creates it, because it can need as long as the other one.
    video: Option<Pipeline>,
    /// Both again for frames with round clips, which create them.
    round: [Option<Pipeline>; 2],
}

/// The buffers of one frame.
#[derive(Debug, Default)]
struct Slot {
    instances: Option<SharedBuffer>,
    /// Ranges that differ from the newest buffer.
    missed: Vec<Range<u32>>,
    /// Colors, then spaces.
    tables: Option<SharedBuffer>,
    /// The version of the colors in `tables`.
    version: u64,
    /// Ranges of spaces that differ from those of the last frame.
    missed_spaces: Vec<Range<u32>>,
    /// The round clips, and their version. Few windows have some.
    rounds: Option<(SharedBuffer, u64)>,
    /// The last frame that uses these buffers, or zero.
    frame: u64,
}

/// What Metal keeps of one window. Only its original backend may draw it.
#[derive(Debug, Default)]
pub struct MetalScene {
    owner: Option<Arc<()>>,
    slots: [Slot; BUFFERS],
    /// The slot of the last frame. Its instances are complete.
    newest: usize,
    /// Whether the slots hold what the core believes. Not at the start and after an error.
    valid: bool,
    /// Instances of the last frame.
    instances: u32,
    colors: Vec<[f32; 4]>,
    images: Vec<Rc<Texture>>,
    version: u64,
}

/// The worker transfers the queue and pipelines before their first use.
/// A running renderer also owns per-frame textures shared through `Rc`.
#[cfg(feature = "native")]
pub(crate) struct Prepared {
    device: Retained<Device>,
    library: Retained<ProtocolObject<dyn MTLLibrary>>,
    pipelines: Pipelines,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    round_library: Option<Retained<ProtocolObject<dyn MTLLibrary>>>,
}
#[cfg(feature = "native")]
impl Prepared {
    pub fn new(format: MTLPixelFormat, rounds: bool) -> Result<Self, MetalError> {
        autoreleasepool(|_| {
            let device = MTLCreateSystemDefaultDevice().ok_or(MetalError::NoDevice)?;
            let round_library = rounds
                .then(|| library(&device, "#define ROUND_CLIPS\n"))
                .transpose()?;
            let library = library(&device, "")?;
            let mut pipelines = Pipelines::new(&device, &library, format)?;
            if let Some(round) = &round_library {
                pipelines.round[0] = Some(pipeline(
                    &device,
                    round,
                    format,
                    "instance_vertex",
                    "instance_fragment",
                    5,
                )?);
            }
            Ok(Self {
                queue: device.newCommandQueue().ok_or(MetalError::OutOfMemory)?,
                round_library,
                device,
                library,
                pipelines,
            })
        })
    }
    pub fn finish(self) -> Result<Metal, MetalError> {
        let mut metal = Metal::from_library(self.device, self.library, self.queue)?;
        metal.round_library = self.round_library;
        metal.pipelines.push(self.pipelines);
        Ok(metal)
    }
}

impl Pipelines {
    fn new(
        device: &Device,
        library: &ProtocolObject<dyn MTLLibrary>,
        format: MTLPixelFormat,
    ) -> Result<Self, MetalError> {
        if format != MTLPixelFormat::BGRA8Unorm_sRGB && format != MTLPixelFormat::RGBA8Unorm_sRGB {
            return Err(MetalError::InvalidTarget);
        }
        Ok(Self {
            format,
            instances: pipeline(
                device,
                library,
                format,
                "instance_vertex",
                "instance_fragment",
                4,
            )?,
            video: None,
            round: [None, None],
        })
    }
}

/// Draws frames with Metal.
#[derive(Debug)]
pub struct Metal {
    identity: Arc<()>,
    device: Retained<Device>,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    library: Retained<ProtocolObject<dyn MTLLibrary>>,
    /// The same shaders with round clips. The first frame with one creates it.
    round_library: Option<Retained<ProtocolObject<dyn MTLLibrary>>>,
    pipelines: Vec<Pipelines>,
    error: Option<MetalError>,
    glyphs: [Option<Glyphs>; 2],
    glyph_size: u32,
    /// In place of a texture that has no content yet.
    blank: Glyphs,
    videos: FxHashMap<VideoId, Video>,
    images: Textures<Texture>,
    frame: u64,
    /// All frames up to this one have ended.
    finished: u64,
    /// The frames after `finished`, in the order of their numbers.
    running: VecDeque<Retained<ProtocolObject<dyn MTLCommandBuffer>>>,
    /// Pictures of others that a running frame reads, with its number.
    lent: Lending,
    gpu_seconds: f64,
    ranges: Vec<Range<u32>>,
}
#[derive(Default)]
struct Lending(VecDeque<(u64, Keep)>);
impl std::fmt::Debug for Lending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} pictures", self.0.len())
    }
}

impl Drop for Metal {
    fn drop(&mut self) {
        // Retaining the texture alone cannot prevent a decoder from recycling its pixels.
        // Keep destruction on the caller's thread, including during backend recovery.
        if let Some(&(last, _)) = self.lent.0.back() {
            self.wait_for(last);
        }
    }
}

impl Metal {
    /// Uses the default device of this Mac.
    ///
    /// This compiles the shaders. macOS keeps the result for the next start of the program.
    ///
    /// # Errors
    ///
    /// Fails if there is no device or if it cannot run the shaders.
    pub fn new() -> Result<Self, MetalError> {
        Self::with_device(MTLCreateSystemDefaultDevice().ok_or(MetalError::NoDevice)?)
    }
    /// Uses a device.
    ///
    /// # Errors
    ///
    /// Fails if the device cannot run the shaders.
    pub fn with_device(device: Retained<Device>) -> Result<Self, MetalError> {
        let library = library(&device, "")?;
        let queue = device.newCommandQueue().ok_or(MetalError::OutOfMemory)?;
        Self::from_library(device, library, queue)
    }
    fn from_library(
        device: Retained<Device>,
        library: Retained<ProtocolObject<dyn MTLLibrary>>,
        queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    ) -> Result<Self, MetalError> {
        let blank = Glyphs::new(&device, MTLPixelFormat::R8Unorm, 1)?;
        Ok(Self {
            identity: Arc::new(()),
            device,
            queue,
            library,
            round_library: None,
            pipelines: Vec::new(),
            error: None,
            glyphs: [None, None],
            glyph_size: 0,
            blank,
            videos: FxHashMap::default(),
            images: Textures::default(),
            frame: 0,
            finished: 0,
            running: VecDeque::new(),
            lent: Lending::default(),
            gpu_seconds: 0.,
            ranges: Vec::new(),
        })
    }
    /// The device, for the layer of a window.
    pub fn device(&self) -> &Retained<Device> {
        &self.device
    }
    /// Creates the pipeline for a format, which the first frame would do otherwise. The first
    /// frame with a video creates another one, and so does the first one with a round clip.
    ///
    /// # Errors
    ///
    /// Fails if the format cannot be a target or if Metal cannot create the pipeline.
    pub fn prepare(&mut self, format: MTLPixelFormat) -> Result<(), MetalError> {
        self.pipelines(format, false, false)
    }
    /// GPU time of all frames that are known to have ended, in seconds.
    pub fn gpu_seconds(&mut self) -> f64 {
        self.collect();
        self.gpu_seconds
    }
    /// Waits for all frames. Tests and measurements need it, a window does not.
    pub fn wait(&mut self) {
        self.wait_for(self.frame);
    }

    /// Shows a picture that somebody else owns, without a copy. Its two planes are as in
    /// [`Nv12`]. `keep` is dropped after the last frame that reads it.
    #[cfg(feature = "native")]
    pub(crate) fn set_video_surface(
        &mut self,
        video: VideoId,
        surface: &objc2_io_surface::IOSurfaceRef,
        size: [u32; 2],
        keep: Keep,
    ) -> Result<(), MetalError> {
        let formats = [MTLPixelFormat::R8Unorm, MTLPixelFormat::RG8Unorm];
        let plane = |index: usize| {
            let [width, height] = size.map(|v| v as usize >> index);
            // The system raises an exception for a texture that is larger than its plane.
            if surface.width_of_plane(index) < width || surface.height_of_plane(index) < height {
                return Err(MetalError::InvalidPicture);
            }
            // SAFETY: The caller limits the size to 16384, which every Mac supports.
            let descriptor = unsafe {
                MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                    formats[index],
                    width,
                    height,
                    false,
                )
            };
            descriptor.setStorageMode(MTLStorageMode::Shared);
            descriptor.setUsage(MTLTextureUsage::ShaderRead);
            (self.device)
                .newTextureWithDescriptor_iosurface_plane(&descriptor, surface, index)
                .ok_or(MetalError::OutOfMemory)
        };
        let planes = [plane(0)?, plane(1)?];
        let lent = video::Lent { size, planes, keep };
        self.videos.insert(video, Video::with(lent));
        Ok(())
    }
    #[cfg(all(test, feature = "native"))]
    pub(crate) fn video_count(&self) -> usize {
        self.videos.len()
    }
    /// Lets go of everything that only ended frames read.
    #[cfg(feature = "native")]
    pub(crate) fn free_finished(&mut self) {
        self.collect();
    }

    /// Looks which frames have ended, without waiting.
    fn collect(&mut self) {
        while let Some(commands) = self.running.front() {
            let status = commands.status();
            if status != MTLCommandBufferStatus::Completed
                && status != MTLCommandBufferStatus::Error
            {
                break;
            }
            if status == MTLCommandBufferStatus::Error {
                let error = commands.error();
                let message = error.map(|e| e.localizedDescription().to_string());
                self.error = Some(MetalError::Gpu(message.unwrap_or_default()));
            }
            self.gpu_seconds += commands.GPUEndTime() - commands.GPUStartTime();
            self.finished += 1;
            self.running.pop_front();
        }
        while self
            .lent
            .0
            .front()
            .is_some_and(|(frame, _)| *frame <= self.finished)
        {
            self.lent.0.pop_front();
        }
    }
    /// Waits until a frame and all before it have ended.
    fn wait_for(&mut self, frame: u64) {
        let count = frame.saturating_sub(self.finished) as usize;
        for commands in self.running.iter().take(count) {
            commands.waitUntilCompleted();
        }
        self.collect();
    }
    fn pipelines(
        &mut self,
        format: MTLPixelFormat,
        has_video: bool,
        has_rounds: bool,
    ) -> Result<(), MetalError> {
        if has_rounds && self.round_library.is_none() {
            self.round_library = Some(library(&self.device, "#define ROUND_CLIPS\n")?);
        }
        let create = |library, vertex, fragment, buffers| {
            pipeline(&self.device, library, format, vertex, fragment, buffers)
        };
        let index = match self.pipelines.iter().position(|p| p.format == format) {
            Some(index) => index,
            None => {
                let pipelines = Pipelines::new(&self.device, &self.library, format)?;
                self.pipelines.push(pipelines);
                self.pipelines.len() - 1
            }
        };
        let pipelines = &mut self.pipelines[index];
        if let Some(library) = self.round_library.as_ref().filter(|_| has_rounds) {
            let [instances, video] = &mut pipelines.round;
            if instances.is_none() {
                *instances = Some(create(library, "instance_vertex", "instance_fragment", 5)?);
            }
            if has_video && video.is_none() {
                *video = Some(create(library, "video_vertex", "video_fragment", 5)?);
            }
        } else if has_video && pipelines.video.is_none() {
            let new = create(&self.library, "video_vertex", "video_fragment", 3)?;
            pipelines.video = Some(new);
        }
        Ok(())
    }

    fn try_draw(
        &mut self,
        scene: &mut MetalScene,
        frame: &Frame<'_>,
        target: MetalTarget<'_>,
    ) -> Result<Counts, MetalError> {
        self.collect();
        if let Some(error) = self.error.take() {
            return Err(error);
        }
        check_target(&self.device, frame, &target)?;
        check_frame(frame)?;
        if !scene.valid {
            if !tables_are_complete(frame) {
                return Err(MetalError::IncompleteFrame);
            }
            // Running frames keep the old buffers and textures alive.
            *scene = MetalScene {
                owner: Some(self.identity.clone()),
                ..MetalScene::default()
            };
        }
        let has_video = (frame.draws.iter()).any(|draw| matches!(draw, Draw::Video { .. }));
        let format = target.texture.pixelFormat();
        self.pipelines(format, has_video, frame.rounds.is_some())?;
        let next = scene.next();
        if scene.slots[next].frame > self.finished {
            // The caller did not ask `ready`.
            self.wait_for(scene.slots[next].frame);
            if let Some(error) = self.error.take() {
                return Err(error);
            }
        }
        let mut counts = Counts {
            bytes: size_of::<Uniforms>() as u64,
            ..Counts::default()
        };
        self.write_instances(scene, next, frame, &mut counts)?;
        self.write_tables(scene, next, frame, &mut counts)?;
        let make = |image: &Image, first: u32, levels: u32| {
            #[cfg(feature = "wgpu")]
            if first == 0
                && levels == 1
                && let Some(texture) = images::shared(&self.device, image)
            {
                return Ok(texture);
            }
            let pixels = (first..first + levels).map(|level| image.level(level).1.len() as u64);
            counts.bytes += pixels.sum::<u64>();
            images::texture(&self.device, image, first, levels)
        };
        (self.images).follow(frame.draws, &mut scene.images, images::LIMIT, make)?;
        let commands = self.queue.commandBuffer().ok_or(MetalError::OutOfMemory)?;
        self.encode(scene, next, frame, &target, &commands, &mut counts)?;
        if let Some(drawable) = target.present {
            commands.presentDrawable(drawable);
        }
        commands.commit();
        self.frame += 1;
        self.running.push_back(commands);
        for atlas in self.glyphs.iter_mut().flatten() {
            atlas.submitted(self.frame);
        }
        scene.slots[next].frame = self.frame;
        scene.newest = next;
        scene.instances = frame.instances;
        scene.valid = true;
        Ok(counts)
    }

    /// Brings the instances of a slot up to date.
    fn write_instances(
        &mut self,
        scene: &mut MetalScene,
        next: usize,
        frame: &Frame<'_>,
        counts: &mut Counts,
    ) -> Result<(), MetalError> {
        let mut slot = std::mem::take(&mut scene.slots[next]);
        let needed = frame.instances as usize * INSTANCE;
        if slot.instances.as_ref().is_none_or(|b| b.len() < needed) {
            // Room for half as much again, so that a scene that grows by a few instances
            // per frame does not copy all of them each time.
            let room = slot.instances.as_ref().map_or(0, |b| b.len() / 2 * 3);
            let room = room.next_multiple_of(INSTANCE);
            slot.instances = Some(SharedBuffer::new(&self.device, needed.max(room))?);
            slot.missed.clear();
            slot.missed.push(0..scene.instances.min(frame.instances));
        }
        let buffer = slot.instances.as_mut().expect("created above");
        // SAFETY: `try_draw` made sure that the last frame of this slot has ended, and
        // commits the next one after this function.
        let to = unsafe { buffer.bytes_mut() };
        let newest = scene.slots[scene.newest].instances.as_ref();
        if let Some(from) = newest.map(SharedBuffer::bytes) {
            let ranges = &mut self.ranges;
            without(&mut slot.missed, frame.writes, ranges);
            for range in ranges.drain(..) {
                // The newest buffer has no more than its scene, and this one needs no more than
                // the new scene.
                let end = scene.instances.min(frame.instances);
                let range = range.start.min(end)..range.end.min(end);
                let range = bytes(&range);
                counts.bytes += range.len() as u64;
                to[range.clone()].copy_from_slice(&from[range]);
            }
        }
        slot.missed.clear();
        for write in frame.writes {
            let data = &frame.data[write.data.start as usize..write.data.end as usize];
            let start = write.at as usize * INSTANCE;
            let data: &[u8] = bytemuck::cast_slice(data);
            to[start..start + data.len()].copy_from_slice(data);
            counts.bytes += data.len() as u64;
            counts.instances += write.data.end - write.data.start;
        }
        scene.slots[next] = slot;
        for (index, slot) in scene.slots.iter_mut().enumerate() {
            if index != next && slot.instances.is_some() {
                let writes = frame.writes.iter();
                slot.missed
                    .extend(writes.map(|w| w.at..w.at + (w.data.end - w.data.start)));
            }
        }
        Ok(())
    }
    fn write_tables(
        &mut self,
        scene: &mut MetalScene,
        next: usize,
        frame: &Frame<'_>,
        counts: &mut Counts,
    ) -> Result<(), MetalError> {
        if let Some(colors) = frame.colors {
            scene.colors.clear();
            scene.colors.extend_from_slice(colors);
            scene.version += 1;
        }
        let colors: &[u8] = bytemuck::cast_slice(&scene.colors);
        let spaces: &[u8] = bytemuck::cast_slice(frame.spaces);
        let start = colors.len().next_multiple_of(TABLE_ALIGNMENT);
        let slot = &mut scene.slots[next];
        let mut is_known = slot.version == scene.version;
        // Shaders read no table without entries, but Metal wants a valid offset.
        let needed = start + spaces.len().max(SPACE);
        let size = slot.tables.as_ref().map_or(0, SharedBuffer::len);
        if size < needed {
            // Room for half as much again, as for the instances.
            let room = (size / 2 * 3).next_multiple_of(TABLE_ALIGNMENT);
            slot.tables = Some(SharedBuffer::new(&self.device, needed.max(room))?);
            is_known = false;
        }
        let buffer = slot.tables.as_mut().expect("created above");
        // SAFETY: As in `write_instances`.
        let to = unsafe { buffer.bytes_mut() };
        if is_known {
            slot.missed_spaces.extend_from_slice(frame.changed_spaces);
            without(&mut slot.missed_spaces, &[], &mut self.ranges);
            for range in self.ranges.drain(..) {
                // The table can have become shorter.
                let end = range.end as usize * SPACE;
                let range = range.start as usize * SPACE..end.min(spaces.len());
                if !range.is_empty() {
                    counts.bytes += range.len() as u64;
                    to[start..][range.clone()].copy_from_slice(&spaces[range]);
                }
            }
        } else {
            to[..colors.len()].copy_from_slice(colors);
            to[start..start + spaces.len()].copy_from_slice(spaces);
            counts.bytes += (colors.len() + spaces.len()) as u64;
        }
        slot.version = scene.version;
        slot.missed_spaces.clear();
        match frame.rounds {
            None => slot.rounds = None,
            Some(rounds) => {
                let is_known = |(_, version): &(_, u64)| *version == rounds.version();
                if !slot.rounds.as_ref().is_some_and(is_known) {
                    let table = rounds.table();
                    let table: &[u8] = bytemuck::cast_slice(&table);
                    let old = slot.rounds.take().map(|(buffer, _)| buffer);
                    let mut buffer = match old.filter(|b| b.len() >= table.len()) {
                        Some(buffer) => buffer,
                        None => SharedBuffer::new(&self.device, table.len())?,
                    };
                    // SAFETY: As in `write_instances`.
                    let to = unsafe { buffer.bytes_mut() };
                    to[..table.len()].copy_from_slice(table);
                    counts.bytes += table.len() as u64;
                    slot.rounds = Some((buffer, rounds.version()));
                }
            }
        }
        for (index, slot) in scene.slots.iter_mut().enumerate() {
            if index != next && slot.tables.is_some() {
                slot.missed_spaces.extend_from_slice(frame.changed_spaces);
            }
        }
        Ok(())
    }
    fn write_glyphs(&mut self, size: u32, glyphs: &[GlyphUpload]) -> Result<(), MetalError> {
        check_glyphs(size, glyphs)?;
        if size != self.glyph_size {
            // Running frames keep the old textures alive.
            self.glyph_size = size;
            self.glyphs = [None, None];
        }
        if !glyphs.is_empty() && self.finished < self.frame {
            self.collect();
        }
        for upload in glyphs {
            let (index, format) = match upload.texture {
                GlyphTexture::Mask => (0, MTLPixelFormat::R8Unorm),
                GlyphTexture::Color => (1, MTLPixelFormat::RGBA8Unorm_sRGB),
            };
            let glyphs = match &mut self.glyphs[index] {
                Some(glyphs) => glyphs,
                empty => empty.insert(Glyphs::new(&self.device, format, size)?),
            };
            glyphs.write(&self.device, self.finished, upload)?;
        }
        Ok(())
    }

    fn encode(
        &mut self,
        scene: &MetalScene,
        next: usize,
        frame: &Frame<'_>,
        target: &MetalTarget<'_>,
        commands: &ProtocolObject<dyn MTLCommandBuffer>,
        counts: &mut Counts,
    ) -> Result<(), MetalError> {
        let format = target.texture.pixelFormat();
        let pipelines = self.pipelines.iter().find(|p| p.format == format);
        let pipelines = pipelines.ok_or(MetalError::InvalidTarget)?;
        let slot = &scene.slots[next];
        let (instances_pipeline, video_pipeline) = match (&slot.rounds, &pipelines.round) {
            (Some(_), [Some(instances), video]) => (instances, video),
            _ => (&pipelines.instances, &pipelines.video),
        };
        let (Some(instances), Some(tables)) = (&slot.instances, &slot.tables) else {
            return Err(MetalError::IncompleteFrame);
        };
        let pass = MTLRenderPassDescriptor::new();
        // SAFETY: A render pass has eight attachments.
        let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
        color.setTexture(Some(target.texture));
        color.setLoadAction(MTLLoadAction::Clear);
        color.setStoreAction(MTLStoreAction::Store);
        let [r, g, b, a] = frame.background.map(f64::from);
        let light = |v: f64| {
            a * if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        color.setClearColor(MTLClearColor {
            red: light(r),
            green: light(g),
            blue: light(b),
            alpha: a,
        });
        let uniforms = Uniforms {
            size: frame.size.map(|v| v as f32),
            scale: frame.scale_factor,
            texture: self.glyph_size.max(1) as f32,
            spaces: frame.spaces.len() as u32,
            colors: scene.colors.len() as u32,
            instances: (instances.len() / INSTANCE) as u32,
            padding: 0,
        };
        let colors = size_of_val(scene.colors.as_slice()).next_multiple_of(TABLE_ALIGNMENT);
        let encoder = commands
            .renderCommandEncoderWithDescriptor(&pass)
            .ok_or(MetalError::OutOfMemory)?;
        set_vertex_bytes(&encoder, &uniforms, 0);
        // SAFETY: The buffers live until the GPU has read them, because the command buffer
        // retains them. The offsets are inside. The shaders compare each index of a space or
        // color with the sizes in `uniforms`.
        unsafe {
            encoder.setVertexBuffer_offset_atIndex(Some(tables.raw()), colors, 2);
            encoder.setVertexBuffer_offset_atIndex(Some(tables.raw()), 0, 3);
        }
        if let Some((rounds, _)) = &slot.rounds {
            // SAFETY: As above. The table has a list for each space, and all clips of the lists.
            unsafe {
                encoder.setVertexBuffer_offset_atIndex(Some(rounds.raw()), 0, 4);
                encoder.setFragmentBuffer_offset_atIndex(Some(rounds.raw()), 0, 1);
            }
        }
        let mut bound = None;
        let mut images = scene.images.iter();
        let mut has_glyphs = false;
        for draw in frame.draws {
            match draw {
                Draw::Instances(_) | Draw::Image { .. } => {
                    let range = match draw {
                        Draw::Instances(range) => range.clone(),
                        Draw::Image {
                            instances: range, ..
                        } => range.clone(),
                        Draw::Video { .. } => continue,
                    };
                    if range.is_empty() {
                        continue;
                    }
                    if bound != Some(false) {
                        encoder.setRenderPipelineState(instances_pipeline);
                        let [mask, _] = &self.glyphs;
                        let mask = mask.as_ref().unwrap_or(&self.blank).texture();
                        // SAFETY: As above. The texture can be sampled as floats. The
                        // vertex shader leaves out a path or series whose points are not in
                        // the buffer.
                        unsafe {
                            encoder.setFragmentBuffer_offset_atIndex(Some(instances.raw()), 0, 0);
                            encoder.setVertexBuffer_offset_atIndex(Some(instances.raw()), 0, 1);
                            encoder.setFragmentTexture_atIndex(Some(mask), 0);
                        }
                        bound = Some(false);
                        has_glyphs = false;
                    }
                    let texture = match draw {
                        Draw::Image { .. } => images.next().map(|image| &**image),
                        _ if has_glyphs => None,
                        _ => {
                            let color = self.glyphs[1].as_ref().unwrap_or(&self.blank);
                            Some(color.texture())
                        }
                    };
                    has_glyphs = !matches!(draw, Draw::Image { .. });
                    if let Some(texture) = texture {
                        // SAFETY: As above. The texture can be sampled as floats.
                        unsafe { encoder.setFragmentTexture_atIndex(Some(texture), 1) };
                    }
                    // SAFETY: `check_frame` made sure that the range is within
                    // `frame.instances`, which the buffer holds.
                    unsafe {
                        encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                            MTLPrimitiveType::TriangleStrip,
                            0,
                            4,
                            (range.end - range.start) as usize,
                            range.start as usize,
                        );
                    }
                }
                Draw::Video { video, rect, space } => {
                    let (Some(video), Some(pipeline)) =
                        (self.videos.get_mut(video), video_pipeline)
                    else {
                        continue;
                    };
                    if bound != Some(true) {
                        encoder.setRenderPipelineState(pipeline);
                        bound = Some(true);
                    }
                    let uniforms = VideoDraw {
                        rect: *rect,
                        size: video.size().map(|v| v as f32),
                        space: *space,
                        padding: 0,
                    };
                    set_vertex_bytes(&encoder, &uniforms, 1);
                    counts.bytes += size_of::<VideoDraw>() as u64;
                    let ([luma, chroma], keep) = video.planes(self.frame + 1);
                    if let Some(keep) = keep {
                        self.lent.0.push_back((self.frame + 1, keep.clone()));
                    }
                    // SAFETY: As above. The planes can be sampled as floats, and are not
                    // written before this frame has ended.
                    unsafe {
                        encoder.setFragmentTexture_atIndex(Some(luma), 0);
                        encoder.setFragmentTexture_atIndex(Some(chroma), 1);
                        encoder.drawPrimitives_vertexStart_vertexCount(
                            MTLPrimitiveType::TriangleStrip,
                            0,
                            4,
                        );
                    }
                }
            }
            counts.draws += 1;
        }
        encoder.endEncoding();
        Ok(())
    }
}

impl MetalScene {
    fn foreign(&self, metal: &Metal) -> bool {
        self.owner
            .as_ref()
            .is_some_and(|owner| !Arc::ptr_eq(owner, &metal.identity))
    }

    fn next(&self) -> usize {
        (self.newest + 1) % BUFFERS
    }
}

impl Backend for Metal {
    type Scene = MetalScene;
    type Target<'a> = MetalTarget<'a>;
    type Error = MetalError;

    fn ready(&mut self, scene: &mut MetalScene) -> bool {
        self.collect();
        // An error is reported by the next `draw`.
        scene.foreign(self)
            || self.error.is_some()
            || scene.slots[scene.next()].frame <= self.finished
    }
    fn set_glyphs(&mut self, size: u32, glyphs: &[GlyphUpload]) -> Result<(), MetalError> {
        let result = autoreleasepool(|_| self.write_glyphs(size, glyphs));
        if result.is_err() {
            self.glyph_size = 0;
            self.glyphs = [None, None];
        }
        result
    }
    fn draw(
        &mut self,
        scene: &mut MetalScene,
        frame: &Frame<'_>,
        target: MetalTarget<'_>,
    ) -> Result<Counts, MetalError> {
        // A different queue cannot interpret the submission numbers in these slots.
        if scene.foreign(self) {
            return Err(MetalError::InvalidTarget);
        }
        let result = autoreleasepool(|_| self.try_draw(scene, frame, target));
        scene.valid = result.is_ok();
        result
    }
    fn set_video(&mut self, video: VideoId, picture: &Nv12<'_>) -> Result<(), MetalError> {
        autoreleasepool(|_| {
            self.collect();
            match self.videos.get_mut(&video) {
                Some(video) => video.set(&self.device, picture, self.finished),
                None => {
                    let created = Video::new(&self.device, picture)?;
                    self.videos.insert(video, created);
                    Ok(())
                }
            }
        })
    }
    fn remove_video(&mut self, video: VideoId) {
        self.videos.remove(&video);
    }
}

fn bytes(range: &Range<u32>) -> Range<usize> {
    range.start as usize * INSTANCE..range.end as usize * INSTANCE
}

/// Puts the parts of `missed` that no write covers into `left`, in order and without overlap.
fn without(missed: &mut [Range<u32>], writes: &[crate::scene::Write], left: &mut Vec<Range<u32>>) {
    left.clear();
    if missed.is_empty() {
        return;
    }
    // Both are usually in order already, which the sort notices.
    missed.sort_by_key(|range| range.start);
    let mut written: Vec<Range<u32>> = (writes.iter())
        .map(|w| w.at..w.at + (w.data.end - w.data.start))
        .collect();
    written.sort_by_key(|range| range.start);
    let mut written = written.into_iter().peekable();
    let mut done = 0;
    for range in missed {
        let mut start = range.start.max(done);
        while start < range.end {
            while written.next_if(|w| w.end <= start).is_some() {}
            let end = match written.peek() {
                Some(w) if w.start <= start => {
                    start = w.end;
                    continue;
                }
                Some(w) => w.start.min(range.end),
                None => range.end,
            };
            match left.last_mut() {
                Some(last) if last.end == start => last.end = end,
                _ => left.push(start..end),
            }
            start = end;
        }
        done = done.max(range.end);
    }
}

fn check_target(
    device: &Device,
    frame: &Frame<'_>,
    target: &MetalTarget<'_>,
) -> Result<(), MetalError> {
    let texture = target.texture;
    let valid = [texture.width(), texture.height()] == frame.size.map(|v| v as usize)
        && texture.textureType() == MTLTextureType::Type2D
        && texture.usage().contains(MTLTextureUsage::RenderTarget)
        && std::ptr::eq(&*texture.device(), device);
    valid.then_some(()).ok_or(MetalError::InvalidTarget)
}
/// Everything that the GPU would read or write outside of a buffer or texture.
fn check_frame(frame: &Frame<'_>) -> Result<(), MetalError> {
    let writes = frame.writes.iter().all(|write| {
        let count = write.data.end.checked_sub(write.data.start);
        let end = count.and_then(|count| write.at.checked_add(count));
        end.is_some_and(|end| end <= frame.instances) && write.data.end as usize <= frame.data.len()
    });
    let draws = frame.draws.iter().all(|draw| match draw {
        Draw::Instances(range) => range.start <= range.end && range.end <= frame.instances,
        Draw::Video { .. } => true,
        Draw::Image {
            image,
            instances,
            levels,
        } => {
            !instances.is_empty()
                && instances.end <= frame.instances
                && image_levels_are_valid(image, levels)
        }
    });
    (writes && draws && spaces_are_valid(frame))
        .then_some(())
        .ok_or(MetalError::InvalidFrame)
}
fn check_glyphs(size: u32, glyphs: &[GlyphUpload]) -> Result<(), MetalError> {
    let valid = glyphs.iter().all(|glyph| {
        let [x, y, w, h] = glyph.rect;
        let texel = match glyph.texture {
            GlyphTexture::Mask => 1,
            GlyphTexture::Color => 4,
        };
        w > 0
            && h > 0
            && x.checked_add(w).is_some_and(|right| right <= size)
            && y.checked_add(h).is_some_and(|bottom| bottom <= size)
            && glyph.pixels.len() == w as usize * h as usize * texel
    });
    (valid && size <= 16384)
        .then_some(())
        .ok_or(MetalError::InvalidFrame)
}

/// A texture for the shaders to read, which is a view of a buffer.
fn linear_texture(
    buffer: &SharedBuffer,
    format: MTLPixelFormat,
    [width, height]: [usize; 2],
    offset: usize,
    stride: usize,
) -> Result<Texture, MetalError> {
    // SAFETY: Callers limit the size to 16384, which every Mac supports.
    let descriptor = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            format, width, height, false,
        )
    };
    descriptor.setStorageMode(MTLStorageMode::Shared);
    descriptor.setUsage(MTLTextureUsage::ShaderRead);
    let raw = buffer.raw();
    raw.newTextureWithDescriptor_offset_bytesPerRow(&descriptor, offset, stride)
        .ok_or(MetalError::OutOfMemory)
}

/// Compiles the shaders after some first lines.
fn library(
    device: &Device,
    first: &str,
) -> Result<Retained<ProtocolObject<dyn MTLLibrary>>, MetalError> {
    let source = NSString::from_str(&[first, include_str!("metal.metal")].concat());
    device
        .newLibraryWithSource_options_error(&source, None)
        .map_err(shader_error)
}
fn pipeline(
    device: &Device,
    library: &ProtocolObject<dyn MTLLibrary>,
    format: MTLPixelFormat,
    vertex: &str,
    fragment: &str,
    buffers: usize,
) -> Result<Pipeline, MetalError> {
    let function = |name: &str| -> Result<Retained<ProtocolObject<dyn MTLFunction>>, MetalError> {
        library
            .newFunctionWithName(&NSString::from_str(name))
            .ok_or_else(|| MetalError::Shader(format!("no function {name}")))
    };
    let descriptor = MTLRenderPipelineDescriptor::new();
    let (vertex, fragment) = (function(vertex)?, function(fragment)?);
    descriptor.setVertexFunction(Some(&vertex));
    descriptor.setFragmentFunction(Some(&fragment));
    for index in 0..buffers {
        // SAFETY: A stage has 31 buffers.
        let buffer = unsafe { descriptor.vertexBuffers().objectAtIndexedSubscript(index) };
        // Neither the CPU nor the GPU writes a buffer between the draw and its end.
        buffer.setMutability(MTLMutability::Immutable);
    }
    // SAFETY: A pipeline has eight attachments.
    let color = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
    color.setPixelFormat(format);
    color.setBlendingEnabled(true);
    color.setSourceRGBBlendFactor(MTLBlendFactor::One);
    color.setSourceAlphaBlendFactor(MTLBlendFactor::One);
    color.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    color.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    device
        .newRenderPipelineStateWithDescriptor_error(&descriptor)
        .map_err(shader_error)
}
fn shader_error(error: Retained<NSError>) -> MetalError {
    MetalError::Shader(error.localizedDescription().to_string())
}
fn set_vertex_bytes<T: bytemuck::Pod>(encoder: &Encoder, value: &T, index: usize) {
    // SAFETY: Metal copies the bytes before it returns. They are fewer than its limit of 4 KB.
    unsafe {
        encoder.setVertexBytes_length_atIndex(
            NonNull::from(value).cast::<c_void>(),
            size_of::<T>(),
            index,
        );
    }
}

#[cfg(test)]
#[path = "metal_tests.rs"]
mod tests;

#[test]
#[ignore = "requires a native GPU"]
fn backend_drop_finishes_outstanding_decoder_reads() {
    let mut metal = Metal::new().unwrap();
    let lease = Arc::new(());
    let size = [1024, 1024];
    let target = OffscreenTexture::new(&metal, size).unwrap();
    let mut scene = MetalScene::default();
    // Keep the submission busy long enough to observe premature teardown.
    let instance = Instance {
        rect: [0., 0., 1024., 1024.],
        color: crate::scene::Color::rgba(255, 255, 255, 128),
        space_kind: Instance::pack(0, crate::scene::Kind::Box),
        ..Instance::default()
    };
    let frame = Frame {
        size,
        scale_factor: 1.,
        background: [0.; 4],
        instances: 200,
        writes: &[crate::scene::Write {
            at: 0,
            data: 0..200,
        }],
        data: &[instance; 200],
        spaces: &[Space {
            offset: [0.; 2],
            scale: 1.,
            opacity: 1.,
            clip: [0., 0., 1024., 1024.],
        }],
        changed_spaces: std::slice::from_ref(&(0..1)),
        colors: Some(&[]),
        rounds: None,
        draws: &[Draw::Instances(0..200)],
    };
    metal.draw(&mut scene, &frame, target.target()).unwrap();
    metal.lent.0.push_back((metal.frame, lease.clone()));
    let last = metal.running.back().unwrap().clone();
    drop(metal);
    assert_eq!(Arc::strong_count(&lease), 1);
    assert_eq!(last.status(), MTLCommandBufferStatus::Completed);
}

#[cfg(all(test, feature = "native"))]
#[test]
#[ignore = "requires a native GPU"]
fn live_switch_prepares_metal_clips_off_thread() {
    for rounds in [false, true] {
        let prepared = std::thread::spawn(move || {
            Prepared::new(MTLPixelFormat::BGRA8Unorm_sRGB, rounds).unwrap()
        })
        .join()
        .unwrap();
        let metal = prepared.finish().unwrap();
        assert_eq!(metal.pipelines.len(), 1);
        assert_eq!(metal.pipelines[0].round[0].is_some(), rounds);
        assert_eq!(metal.round_library.is_some(), rounds);
    }
}
