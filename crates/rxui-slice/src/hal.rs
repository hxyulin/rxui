//! A trial backend on wgpu-hal, the layer below wgpu: Vulkan on Linux, and Metal on macOS.
//!
//! wgpu-hal checks nothing and tracks nothing. This module keeps resources alive, orders the
//! work of the GPU and compares ranges.
//!
//! If the CPU can write into all memory of the GPU, the instances are in three buffers there,
//! which are used in turn. A buffer then lacks the changes of the two frames before. The CPU
//! writes them again from a short log, and the GPU copies larger ones from the newest buffer.
//! The CPU never reads this memory, because that is slow. Otherwise the instances are in one
//! buffer, and the GPU copies each change from an upload buffer.
#![allow(unsafe_code)]

mod device;
mod offscreen;
mod upload;

use crate::{
    scene::{
        Backend, Counts, Draw, Frame, GlyphTexture, GlyphUpload, Instance, Nv12, Space, VideoId,
        Write,
    },
    webgpu_common::{
        Uniforms, VideoDraw, clear_color, frame_is_valid, glyphs_are_valid, picture_is_valid,
    },
};
use device::{Buffer, Commands, Encoder, Gpu, Group, RawBuffer, Texture, extent};
pub use offscreen::HalTexture;
use rustc_hash::FxHashMap;
use std::{borrow::Cow, collections::VecDeque, iter::once, num::NonZeroU64, ops::Range, rc::Rc};
use upload::{Place, Uploads};
use wgpu_hal::{self as hal, CommandEncoder as _, Device as _};
use wgpu_types::{self as wt, BufferUses, TextureUses};

#[cfg(target_os = "linux")]
type Api = hal::api::Vulkan;
#[cfg(target_os = "macos")]
type Api = hal::api::Metal;
type Pipeline = <Api as hal::Api>::RenderPipeline;

/// Frames that the GPU can have at the same time.
const BUFFERS: usize = 3;
/// Every device permits these offsets for tables.
const TABLE_ALIGNMENT: u64 = 256;
const INSTANCE: u64 = size_of::<Instance>() as u64;
/// Changes of a frame that are kept for the other buffers. The GPU copies larger ones.
const LOGGED: usize = 64 * 1024 / size_of::<Instance>();

/// Why the wgpu-hal backend could not draw.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HalError {
    /// There is no driver, or no device that can do what is needed.
    NoDevice,
    /// The shaders are not valid, or a pipeline could not be created.
    Shader(String),
    /// There is no memory for a buffer or a texture.
    OutOfMemory,
    /// The device is gone, or the driver failed. A new backend is needed.
    DeviceLost,
    /// The target has another size than the frame, or a size that is not supported.
    InvalidTarget,
    /// A range or a glyph of the frame is outside of its buffer or texture.
    InvalidFrame,
    /// After the start or an error, a frame needs the spaces and colors.
    IncompleteFrame,
    /// A picture has an odd or unsupported size, or planes of another size.
    InvalidPicture,
}
impl std::fmt::Display for HalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoDevice => f.write_str("no usable gpu device"),
            Self::Shader(message) => write!(f, "shader error: {message}"),
            Self::OutOfMemory => f.write_str("the gpu has no memory for a resource"),
            Self::DeviceLost => f.write_str("the gpu device is lost"),
            Self::InvalidTarget => f.write_str("target does not match the frame"),
            Self::InvalidFrame => f.write_str("frame has a range outside of its data"),
            Self::IncompleteFrame => f.write_str("first frame lacks the spaces or colors"),
            Self::InvalidPicture => f.write_str("video picture has an invalid size"),
        }
    }
}
impl std::error::Error for HalError {}
impl From<hal::DeviceError> for HalError {
    fn from(error: hal::DeviceError) -> Self {
        match error {
            hal::DeviceError::OutOfMemory => Self::OutOfMemory,
            hal::DeviceError::Lost | hal::DeviceError::Unexpected => Self::DeviceLost,
        }
    }
}

/// How changes of instances get into the memory of the GPU.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Memory {
    /// Directly if the CPU can reach all of that memory, and otherwise as [`Self::Upload`].
    #[default]
    Automatic,
    /// Through upload buffers.
    Upload,
}
/// Choices for [`Hal::new`].
#[derive(Clone, Debug, Default)]
pub struct HalOptions {
    /// A part of the name of the GPU. Without it, a discrete GPU is preferred.
    pub gpu: Option<String>,
    /// How changes get into the memory of the GPU.
    pub memory: Memory,
    /// Uses the validation layers of Vulkan, if they are installed. They report to `log`.
    pub validate: bool,
}

/// What a frame is drawn to.
#[derive(Clone, Copy, Debug)]
pub struct HalTarget<'a> {
    texture: &'a Texture,
}

/// The changes of one frame, for buffers that did not get them.
#[derive(Debug, Default)]
struct Log {
    writes: Vec<Write>,
    data: Vec<Instance>,
}
/// Uniforms, colors, spaces and draws of videos in one buffer.
#[derive(Debug)]
struct Tables {
    buffer: Buffer,
    /// Where colors, spaces and videos start, and the end.
    places: [u64; 4],
    group: Group,
}
/// The buffers of one frame.
#[derive(Debug, Default)]
struct Slot {
    /// Not used if changes go through upload buffers.
    instances: Option<Buffer>,
    /// How many frames of the scene `instances` has. Zero for a buffer without content.
    written: u64,
    tables: Option<Tables>,
    /// The version of the colors and spaces in `tables`.
    version: u64,
    /// The last frame that uses these buffers, or zero.
    frame: u64,
}

/// What the backend keeps of one window.
#[derive(Debug, Default)]
pub struct HalScene {
    slots: [Slot; BUFFERS],
    /// The slot of the last frame. Its instances are complete.
    newest: usize,
    /// The only buffer of instances if changes go through upload buffers.
    shared: Option<Buffer>,
    /// Whether the buffers hold what the core believes. Not at the start and after an error.
    valid: bool,
    /// Instances of the last frame.
    instances: u32,
    /// Frames of this scene so far.
    frames: u64,
    /// The changes of the last frames, the newest at the end.
    log: VecDeque<Log>,
    spaces: Vec<Space>,
    colors: Vec<[f32; 4]>,
    version: u64,
}
impl HalScene {
    fn next(&self) -> usize {
        (self.newest + 1) % BUFFERS
    }
}

/// What the GPU copies into the buffer of instances before it draws.
#[derive(Debug, Default)]
struct Copies {
    /// Regions from the newest buffer.
    from_newest: Vec<hal::BufferCopy>,
    /// Regions from a smaller buffer that this frame replaces.
    from_old: Option<(Buffer, Vec<hal::BufferCopy>)>,
    /// Regions from an upload buffer.
    uploaded: Option<(Place, Vec<hal::BufferCopy>)>,
}

#[derive(Debug)]
struct Pipelines {
    format: wt::TextureFormat,
    instances: Pipeline,
    video: Pipeline,
}
#[derive(Debug)]
struct Video {
    planes: [Texture; 2],
    group: Group,
    /// Whether the planes have no content yet.
    new: bool,
    /// A picture that no frame has copied yet.
    waiting: Option<[Place; 2]>,
}
#[derive(Debug)]
struct Glyphs {
    texture: Texture,
    waiting: Vec<(Place, [u32; 4])>,
}
/// An encoder with commands that a frame may still use.
#[derive(Debug)]
struct Used {
    frame: u64,
    encoder: Encoder,
    commands: Commands,
}
/// Commands that are not submitted yet.
struct Recording {
    encoder: Encoder,
}

/// Draws frames with wgpu-hal.
#[derive(Debug)]
pub struct Hal {
    /// After an error while recording, the state of the textures is not known.
    lost: bool,
    encoders: VecDeque<Used>,
    uploads: Uploads,
    glyphs: [Option<Glyphs>; 2],
    glyph_size: u32,
    glyph_group: Option<Group>,
    /// In place of a texture that has no content yet.
    blank: Texture,
    videos: FxHashMap<VideoId, Video>,
    fixed: Fixed,
    gpu: Rc<Gpu>,
}
/// What stays the same until the backend ends.
#[derive(Debug)]
struct Fixed {
    pipelines: Vec<Pipelines>,
    /// These are `None` only while this is dropped.
    shader: Option<<Api as hal::Api>::ShaderModule>,
    pipeline_layout: Option<<Api as hal::Api>::PipelineLayout>,
    sampler: Option<<Api as hal::Api>::Sampler>,
    gpu: Rc<Gpu>,
}

impl Fixed {
    fn new(gpu: &Rc<Gpu>) -> Result<Self, HalError> {
        // From here on, `drop` frees what was created before an error.
        let mut fixed = Self {
            pipelines: Vec::new(),
            shader: None,
            pipeline_layout: None,
            sampler: None,
            gpu: gpu.clone(),
        };
        let device = &gpu.device;
        let shader = hal::ShaderInput::Naga(shader()?);
        let descriptor = hal::ShaderModuleDescriptor {
            label: None,
            // The shader itself compares each index with the length of its table.
            runtime_checks: wt::ShaderRuntimeChecks::unchecked(),
        };
        // SAFETY: naga has validated the module.
        let shader = unsafe { device.create_shader_module(&descriptor, shader) }
            .map_err(|error| HalError::Shader(error.to_string()))?;
        fixed.shader = Some(shader);

        let descriptor = hal::PipelineLayoutDescriptor {
            label: None,
            flags: hal::PipelineLayoutFlags::empty(),
            bind_group_layouts: &[Some(&gpu.layouts[0]), Some(&gpu.layouts[1])],
            immediate_size: 0,
        };
        // SAFETY: The layouts belong to this device.
        let layout = unsafe { device.create_pipeline_layout(&descriptor) }?;
        fixed.pipeline_layout = Some(layout);
        let descriptor = hal::SamplerDescriptor {
            label: None,
            address_modes: [wt::AddressMode::ClampToEdge; 3],
            mag_filter: wt::FilterMode::Linear,
            min_filter: wt::FilterMode::Linear,
            mipmap_filter: wt::MipmapFilterMode::Nearest,
            lod_clamp: 0. ..32.,
            compare: None,
            anisotropy_clamp: 1,
            border_color: None,
        };
        // SAFETY: Every device supports these values.
        fixed.sampler = Some(unsafe { device.create_sampler(&descriptor) }?);
        Ok(fixed)
    }
    fn layout(&self) -> &<Api as hal::Api>::PipelineLayout {
        self.pipeline_layout.as_ref().expect("created by `new`")
    }
    /// The index of the pipelines for a format.
    fn pipelines(&mut self, format: wt::TextureFormat) -> Result<usize, HalError> {
        if let Some(index) = self.pipelines.iter().position(|p| p.format == format) {
            return Ok(index);
        }
        use wt::VertexFormat::{Float32, Float32x2, Float32x4, Uint32, Uint32x2};
        let instances = self.pipeline(
            format,
            ["instance_vertex", "instance_fragment"],
            INSTANCE,
            &[Float32x4, Float32x4, Uint32x2, Float32, Uint32],
        )?;
        let video = self.pipeline(
            format,
            ["video_vertex", "video_fragment"],
            size_of::<VideoDraw>() as u64,
            &[Float32x4, Float32x2, Uint32],
        );
        let video = match video {
            Ok(video) => video,
            Err(error) => {
                // SAFETY: No frame has used the pipeline.
                unsafe { self.gpu.device.destroy_render_pipeline(instances) };
                return Err(error);
            }
        };
        self.pipelines.push(Pipelines {
            format,
            instances,
            video,
        });
        Ok(self.pipelines.len() - 1)
    }
    fn pipeline(
        &self,
        format: wt::TextureFormat,
        [vertex, fragment]: [&str; 2],
        stride: u64,
        inputs: &[wt::VertexFormat],
    ) -> Result<Pipeline, HalError> {
        let mut offset = 0;
        let attributes: Vec<_> = (inputs.iter().zip(0..))
            .map(|(&format, shader_location)| {
                let attribute = wt::VertexAttribute {
                    format,
                    offset,
                    shader_location,
                };
                offset += format.size();
                attribute
            })
            .collect();
        let constants = Default::default();
        let stage = |entry_point| hal::ProgrammableStage {
            module: self.shader.as_ref().expect("created by `new`"),
            entry_point,
            constants: &constants,
            zero_initialize_workgroup_memory: false,
        };
        let descriptor = hal::RenderPipelineDescriptor {
            label: None,
            layout: self.layout(),
            vertex_processor: hal::VertexProcessor::Standard {
                vertex_buffers: &[Some(hal::VertexBufferLayout {
                    array_stride: stride,
                    step_mode: wt::VertexStepMode::Instance,
                    attributes: &attributes,
                })],
                vertex_stage: stage(vertex),
            },
            primitive: wt::PrimitiveState {
                topology: wt::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment_stage: Some(stage(fragment)),
            color_targets: &[Some(wt::ColorTargetState {
                format,
                blend: Some(wt::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wt::ColorWrites::ALL,
            })],
            multiview_mask: None,
            cache: None,
        };
        // SAFETY: The layout has all bindings of the shader, and the attributes all inputs.
        unsafe { self.gpu.device.create_render_pipeline(&descriptor) }
            .map_err(|error| HalError::Shader(error.to_string()))
    }
    fn bind_textures(&self, textures: [&Texture; 2]) -> Result<Group, HalError> {
        let textures = textures.map(|texture| hal::TextureBinding {
            view: texture.view(),
            usage: TextureUses::RESOURCE,
        });
        let entry = |index| hal::BindGroupEntry {
            binding: index,
            resource_index: index,
            count: 1,
        };
        let descriptor = hal::BindGroupDescriptor {
            label: None,
            layout: &self.gpu.layouts[1],
            buffers: &[],
            samplers: &[],
            textures: &textures,
            entries: &[entry(0), entry(1)],
            acceleration_structures: &[],
            external_textures: &[],
        };
        // SAFETY: The entries match the layout. Both textures can be sampled as floats.
        let raw = unsafe { self.gpu.device.create_bind_group(&descriptor) }?;
        Ok(Group::new(&self.gpu, raw))
    }
    /// Creates a buffer for these lengths in bytes of colors, spaces and videos.
    fn tables(&self, lengths: [u64; 3]) -> Result<Tables, HalError> {
        // A binding needs at least one entry.
        let lengths = lengths.map(|len| len.max(size_of::<Space>() as u64));
        let mut places = [TABLE_ALIGNMENT; 4];
        for (index, len) in lengths.into_iter().enumerate() {
            places[index + 1] = places[index] + len.next_multiple_of(TABLE_ALIGNMENT);
        }
        let usage = BufferUses::MAP_WRITE
            | BufferUses::UNIFORM
            | BufferUses::STORAGE_READ_ONLY
            | BufferUses::VERTEX;
        let buffer = Buffer::new(&self.gpu, places[3], usage)?;
        let binding = |range: Range<u64>| {
            let size = NonZeroU64::new(range.end - range.start).expect("not empty");
            // The range is inside of the buffer, as `places` are.
            hal::BufferBinding::new_unchecked(buffer.raw(), range.start, size)
        };
        let entry = |binding, resource_index| hal::BindGroupEntry {
            binding,
            resource_index,
            count: 1,
        };
        let descriptor = hal::BindGroupDescriptor {
            label: None,
            layout: &self.gpu.layouts[0],
            buffers: &[
                binding(0..size_of::<Uniforms>() as u64),
                binding(places[1]..places[2]),
                binding(places[0]..places[1]),
            ],
            samplers: &[self.sampler.as_ref().expect("created by `new`")],
            textures: &[],
            entries: &[entry(0, 0), entry(1, 1), entry(2, 2), entry(3, 0)],
            acceleration_structures: &[],
            external_textures: &[],
        };
        // SAFETY: The entries match the layout, and the offsets have the alignment that every
        // device accepts.
        let raw = unsafe { self.gpu.device.create_bind_group(&descriptor) }?;
        Ok(Tables {
            group: Group::new(&self.gpu, raw),
            buffer,
            places,
        })
    }
}
impl Drop for Fixed {
    fn drop(&mut self) {
        // After an error the device is lost, and runs nothing.
        let _ = self.gpu.wait_for(self.gpu.submitted());
        let device = &self.gpu.device;
        // SAFETY: All of these belong to the device, and no frame runs. Groups that still exist
        // are not used any more, and only need their own layout, which `gpu` keeps.
        unsafe {
            for pipelines in self.pipelines.drain(..) {
                device.destroy_render_pipeline(pipelines.instances);
                device.destroy_render_pipeline(pipelines.video);
            }
            if let Some(layout) = self.pipeline_layout.take() {
                device.destroy_pipeline_layout(layout);
            }
            if let Some(sampler) = self.sampler.take() {
                device.destroy_sampler(sampler);
            }
            if let Some(shader) = self.shader.take() {
                device.destroy_shader_module(shader);
            }
        }
    }
}
impl Drop for Hal {
    fn drop(&mut self) {
        // The encoders end before `fixed`, so no frame may run here. An error means that the
        // device is lost, and then nothing runs.
        let _ = self.gpu.wait_for(self.gpu.submitted());
    }
}

/// The shader of the wgpu backend.
fn shader() -> Result<hal::NagaShader, HalError> {
    let source = include_str!("webgpu.wgsl");
    let module = naga::front::wgsl::parse_str(source)
        .map_err(|error| HalError::Shader(error.emit_to_string(source)))?;
    let (flags, capabilities) = (
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    );
    let info = naga::valid::Validator::new(flags, capabilities)
        .validate(&module)
        .map_err(|error| HalError::Shader(error.to_string()))?;
    Ok(hal::NagaShader {
        module: Cow::Owned(module),
        info,
        debug_source: None,
    })
}

impl Hal {
    /// Opens a GPU and compiles the shaders.
    ///
    /// # Errors
    ///
    /// Fails if there is no GPU with this name or if it cannot run the shaders.
    pub fn new(options: &HalOptions) -> Result<Self, HalError> {
        let gpu = Gpu::new(options)?;
        let fixed = Fixed::new(&gpu)?;
        let blank = glyph_texture(&gpu, wt::TextureFormat::R8Unorm, 1)?;
        let mut hal = Self {
            lost: false,
            encoders: VecDeque::new(),
            uploads: Uploads::default(),
            glyphs: [None, None],
            glyph_size: 0,
            glyph_group: None,
            blank,
            videos: FxHashMap::default(),
            fixed,
            gpu,
        };
        hal.clear_blank()?;
        Ok(hal)
    }
    /// The name of the GPU.
    pub fn name(&self) -> &str {
        &self.gpu.info.name
    }
    /// Whether changes are written directly into the memory of the GPU.
    pub fn writes_directly(&self) -> bool {
        self.gpu.direct
    }
    /// Creates the pipelines for the format of a target, which the first frame would do
    /// otherwise.
    ///
    /// # Errors
    ///
    /// Fails if the driver cannot create the pipelines.
    pub fn prepare(&mut self, target: HalTarget<'_>) -> Result<(), HalError> {
        self.fixed.pipelines(target.texture.format).map(drop)
    }
    /// Waits for all frames. Tests and measurements need it, a window does not.
    ///
    /// # Errors
    ///
    /// Fails if the device is lost.
    pub fn wait(&mut self) -> Result<(), HalError> {
        self.gpu.wait_for(self.gpu.submitted())
    }

    fn begin(&mut self) -> Result<Recording, HalError> {
        if self.lost {
            return Err(HalError::DeviceLost);
        }
        let finished = self.gpu.finished();
        let mut encoder = match self.encoders.pop_front_if(|used| used.frame <= finished) {
            Some(mut used) => {
                // SAFETY: The commands are from this encoder, and their frame has ended.
                unsafe { used.encoder.reset_all(once(used.commands)) };
                used.encoder
            }
            None => self.gpu.encoder()?,
        };
        // SAFETY: The encoder does not record.
        unsafe { encoder.begin_encoding(None) }?;
        Ok(Recording { encoder })
    }
    /// Submits commands and returns the number of their frame.
    fn end(&mut self, mut recording: Recording) -> Result<u64, HalError> {
        // SAFETY: The encoder records, and no pass is open.
        let commands = unsafe { recording.encoder.end_encoding() }.map_err(HalError::from);
        let submitted = commands.and_then(|commands| {
            // SAFETY: `encoders` keeps the commands until the frame has ended. Resources of this
            // module end only after the frames that can use them.
            let frame = unsafe { self.gpu.submit(&commands) }?;
            Ok((commands, frame))
        });
        match submitted {
            Ok((commands, frame)) => {
                self.encoders.push_back(Used {
                    frame,
                    encoder: recording.encoder,
                    commands,
                });
                Ok(frame)
            }
            Err(error) => {
                self.lost = true;
                Err(error)
            }
        }
    }
    fn clear_blank(&mut self) -> Result<(), HalError> {
        let mut recording = self.begin()?;
        record_clear(&mut recording.encoder, &self.blank, TextureUses::RESOURCE)?;
        self.end(recording).map(drop)
    }
    /// Fills a new texture with zeros, and leaves it for `usage`.
    fn clear(&mut self, texture: &Texture, usage: TextureUses) -> Result<(), HalError> {
        let mut recording = self.begin()?;
        record_clear(&mut recording.encoder, texture, usage)?;
        self.end(recording).map(drop)
    }

    fn try_draw(
        &mut self,
        scene: &mut HalScene,
        frame: &Frame<'_>,
        target: &Texture,
    ) -> Result<Counts, HalError> {
        if self.lost {
            return Err(HalError::DeviceLost);
        }
        self.gpu.collect()?;
        if target.size != frame.size || !Rc::ptr_eq(&self.gpu, target.gpu()) {
            return Err(HalError::InvalidTarget);
        }
        if !frame_is_valid(frame) {
            return Err(HalError::InvalidFrame);
        }
        if !scene.valid {
            if frame.spaces.is_none() || frame.colors.is_none() {
                return Err(HalError::IncompleteFrame);
            }
            // The old buffers end after their frames.
            *scene = HalScene::default();
        }
        let pipelines = self.fixed.pipelines(target.format)?;
        if self.glyph_group.is_none() {
            let textures = (self.glyphs.each_ref())
                .map(|glyphs| glyphs.as_ref().map_or(&self.blank, |g| &g.texture));
            self.glyph_group = Some(self.fixed.bind_textures(textures)?);
        }
        let next = scene.next();
        // Only if the caller did not ask `ready`.
        self.gpu.wait_for(scene.slots[next].frame)?;
        let mut counts = Counts::default();
        let copies = match self.gpu.direct {
            true => self.write_instances(scene, next, frame, &mut counts)?,
            false => self.upload_instances(scene, frame, &mut counts)?,
        };
        self.write_tables(scene, next, frame, &mut counts)?;

        let mut recording = self.begin()?;
        let recorded = self.record(
            &mut recording.encoder,
            scene,
            next,
            frame,
            target,
            pipelines,
            &copies,
            &mut counts,
        );
        if let Err(error) = recorded {
            self.lost = true;
            return Err(error);
        }
        let number = self.end(recording)?;
        self.uploads.submitted(number);
        for glyphs in self.glyphs.iter_mut().flatten() {
            glyphs.waiting.clear();
        }
        for video in self.videos.values_mut() {
            if video.waiting.take().is_some() {
                video.new = false;
            }
        }
        scene.slots[next].frame = number;
        scene.newest = next;
        scene.instances = frame.instances;
        scene.valid = true;
        Ok(counts)
    }

    /// Writes the changes, and those that the buffer of this slot missed, into GPU memory.
    fn write_instances(
        &mut self,
        scene: &mut HalScene,
        next: usize,
        frame: &Frame<'_>,
        counts: &mut Counts,
    ) -> Result<Copies, HalError> {
        let slot = &mut scene.slots[next];
        let needed = u64::from(frame.instances) * INSTANCE;
        if slot.instances.as_ref().is_none_or(|b| b.len() < needed) {
            let old = slot.instances.as_ref().map_or(0, Buffer::len);
            let usage = BufferUses::MAP_WRITE
                | BufferUses::VERTEX
                | BufferUses::COPY_SRC
                | BufferUses::COPY_DST;
            slot.instances = Some(Buffer::new(&self.gpu, with_room(needed, old), usage)?);
            slot.written = 0;
        }
        let buffer = slot.instances.as_mut().expect("created above");
        let kept = scene.instances.min(frame.instances);
        let mut copies = Copies::default();
        let missed = (scene.frames - slot.written) as usize;
        if slot.written > 0 && missed <= scene.log.len() {
            for log in scene.log.range(scene.log.len() - missed..) {
                for write in &log.writes {
                    // Later frames can have fewer instances, and this buffer less room.
                    let count = write.data.end - write.data.start;
                    let count = count.min(kept.saturating_sub(write.at));
                    if count == 0 {
                        continue;
                    }
                    let start = write.data.start as usize;
                    let data = bytemuck::cast_slice(&log.data[start..start + count as usize]);
                    // SAFETY: `try_draw` waited for the last frame of this slot.
                    unsafe { buffer.write(u64::from(write.at) * INSTANCE, data) };
                    counts.bytes += data.len() as u64;
                }
            }
        } else {
            copies.from_newest = without(kept, frame.writes);
        }
        for write in frame.writes {
            let data = &frame.data[write.data.start as usize..write.data.end as usize];
            let data: &[u8] = bytemuck::cast_slice(data);
            // SAFETY: As above. The copies of the GPU leave these ranges out.
            unsafe { buffer.write(u64::from(write.at) * INSTANCE, data) };
            counts.bytes += data.len() as u64;
            counts.instances += write.data.end - write.data.start;
        }
        counts.bytes += copied(&copies.from_newest);
        scene.frames += 1;
        slot.written = scene.frames;
        if counts.instances as usize > LOGGED {
            scene.log.clear();
        } else {
            let mut log = match scene.log.len() < BUFFERS - 1 {
                true => Log::default(),
                false => scene.log.pop_front().unwrap_or_default(),
            };
            log.writes.clear();
            log.data.clear();
            for write in frame.writes {
                let start = log.data.len() as u32;
                let data = write.data.start as usize..write.data.end as usize;
                log.data.extend_from_slice(&frame.data[data]);
                log.writes.push(Write {
                    at: write.at,
                    data: start..log.data.len() as u32,
                });
            }
            scene.log.push_back(log);
        }
        Ok(copies)
    }
    /// Puts the changes into an upload buffer.
    fn upload_instances(
        &mut self,
        scene: &mut HalScene,
        frame: &Frame<'_>,
        counts: &mut Counts,
    ) -> Result<Copies, HalError> {
        let needed = u64::from(frame.instances) * INSTANCE;
        let mut copies = Copies::default();
        if scene.shared.as_ref().is_none_or(|b| b.len() < needed) {
            let old = scene.shared.as_ref().map_or(0, Buffer::len);
            let usage = BufferUses::VERTEX | BufferUses::COPY_SRC | BufferUses::COPY_DST;
            let new = Buffer::new(&self.gpu, with_room(needed, old), usage)?;
            if let Some(old) = scene.shared.replace(new) {
                let regions = without(scene.instances.min(frame.instances), frame.writes);
                counts.bytes += copied(&regions);
                copies.from_old = Some((old, regions));
            }
        }
        let count: u32 = (frame.writes.iter())
            .map(|write| write.data.end - write.data.start)
            .sum();
        if count == 0 {
            return Ok(copies);
        }
        let place = (self.uploads).reserve(&self.gpu, u64::from(count) * INSTANCE)?;
        let mut regions: Vec<hal::BufferCopy> = Vec::with_capacity(frame.writes.len());
        let mut done = 0;
        for write in frame.writes {
            let data = &frame.data[write.data.start as usize..write.data.end as usize];
            let data: &[u8] = bytemuck::cast_slice(data);
            let Some(size) = NonZeroU64::new(data.len() as u64) else {
                continue;
            };
            self.uploads.write(place, done, data);
            let to = u64::from(write.at) * INSTANCE;
            match regions.last_mut() {
                Some(last) if last.dst_offset + last.size.get() == to => {
                    last.size = last.size.saturating_add(size.get());
                }
                _ => regions.push(hal::BufferCopy {
                    src_offset: place.offset + done,
                    dst_offset: to,
                    size,
                }),
            }
            done += size.get();
        }
        counts.instances = count;
        counts.bytes += done;
        copies.uploaded = Some((place, regions));
        Ok(copies)
    }
    fn write_tables(
        &mut self,
        scene: &mut HalScene,
        next: usize,
        frame: &Frame<'_>,
        counts: &mut Counts,
    ) -> Result<(), HalError> {
        if let Some(spaces) = frame.spaces {
            scene.spaces.clear();
            scene.spaces.extend_from_slice(spaces);
        }
        if let Some(colors) = frame.colors {
            scene.colors.clear();
            scene.colors.extend_from_slice(colors);
        }
        if frame.spaces.is_some() || frame.colors.is_some() {
            scene.version += 1;
        }
        let videos = (frame.draws.iter())
            .filter(|draw| matches!(draw, Draw::Video { .. }))
            .count();
        let colors: &[u8] = bytemuck::cast_slice(&scene.colors);
        let spaces: &[u8] = bytemuck::cast_slice(&scene.spaces);
        let lengths = [
            colors.len() as u64,
            spaces.len() as u64,
            (videos * size_of::<VideoDraw>()) as u64,
        ];
        let slot = &mut scene.slots[next];
        let fits = |tables: &Tables| {
            let room = tables.places.windows(2).map(|w| w[1] - w[0]);
            room.zip(lengths).all(|(room, len)| len <= room)
        };
        if !slot.tables.as_ref().is_some_and(fits) {
            slot.tables = Some(self.fixed.tables(lengths)?);
            slot.version = 0;
        }
        let tables = slot.tables.as_mut().expect("created above");
        let uniforms = Uniforms {
            size: frame.size.map(|v| v as f32),
            scale: frame.scale_factor,
            texture: self.glyph_size.max(1) as f32,
            spaces: scene.spaces.len() as u32,
            colors: scene.colors.len() as u32,
            padding: [0; 2],
        };
        let [colors_at, spaces_at, mut video_at, _] = tables.places;
        let mut write = |at, bytes: &[u8]| {
            // SAFETY: `try_draw` waited for the last frame of this slot.
            unsafe { tables.buffer.write(at, bytes) };
            counts.bytes += bytes.len() as u64;
        };
        write(0, bytemuck::bytes_of(&uniforms));
        if slot.version != scene.version {
            write(colors_at, colors);
            write(spaces_at, spaces);
            slot.version = scene.version;
        }
        for draw in frame.draws {
            if let Draw::Video { video, rect, space } = draw
                && let Some(video) = self.videos.get(video)
            {
                let draw = VideoDraw {
                    rect: *rect,
                    size: video.planes[0].size.map(|v| v as f32),
                    space: *space,
                    padding: 0,
                };
                write(video_at, bytemuck::bytes_of(&draw));
                video_at += size_of::<VideoDraw>() as u64;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments, reason = "the parts of one frame")]
    fn record(
        &self,
        encoder: &mut Encoder,
        scene: &HalScene,
        next: usize,
        frame: &Frame<'_>,
        target: &Texture,
        pipelines: usize,
        copies: &Copies,
        counts: &mut Counts,
    ) -> Result<(), HalError> {
        let slot = &scene.slots[next];
        let instances = match self.gpu.direct {
            true => &slot.instances,
            false => &scene.shared,
        };
        let (Some(instances), Some(tables)) = (instances, &slot.tables) else {
            return Err(HalError::IncompleteFrame);
        };
        self.record_textures(encoder);
        let newest = scene.slots[scene.newest].instances.as_ref();
        self.record_copies(encoder, copies, instances, newest);
        let attachments = attachment(target, clear_color(frame.background));
        // The whole target is cleared, so its old content does not matter.
        let barrier = texture_barrier(
            target,
            TextureUses::UNINITIALIZED,
            TextureUses::COLOR_TARGET,
        );
        let pipelines = &self.fixed.pipelines[pipelines];
        let layout = self.fixed.layout();
        // SAFETY: The encoder records and no pass is open. The formats of target and pipelines
        // are equal.
        unsafe {
            encoder.transition_textures(once(barrier));
            encoder.begin_render_pass(&pass(target, &attachments))?;
        }
        let mut bound = None;
        let mut videos = 0;
        for draw in frame.draws {
            match draw {
                Draw::Instances(range) => {
                    if range.is_empty() {
                        continue;
                    }
                    // SAFETY: A pass is open. `frame_is_valid` made sure that the range is
                    // within `frame.instances`, which the buffer holds. All resources end only
                    // after this frame.
                    unsafe {
                        if bound != Some(false) {
                            encoder.set_render_pipeline(&pipelines.instances);
                            if bound.is_none() {
                                encoder.set_bind_group(layout, 0, tables.group.raw(), &[]);
                            }
                            let group = self.glyph_group.as_ref().expect("created before");
                            encoder.set_bind_group(layout, 1, group.raw(), &[]);
                            encoder.set_vertex_buffer(0, all(instances, 0));
                            bound = Some(false);
                        }
                        encoder.draw(0, 4, range.start, range.end - range.start);
                    }
                }
                Draw::Video { video, .. } => {
                    let Some(video) = self.videos.get(video) else {
                        continue;
                    };
                    // SAFETY: As above. `write_tables` wrote an entry for each of these draws.
                    unsafe {
                        if bound != Some(true) {
                            encoder.set_render_pipeline(&pipelines.video);
                            if bound.is_none() {
                                encoder.set_bind_group(layout, 0, tables.group.raw(), &[]);
                            }
                            encoder.set_vertex_buffer(0, all(&tables.buffer, tables.places[2]));
                            bound = Some(true);
                        }
                        encoder.set_bind_group(layout, 1, video.group.raw(), &[]);
                        encoder.draw(0, 4, videos, 1);
                    }
                    videos += 1;
                }
            }
            counts.draws += 1;
        }
        // SAFETY: The pass is open.
        unsafe { encoder.end_render_pass() };
        Ok(())
    }
    /// Copies glyphs and pictures that no frame has copied yet.
    fn record_textures(&self, encoder: &mut Encoder) {
        let glyphs = || (self.glyphs.iter().flatten()).filter(|g| !g.waiting.is_empty());
        let videos = || (self.videos.values()).filter_map(|v| Some((v, v.waiting?)));
        if glyphs().next().is_none() && videos().next().is_none() {
            return;
        }
        let (read, write) = (TextureUses::RESOURCE, TextureUses::COPY_DST);
        // SAFETY: The encoder records and no pass is open. Textures are `RESOURCE` between
        // frames, or new. `write_glyphs` and `set_video` compared all sizes, and the places are
        // of this frame.
        unsafe {
            let before = (glyphs().map(|g| texture_barrier(&g.texture, read, write))).chain(
                videos().flat_map(|(video, _)| {
                    let from = match video.new {
                        true => TextureUses::UNINITIALIZED,
                        false => read,
                    };
                    (video.planes.iter()).map(move |plane| texture_barrier(plane, from, write))
                }),
            );
            encoder.transition_textures(before);
            for glyphs in glyphs() {
                let same_chunk =
                    |a: &(Place, [u32; 4]), b: &(Place, [u32; 4])| a.0.chunk == b.0.chunk;
                for run in glyphs.waiting.chunk_by(same_chunk) {
                    let regions = (run.iter())
                        .map(|(place, rect)| texture_copy(&glyphs.texture, *place, *rect));
                    let source = self.uploads.raw(run[0].0.chunk);
                    encoder.copy_buffer_to_texture(source, glyphs.texture.raw(), regions);
                }
            }
            for (video, places) in videos() {
                for (plane, place) in video.planes.iter().zip(places) {
                    let [width, height] = plane.size;
                    let region = texture_copy(plane, place, [0, 0, width, height]);
                    let source = self.uploads.raw(place.chunk);
                    encoder.copy_buffer_to_texture(source, plane.raw(), once(region));
                }
            }
            let after = (glyphs().map(|g| texture_barrier(&g.texture, write, read))).chain(
                videos().flat_map(|(video, _)| {
                    (video.planes.iter()).map(move |plane| texture_barrier(plane, write, read))
                }),
            );
            encoder.transition_textures(after);
        }
    }
    fn record_copies(
        &self,
        encoder: &mut Encoder,
        copies: &Copies,
        to: &Buffer,
        newest: Option<&Buffer>,
    ) {
        let from_newest = newest.map(|newest| (newest.raw(), &copies.from_newest));
        let from_old = (copies.from_old.as_ref()).map(|(old, regions)| (old.raw(), regions));
        let uploaded = (copies.uploaded.as_ref())
            .map(|(place, regions)| (self.uploads.raw(place.chunk), regions));
        let all: [Option<(&RawBuffer, &Vec<hal::BufferCopy>)>; 3] =
            [from_newest, from_old, uploaded];
        let all = || (all.iter().flatten()).filter(|(_, regions)| !regions.is_empty());
        if all().next().is_none() {
            return;
        }
        let read = BufferUses::VERTEX | BufferUses::COPY_SRC;
        let barrier = |from, to_usage| hal::BufferBarrier {
            buffer: to.raw(),
            usage: hal::StateTransition { from, to: to_usage },
        };
        // SAFETY: The encoder records and no pass is open. No region is outside of its buffers,
        // and none overlaps another one in the target. The last barrier of each buffer makes
        // it readable also as a source of the next frames.
        unsafe {
            encoder.transition_buffers(once(barrier(read, BufferUses::COPY_DST)));
            for (from, regions) in all() {
                encoder.copy_buffer_to_buffer(from, to.raw(), regions.iter().copied());
            }
            encoder.transition_buffers(once(barrier(BufferUses::COPY_DST, read)));
        }
    }

    fn write_glyphs(&mut self, size: u32, glyphs: &[GlyphUpload]) -> Result<(), HalError> {
        if !glyphs_are_valid(size, glyphs, self.gpu.texture_limit) {
            return Err(HalError::InvalidFrame);
        }
        if size != self.glyph_size {
            // Running frames keep the old textures.
            self.glyph_size = size;
            self.glyphs = [None, None];
            self.glyph_group = None;
        }
        for upload in glyphs {
            let (index, format) = match upload.texture {
                GlyphTexture::Mask => (0, wt::TextureFormat::R8Unorm),
                GlyphTexture::Color => (1, wt::TextureFormat::Rgba8UnormSrgb),
            };
            if self.glyphs[index].is_none() {
                let texture = glyph_texture(&self.gpu, format, size)?;
                self.clear(&texture, TextureUses::RESOURCE)?;
                self.glyphs[index] = Some(Glyphs {
                    texture,
                    waiting: Vec::new(),
                });
                self.glyph_group = None;
            }
            let place = (self.uploads).reserve(&self.gpu, upload.pixels.len() as u64)?;
            self.uploads.write(place, 0, &upload.pixels);
            if let Some(glyphs) = &mut self.glyphs[index] {
                glyphs.waiting.push((place, upload.rect));
            }
        }
        Ok(())
    }
}

impl Backend for Hal {
    type Scene = HalScene;
    type Target<'a> = HalTarget<'a>;
    type Error = HalError;

    fn ready(&mut self, scene: &mut HalScene) -> bool {
        // An error is reported by the next `draw`.
        self.lost
            || self.gpu.collect().is_err()
            || scene.slots[scene.next()].frame <= self.gpu.finished()
    }
    fn set_glyphs(&mut self, size: u32, glyphs: &[GlyphUpload]) -> Result<(), HalError> {
        let result = self.write_glyphs(size, glyphs);
        if result.is_err() {
            self.glyph_size = 0;
            self.glyphs = [None, None];
            self.glyph_group = None;
        }
        result
    }
    fn draw(
        &mut self,
        scene: &mut HalScene,
        frame: &Frame<'_>,
        target: HalTarget<'_>,
    ) -> Result<Counts, HalError> {
        let result = self.try_draw(scene, frame, target.texture);
        scene.valid = result.is_ok();
        result
    }
    fn set_video(&mut self, video: VideoId, picture: &Nv12<'_>) -> Result<(), HalError> {
        if !picture_is_valid(picture, self.gpu.texture_limit) {
            return Err(HalError::InvalidPicture);
        }
        self.gpu.collect()?;
        let [width, height] = picture.size;
        let same = |video: &Video| video.planes[0].size == picture.size;
        if !self.videos.get(&video).is_some_and(same) {
            let usage = TextureUses::RESOURCE | TextureUses::COPY_DST;
            let plane = |format, size| Texture::new(&self.gpu, format, size, usage);
            let planes = [
                plane(wt::TextureFormat::R8Unorm, [width, height])?,
                plane(wt::TextureFormat::Rg8Unorm, [width / 2, height / 2])?,
            ];
            let group = self.fixed.bind_textures(planes.each_ref())?;
            let created = Video {
                planes,
                group,
                new: true,
                waiting: None,
            };
            self.videos.insert(video, created);
        }
        let video = self.videos.get_mut(&video).expect("inserted above");
        let planes = [picture.luma, picture.chroma];
        // A picture that no frame has copied is replaced in its place.
        let places = match video.waiting {
            Some(places) => places,
            None => {
                let mut reserve =
                    |plane: &[u8]| self.uploads.reserve(&self.gpu, plane.len() as u64);
                [reserve(planes[0])?, reserve(planes[1])?]
            }
        };
        for (place, plane) in places.into_iter().zip(planes) {
            self.uploads.write(place, 0, plane);
        }
        video.waiting = Some(places);
        Ok(())
    }
}

/// A new size of a buffer, with room for half as much again as the old one.
fn with_room(needed: u64, old: u64) -> u64 {
    needed.max((old / 2 * 3).next_multiple_of(INSTANCE))
}
fn copied(regions: &[hal::BufferCopy]) -> u64 {
    regions.iter().map(|region| region.size.get()).sum()
}
/// The parts of the first `count` instances that no write covers, at the same place in both
/// buffers.
fn without(count: u32, writes: &[Write]) -> Vec<hal::BufferCopy> {
    let mut written: Vec<Range<u32>> = (writes.iter())
        .map(|w| w.at..w.at + (w.data.end - w.data.start))
        .collect();
    // They are usually in order already, which the sort notices.
    written.sort_by_key(|range| range.start);
    let mut left = Vec::new();
    let mut start = 0;
    for range in written.into_iter().chain(once(count..count)) {
        let end = range.start.min(count);
        if let Some(size) = NonZeroU64::new(u64::from(end.saturating_sub(start)) * INSTANCE) {
            let offset = u64::from(start) * INSTANCE;
            left.push(hal::BufferCopy {
                src_offset: offset,
                dst_offset: offset,
                size,
            });
        }
        start = start.max(range.end);
    }
    left
}

/// Fills a new texture with zeros, and leaves it for `usage`.
fn record_clear(
    encoder: &mut Encoder,
    texture: &Texture,
    usage: TextureUses,
) -> Result<(), HalError> {
    let (new, target) = (TextureUses::UNINITIALIZED, TextureUses::COLOR_TARGET);
    // SAFETY: Callers give an encoder that records, without an open pass. The texture is new,
    // and was created for `COLOR_TARGET` and `usage`.
    unsafe {
        encoder.transition_textures(once(texture_barrier(texture, new, target)));
        encoder.begin_render_pass(&pass(texture, &attachment(texture, [0.; 4])))?;
        encoder.end_render_pass();
        if usage != target {
            encoder.transition_textures(once(texture_barrier(texture, target, usage)));
        }
    }
    Ok(())
}
fn glyph_texture(gpu: &Rc<Gpu>, format: wt::TextureFormat, size: u32) -> Result<Texture, HalError> {
    let usage = TextureUses::RESOURCE | TextureUses::COPY_DST | TextureUses::COLOR_TARGET;
    Texture::new(gpu, format, [size; 2], usage)
}
/// A binding from an offset to the end of a buffer.
fn all(buffer: &Buffer, from: u64) -> hal::BufferBinding<'_, RawBuffer, u64> {
    hal::BufferBinding::new_unchecked(buffer.raw(), from, buffer.len() - from)
}
fn texture_barrier(
    texture: &Texture,
    from: TextureUses,
    to: TextureUses,
) -> hal::TextureBarrier<'_, device::RawTexture> {
    hal::TextureBarrier {
        texture: texture.raw(),
        range: Default::default(),
        usage: hal::StateTransition { from, to },
        queue_family_ownership_transfer: None,
    }
}
fn texture_base([x, y]: [u32; 2]) -> hal::TextureCopyBase {
    hal::TextureCopyBase {
        mip_level: 0,
        array_layer: 0,
        origin: wt::Origin3d { x, y, z: 0 },
        aspect: hal::FormatAspects::COLOR,
    }
}
/// Rows without padding at a place, for a part of a texture.
fn texture_copy(
    texture: &Texture,
    place: Place,
    [x, y, width, height]: [u32; 4],
) -> hal::BufferTextureCopy {
    let texel = match texture.format {
        wt::TextureFormat::R8Unorm => 1,
        wt::TextureFormat::Rg8Unorm => 2,
        _ => 4,
    };
    hal::BufferTextureCopy {
        buffer_layout: wt::TexelCopyBufferLayout {
            offset: place.offset,
            bytes_per_row: Some(width * texel),
            rows_per_image: Some(height),
        },
        texture_base: texture_base([x, y]),
        size: extent([width, height]).into(),
    }
}
type Attachments<'a> = [Option<hal::ColorAttachment<'a, device::RawView>>; 1];
fn attachment(texture: &Texture, [r, g, b, a]: [f64; 4]) -> Attachments<'_> {
    [Some(hal::ColorAttachment {
        target: hal::Attachment {
            view: texture.view(),
            usage: TextureUses::COLOR_TARGET,
        },
        depth_slice: None,
        resolve_target: None,
        ops: hal::AttachmentOps::LOAD_CLEAR | hal::AttachmentOps::STORE,
        clear_value: wt::Color { r, g, b, a },
    })]
}
fn pass<'a>(
    texture: &Texture,
    attachments: &'a Attachments<'a>,
) -> hal::RenderPassDescriptor<'a, <Api as hal::Api>::QuerySet, device::RawView> {
    hal::RenderPassDescriptor {
        label: None,
        extent: extent(texture.size),
        sample_count: 1,
        color_attachments: attachments,
        depth_stencil_attachment: None,
        multiview_mask: None,
        timestamp_writes: None,
        occlusion_query_set: None,
    }
}
