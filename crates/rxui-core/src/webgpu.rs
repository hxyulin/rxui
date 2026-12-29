//! A backend on wgpu, which runs everywhere and is the reference for pixels.
//!
//! wgpu cannot write a buffer that the GPU still reads. So the instances are in one buffer in
//! GPU memory, and each change goes there through an upload buffer, see `uploads`.
mod uploads;

use crate::{
    image::{Image, Textures},
    scene::{
        Backend, Counts, Draw, Frame, GlyphTexture, GlyphUpload, Instance, Nv12, Space, VideoId,
    },
    valid::{frame_is_valid, glyphs_are_valid, picture_is_valid, tables_are_complete},
};
use rustc_hash::FxHashMap;
use std::{
    fmt,
    ops::Range,
    pin::Pin,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    task::{Context, Poll, Waker},
};
use uploads::Uploads;

/// Frames that the GPU can have at the same time.
const FRAMES: u32 = 3;
const INSTANCE: u64 = size_of::<Instance>() as u64;
const SPACE: u64 = size_of::<Space>() as u64;
/// Changed spaces with at most this many others between them are written together, because a
/// copy command costs more than the bytes of the others.
const SPACES_BETWEEN: u32 = 512;

/// Why the wgpu backend could not draw.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WebGpuError {
    /// The device is gone. A new backend needs a new device.
    DeviceLost(String),
    /// wgpu reported an error for an earlier call.
    Gpu(String),
    /// The target has another size, or a format that is not sRGB with 8 bits.
    InvalidTarget,
    /// A range or a glyph of the frame is outside of its buffer or texture.
    InvalidFrame,
    /// After the start or an error, a frame needs the spaces and colors.
    IncompleteFrame,
    /// A picture has an odd or unsupported size, or planes of another size.
    InvalidPicture,
}
impl std::fmt::Display for WebGpuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DeviceLost(message) => write!(f, "the gpu device is lost: {message}"),
            Self::Gpu(message) => write!(f, "wgpu error: {message}"),
            Self::InvalidTarget => f.write_str("target does not match the frame"),
            Self::InvalidFrame => f.write_str("frame has a range outside of its data"),
            Self::IncompleteFrame => f.write_str("first frame lacks the spaces or colors"),
            Self::InvalidPicture => f.write_str("video picture has an invalid size"),
        }
    }
}
impl std::error::Error for WebGpuError {}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    size: [f32; 2],
    scale: f32,
    texture: f32,
    spaces: u32,
    colors: u32,
    padding: [u32; 2],
}
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct VideoDraw {
    rect: [f32; 4],
    size: [f32; 2],
    space: u32,
    padding: u32,
}
const VIDEO_DRAW: u64 = size_of::<VideoDraw>() as u64;

#[derive(Debug)]
struct Pipelines {
    format: wgpu::TextureFormat,
    instances: wgpu::RenderPipeline,
    /// Only a frame with a video creates it, because it can need as long as the other one.
    video: Option<wgpu::RenderPipeline>,
    /// Both again for frames with round clips, which create them.
    round: [Option<wgpu::RenderPipeline>; 2],
}
/// What only frames with round clips need.
#[derive(Debug)]
struct RoundShader {
    module: wgpu::ShaderModule,
    /// For the table.
    group: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
}
/// The table of the round clips of a scene.
#[derive(Debug)]
struct RoundTable {
    table: Table,
    group: wgpu::BindGroup,
    version: u64,
}
#[derive(Debug)]
struct Video {
    size: [u32; 2],
    planes: [wgpu::Texture; 2],
    group: wgpu::BindGroup,
    /// What keeps the planes if somebody else owns them.
    keep: Option<Keep>,
}
/// What keeps the memory of a picture that somebody else owns.
#[derive(Clone)]
struct Keep(
    #[expect(dead_code, reason = "only here to be dropped")] Arc<dyn std::any::Any + Send + Sync>,
);
impl std::fmt::Debug for Keep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Keep")
    }
}
/// What wgpu reports outside of calls.
#[derive(Debug, Default)]
struct Reports {
    error: Mutex<Option<WebGpuError>>,
}

/// Texels in a row of a table that is a texture. `webgpu_textures.wgsl` has it too.
const TABLE_WIDTH: u32 = 512;
/// Bytes of a texel with four floats.
const TEXEL: u32 = 16;
/// Writes the buffers of a frame.
struct Writer<'a> {
    device: &'a wgpu::Device,
    queue: &'a wgpu::Queue,
    uploads: &'a mut Uploads,
    encoder: &'a mut wgpu::CommandEncoder,
}
impl Writer<'_> {
    fn write(&mut self, buffer: &wgpu::Buffer, at: u64, bytes: &[u8]) {
        let Self {
            device,
            queue,
            uploads,
            encoder,
        } = self;
        uploads.write(device, queue, encoder, buffer, at, bytes);
    }
}

/// The spaces or the colors of a scene.
#[derive(Debug)]
enum Table {
    Buffer(wgpu::Buffer),
    /// For WebGL2, which has no storage buffers.
    Texture(wgpu::Texture, wgpu::TextureView),
}
impl Table {
    fn new(device: &wgpu::Device, size: u64, in_texture: bool) -> Self {
        if !in_texture {
            return Self::Buffer(create_buffer(device, size, wgpu::BufferUsages::STORAGE));
        }
        let rows = size.div_ceil(u64::from(TABLE_WIDTH * TEXEL)) as u32;
        let format = wgpu::TextureFormat::Rgba32Float;
        let texture = create_texture(device, format, [TABLE_WIDTH, rows]);
        let view = texture.create_view(&Default::default());
        Self::Texture(texture, view)
    }
    fn size(&self) -> u64 {
        match self {
            Self::Buffer(buffer) => buffer.size(),
            Self::Texture(texture, _) => u64::from(texture.height() * TABLE_WIDTH * TEXEL),
        }
    }
    fn resource(&self) -> wgpu::BindingResource<'_> {
        match self {
            Self::Buffer(buffer) => buffer.as_entire_binding(),
            Self::Texture(_, view) => wgpu::BindingResource::TextureView(view),
        }
    }
    /// Writes bytes at an offset. Both are whole texels.
    fn write(&self, writer: &mut Writer<'_>, mut at: u64, mut bytes: &[u8]) {
        let texture = match self {
            Self::Buffer(buffer) => return writer.write(buffer, at, bytes),
            Self::Texture(texture, _) => texture,
        };
        let row = u64::from(TABLE_WIDTH * TEXEL);
        while !bytes.is_empty() {
            let in_row = bytes.len().min((row - at % row) as usize);
            let (now, rest) = bytes.split_at(in_row);
            let x = (at % row) as u32 / TEXEL;
            let rect = [x, (at / row) as u32, in_row as u32 / TEXEL, 1];
            write_texture(writer.queue, texture, rect, now);
            (at, bytes) = (at + in_row as u64, rest);
        }
    }
}

/// Instances and texels in a row of [`Numbers`]. `webgpu_textures.wgsl` has them too.
const NUMBERS_ROW: u32 = 512;
const NUMBERS_WIDTH: u32 = NUMBERS_ROW * (INSTANCE as u32 / TEXEL);
/// The instances again as a texture, in which WebGL2 finds the points of a path or series. The
/// GPU copies them from the vertex buffer. A scene without such a shape has none.
#[derive(Debug)]
struct Numbers {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// The instances that this frame changed.
    changed: Vec<Range<u32>>,
}
impl Numbers {
    fn new(device: &wgpu::Device, instances: u32) -> Self {
        // More than a million instances do not fit. The shader finds zeros instead of the rest.
        let most = device.limits().max_texture_dimension_2d;
        let rows = instances.div_ceil(NUMBERS_ROW).clamp(1, most);
        let format = wgpu::TextureFormat::Rgba32Float;
        let texture = create_texture(device, format, [NUMBERS_WIDTH, rows]);
        Self {
            view: texture.create_view(&Default::default()),
            texture,
            changed: Vec::new(),
        }
    }
    fn room(&self) -> u32 {
        self.texture.height() * NUMBERS_ROW
    }
    /// Copies what changed. It has to come before the pass that draws.
    fn update(&mut self, encoder: &mut wgpu::CommandEncoder, instances: &wgpu::Buffer) {
        let room = self.room();
        for Range { mut start, end } in self.changed.drain(..) {
            let end = end.min(room);
            while start < end {
                let [x, y] = [start % NUMBERS_ROW, start / NUMBERS_ROW];
                // Whole rows go together.
                let (count, rows) = match (x, (end - start) / NUMBERS_ROW) {
                    (0, rows @ 1..) => (NUMBERS_ROW, rows),
                    _ => ((NUMBERS_ROW - x).min(end - start), 1),
                };
                let texels = INSTANCE as u32 / TEXEL;
                encoder.copy_buffer_to_texture(
                    wgpu::TexelCopyBufferInfo {
                        buffer: instances,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: u64::from(start) * INSTANCE,
                            bytes_per_row: Some(NUMBERS_WIDTH * TEXEL),
                            rows_per_image: None,
                        },
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: x * texels,
                            y,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d {
                        width: count * texels,
                        height: rows,
                        depth_or_array_layers: 1,
                    },
                );
                start += count * rows;
            }
        }
    }
}

/// What wgpu keeps of one window.
#[derive(Debug, Default)]
pub struct WebGpuScene {
    /// Frames that have not ended.
    running: Arc<AtomicU32>,
    /// Whether the buffers hold what the core believes. Not at the start and after an error.
    valid: bool,
    instances: Option<wgpu::Buffer>,
    numbers: Option<Numbers>,
    uniforms: Option<wgpu::Buffer>,
    last_uniforms: Option<Uniforms>,
    spaces: Option<Table>,
    colors: Option<Table>,
    table_lengths: [u32; 2],
    tables: Option<wgpu::BindGroup>,
    video_draws: Vec<VideoDraw>,
    written_video_draws: Vec<VideoDraw>,
    video_buffer: Option<wgpu::Buffer>,
    images: Vec<Rc<wgpu::BindGroup>>,
    rounds: Option<RoundTable>,
}

/// Device resources can cross threads. The per-scene caches and browser
/// error scopes in a running backend stay on the UI thread.
#[derive(Debug)]
pub(crate) struct Resources {
    shader: wgpu::ShaderModule,
    /// The first frame with a round clip creates it.
    round: Option<RoundShader>,
    /// For the tables, and for two textures.
    layouts: [wgpu::BindGroupLayout; 2],
    pipeline_layout: wgpu::PipelineLayout,
    has_table_textures: bool,
    pipelines: Vec<Pipelines>,
    sampler: wgpu::Sampler,
    reports: Arc<Reports>,
    /// In place of a texture that has no content yet.
    blank: wgpu::Texture,
}

/// Draws frames with wgpu.
#[derive(Debug)]
pub struct WebGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    resources: Resources,
    glyphs: [Option<wgpu::Texture>; 2],
    glyph_size: u32,
    glyph_group: Option<wgpu::BindGroup>,
    videos: FxHashMap<VideoId, Video>,
    images: Textures<wgpu::BindGroup>,
    /// Frames that have not ended and read the memory of somebody else.
    lent: Arc<AtomicU32>,
    /// Set if the device belongs to a program with callbacks of its own.
    scopes: Option<Scopes>,
    uploads: Uploads,
}

/// Collects the errors of our own calls, for a device whose callbacks belong to a program.
#[derive(Default)]
struct Scopes {
    /// Browsers answer later. Elsewhere this is empty between two calls.
    answers: Vec<Pin<Box<dyn Future<Output = Option<wgpu::Error>>>>>,
}
impl fmt::Debug for Scopes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Scopes")
    }
}
impl Scopes {
    fn begin(device: &wgpu::Device) -> [wgpu::ErrorScopeGuard; 3] {
        [
            wgpu::ErrorFilter::Validation,
            wgpu::ErrorFilter::OutOfMemory,
            wgpu::ErrorFilter::Internal,
        ]
        .map(|filter| device.push_error_scope(filter))
    }
    fn end(&mut self, scopes: [wgpu::ErrorScopeGuard; 3], reports: &Reports) {
        // The last one has to end first.
        for scope in scopes.into_iter().rev() {
            self.answers.push(Box::pin(scope.pop()));
        }
        let mut context = Context::from_waker(Waker::noop());
        self.answers
            .retain_mut(|answer| match answer.as_mut().poll(&mut context) {
                Poll::Pending => true,
                Poll::Ready(error) => {
                    if let Some(error) = error {
                        report(reports, WebGpuError::Gpu(error.to_string()));
                    }
                    false
                }
            });
    }
}

impl WebGpu {
    /// Uses a device, and takes over its callbacks for errors and for its loss.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let reports = Arc::new(Reports::default());
        {
            let reports = reports.clone();
            device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
                report(&reports, WebGpuError::Gpu(error.to_string()));
            }));
        }
        {
            let reports = reports.clone();
            device.set_device_lost_callback(move |_, message| {
                report(&reports, WebGpuError::DeviceLost(message));
                // The next frame finds it.
                #[cfg(target_arch = "wasm32")]
                crate::value::wake();
            });
        }
        Self::create(device, queue, reports)
    }
    /// Uses the device of a program, and leaves its callbacks alone. A lost device is not noticed.
    pub(crate) fn for_guest(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let mut scopes = Scopes::default();
        let open = Scopes::begin(device);
        let mut backend = Self::create(device, queue, Arc::default());
        scopes.end(open, &backend.resources.reports);
        backend.scopes = Some(scopes);
        backend
    }
    /// Calls wgpu so that the errors come to us and not to the program with the device.
    fn guarded<R>(
        &mut self,
        call: impl FnOnce(&mut Self) -> Result<R, WebGpuError>,
    ) -> Result<R, WebGpuError> {
        if self.scopes.is_none() {
            return call(self);
        }
        let open = Scopes::begin(&self.device);
        let result = call(self);
        if let Some(scopes) = &mut self.scopes {
            scopes.end(open, &self.resources.reports);
        }
        let value = result?;
        self.check()?;
        Ok(value)
    }
    fn create(device: &wgpu::Device, queue: &wgpu::Queue, reports: Arc<Reports>) -> Self {
        let has_table_textures = device.limits().max_storage_buffers_per_shader_stage < 2;
        let shader = shader(device, has_table_textures, "");
        let buffer = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let storage = wgpu::BufferBindingType::Storage { read_only: true };
        let texture = |binding, visibility, filterable| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = |entries: &[_]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("RXUI scene"),
                entries,
            })
        };
        let vertex = wgpu::ShaderStages::VERTEX;
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let table = |binding| match has_table_textures {
            false => buffer(binding, vertex, storage),
            true => texture(binding, vertex, false),
        };
        let mut scene = vec![
            buffer(0, vertex, wgpu::BufferBindingType::Uniform),
            table(1),
            table(2),
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: fragment,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ];
        scene.push(match has_table_textures {
            false => buffer(4, fragment, storage),
            true => texture(4, fragment, false),
        });
        let layouts = [
            layout(&scene),
            layout(&[texture(0, fragment, true), texture(1, fragment, true)]),
        ];
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("RXUI scene"),
            bind_group_layouts: &[Some(&layouts[0]), Some(&layouts[1])],
            immediate_size: 0,
        });
        let resources = Resources {
            shader,
            round: None,
            pipeline_layout,
            has_table_textures,
            layouts,
            pipelines: Vec::new(),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("RXUI scene"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                // For images. All else has one level.
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            }),
            reports,
            blank: create_texture(device, wgpu::TextureFormat::R8Unorm, [1, 1]),
        };
        Self::from_resources(device, queue, resources)
    }

    pub(crate) fn from_resources(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        resources: Resources,
    ) -> Self {
        Self {
            resources,
            glyphs: [None, None],
            glyph_size: 0,
            glyph_group: None,
            videos: FxHashMap::default(),
            images: Textures::default(),
            lent: Arc::default(),
            scopes: None,
            uploads: Uploads::default(),
            device: device.clone(),
            queue: queue.clone(),
        }
    }
    #[cfg(all(
        feature = "native",
        any(target_os = "linux", windows, all(test, target_os = "macos"))
    ))]
    pub(crate) fn into_resources(self) -> Resources {
        self.resources
    }

    /// Before the windows are attached we cannot ask for their format. Prepare
    /// both formats that a desktop surface can select.
    #[cfg(all(
        feature = "native",
        any(target_os = "linux", windows, all(test, target_os = "macos"))
    ))]
    pub(crate) fn prepare_switch(&mut self, rounds: bool) -> Result<(), WebGpuError> {
        use wgpu::TextureFormat::{Bgra8UnormSrgb, Rgba8UnormSrgb};
        for format in [Bgra8UnormSrgb, Rgba8UnormSrgb] {
            self.prepare(format)?;
            if rounds {
                self.pipelines(format, false, true)?;
            }
        }
        self.check()
    }

    /// Creates the pipeline for a format, which the first frame would do otherwise. The first
    /// frame with a video creates another one, and so does the first one with a round clip.
    ///
    /// # Errors
    ///
    /// Fails if the format cannot be a target.
    pub fn prepare(&mut self, format: wgpu::TextureFormat) -> Result<(), WebGpuError> {
        self.pipelines(format, false, false).map(drop)
    }
    /// Waits for all frames. Tests and measurements need it, a window does not.
    pub fn wait(&mut self) {
        if let Err(error) = self.device.poll(wgpu::PollType::wait_indefinitely()) {
            report(&self.resources.reports, WebGpuError::Gpu(error.to_string()));
        }
    }

    pub(crate) fn check(&self) -> Result<(), WebGpuError> {
        let mut error = self.resources.reports.error.lock().expect("lock poisoned");
        match &*error {
            // A lost device does not come back.
            Some(WebGpuError::DeviceLost(_)) => Err(error.clone().expect("matched above")),
            _ => error.take().map_or(Ok(()), Err),
        }
    }
    fn pipelines(
        &mut self,
        format: wgpu::TextureFormat,
        has_video: bool,
        has_rounds: bool,
    ) -> Result<usize, WebGpuError> {
        let known = self
            .resources
            .pipelines
            .iter()
            .position(|p| p.format == format);
        let is_complete = |i: &usize| match (&self.resources.pipelines[*i], has_rounds) {
            (Pipelines { video, .. }, false) => !has_video || video.is_some(),
            (Pipelines { round, .. }, true) => {
                round[0].is_some() && (!has_video || round[1].is_some())
            }
        };
        if let Some(index) = known.filter(is_complete) {
            return Ok(index);
        }
        if !matches!(
            format,
            wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Rgba8UnormSrgb
        ) {
            return Err(WebGpuError::InvalidTarget);
        }
        if has_rounds && self.resources.round.is_none() {
            self.resources.round = Some(self.round_shader());
        }
        let device = &self.device;
        type Program<'a> = (&'a wgpu::ShaderModule, &'a wgpu::PipelineLayout);
        let plain: Program<'_> = (&self.resources.shader, &self.resources.pipeline_layout);
        let create = |(module, layout): Program<'_>, vertex, fragment, is_video: bool| {
            let instance = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4,
                2 => Uint32x2, 3 => Float32, 4 => Uint32];
            let video = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x2, 2 => Uint32];
            let (stride, attributes) = match is_video {
                false => (INSTANCE, &instance[..]),
                true => (VIDEO_DRAW, &video[..]),
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(vertex),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: stride,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes,
                    })],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let index = known.unwrap_or_else(|| {
            self.resources.pipelines.push(Pipelines {
                format,
                instances: create(plain, "instance_vertex", "instance_fragment", false),
                video: None,
                round: [None, None],
            });
            self.resources.pipelines.len() - 1
        });
        let pipelines = &mut self.resources.pipelines[index];
        if let Some(round) = self.resources.round.as_ref().filter(|_| has_rounds) {
            let program = (&round.module, &round.layout);
            let [instances, video] = &mut pipelines.round;
            instances
                .get_or_insert_with(|| create(program, "round_vertex", "round_fragment", false));
            if has_video {
                let new = || create(program, "round_video_vertex", "round_video_fragment", true);
                video.get_or_insert_with(new);
            }
        } else if has_video {
            let new = || create(plain, "video_vertex", "video_fragment", true);
            pipelines.video.get_or_insert_with(new);
        }
        Ok(index)
    }

    fn round_shader(&self) -> RoundShader {
        let device = &self.device;
        let group = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("RXUI round clips"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let [tables, textures] = &self.resources.layouts;
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("RXUI round clips"),
            bind_group_layouts: &[Some(tables), Some(textures), Some(&group)],
            immediate_size: 0,
        });
        RoundShader {
            module: shader(
                device,
                self.resources.has_table_textures,
                include_str!("webgpu_rounds.wgsl"),
            ),
            group,
            layout,
        }
    }
    /// Writes the table of the round clips if it differs.
    fn write_rounds(
        &self,
        scene: &mut WebGpuScene,
        frame: &Frame<'_>,
        writer: &mut Writer<'_>,
        counts: &mut Counts,
    ) {
        let (Some(rounds), Some(shader)) = (frame.rounds, &self.resources.round) else {
            scene.rounds = None;
            return;
        };
        if (scene.rounds.as_ref()).is_some_and(|r| r.version == rounds.version()) {
            return;
        }
        let table = rounds.table();
        let bytes: &[u8] = bytemuck::cast_slice(&table);
        let size = bytes.len() as u64;
        let old = scene.rounds.take().filter(|r| r.table.size() >= size);
        let mut rounds_table = old.unwrap_or_else(|| {
            // A texture works everywhere, and does not count as one of the few storage buffers.
            let table = Table::new(&self.device, size, true);
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("RXUI round clips"),
                layout: &shader.group,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: table.resource(),
                }],
            });
            RoundTable {
                table,
                group,
                version: 0,
            }
        });
        rounds_table.table.write(writer, 0, bytes);
        rounds_table.version = rounds.version();
        counts.bytes += size;
        scene.rounds = Some(rounds_table);
    }

    fn try_draw(
        &mut self,
        scene: &mut WebGpuScene,
        frame: &Frame<'_>,
        target: &wgpu::TextureView,
    ) -> Result<Counts, WebGpuError> {
        self.check()?;
        let texture = target.texture();
        if [texture.width(), texture.height()] != frame.size {
            return Err(WebGpuError::InvalidTarget);
        }
        if !frame_is_valid(frame) {
            return Err(WebGpuError::InvalidFrame);
        }
        if !scene.valid {
            if !tables_are_complete(frame) {
                return Err(WebGpuError::IncompleteFrame);
            }
            *scene = WebGpuScene {
                // Its earlier frames may not have ended.
                running: scene.running.clone(),
                ..WebGpuScene::default()
            };
        }
        // The canvas of a browser has no sRGB format, only a view with one.
        #[cfg(target_arch = "wasm32")]
        let format = texture.format().add_srgb_suffix();
        #[cfg(not(target_arch = "wasm32"))]
        let format = texture.format();
        let has_video = (frame.draws.iter()).any(|draw| matches!(draw, Draw::Video { .. }));
        let pipelines = self.pipelines(format, has_video, frame.rounds.is_some())?;
        let mut counts = Counts::default();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut uploads = std::mem::take(&mut self.uploads);
        let writer = &mut Writer {
            device: &self.device,
            queue: &self.queue,
            uploads: &mut uploads,
            encoder: &mut encoder,
        };
        self.write_instances(scene, frame, writer, &mut counts);
        if self.resources.has_table_textures {
            self.write_numbers(scene, frame);
        }
        self.write_tables(scene, frame, writer, &mut counts);
        self.write_rounds(scene, frame, writer, &mut counts);
        self.write_video_draws(scene, frame, writer, &mut counts);
        self.take_images(scene, frame, &mut counts)?;
        self.uploads = uploads;
        self.encode(scene, frame, target, pipelines, encoder, &mut counts);
        self.check()?;
        scene.valid = true;
        Ok(counts)
    }
    fn write_instances(
        &self,
        scene: &mut WebGpuScene,
        frame: &Frame<'_>,
        writer: &mut Writer<'_>,
        counts: &mut Counts,
    ) {
        let needed = u64::from(frame.instances) * INSTANCE;
        let size = scene.instances.as_ref().map_or(0, wgpu::Buffer::size);
        if scene.instances.is_none() || size < needed {
            // Room for half as much again, as in the Metal backend.
            let room = (size / 2 * 3).next_multiple_of(INSTANCE);
            let mut usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_SRC;
            if !self.resources.has_table_textures {
                usage |= wgpu::BufferUsages::STORAGE;
            }
            let buffer = create_buffer(&self.device, needed.max(room), usage);
            if let Some(old) = &scene.instances {
                // The writes of this frame go into the new buffer, so the copy has to be
                // submitted before them.
                let mut encoder = self.device.create_command_encoder(&Default::default());
                encoder.copy_buffer_to_buffer(old, 0, &buffer, 0, size);
                self.queue.submit([encoder.finish()]);
            }
            scene.instances = Some(buffer);
            scene.tables = None;
        }
        let buffer = scene.instances.as_ref().expect("created above");
        // Neighboring writes become one, because each costs wgpu a copy command.
        let mut joined: Option<(u32, Range<u32>)> = None;
        let mut write = |(at, data): (u32, Range<u32>)| {
            let data = &frame.data[data.start as usize..data.end as usize];
            let at = u64::from(at) * INSTANCE;
            writer.write(buffer, at, bytemuck::cast_slice(data));
        };
        for next in frame.writes {
            let count = next.data.end - next.data.start;
            counts.instances += count;
            counts.bytes += u64::from(count) * INSTANCE;
            match &mut joined {
                Some((at, data))
                    if data.end == next.data.start && *at + (data.end - data.start) == next.at =>
                {
                    data.end = next.data.end;
                }
                _ => {
                    if let Some(last) = joined.replace((next.at, next.data.clone())) {
                        write(last);
                    }
                }
            }
        }
        if let Some(last) = joined {
            write(last);
        }
    }
    /// Notes the changed instances for [`Numbers`].
    fn write_numbers(&self, scene: &mut WebGpuScene, frame: &Frame<'_>) {
        let has_points = |i: &Instance| matches!(i.space_kind >> 24, 7 | 8);
        if scene.numbers.is_none() && !frame.data.iter().any(has_points) {
            return;
        }
        // As much as the vertex buffer has, so both grow together.
        let room = scene.instances.as_ref().map_or(0, wgpu::Buffer::size) / INSTANCE;
        let most = u64::from(self.device.limits().max_texture_dimension_2d * NUMBERS_ROW);
        let old = scene
            .numbers
            .as_mut()
            .filter(|n| u64::from(n.room()) >= room.min(most));
        if let Some(numbers) = old {
            let ranges = (frame.writes.iter()).map(|w| w.at..w.at + (w.data.end - w.data.start));
            numbers.changed.extend(ranges);
            return;
        }
        let mut numbers = Numbers::new(&self.device, room as u32);
        numbers.changed.push(0..frame.instances);
        scene.numbers = Some(numbers);
        scene.tables = None;
    }
    /// Creates a table if there is none with this many bytes. Returns whether it did.
    fn make_room(
        &self,
        table: &mut Option<Table>,
        group: &mut Option<wgpu::BindGroup>,
        needed: u64,
    ) -> bool {
        let size = table.as_ref().map_or(0, Table::size);
        if size >= needed && size > 0 {
            return false;
        }
        // Room for half as much again, as for the instances. A binding needs at least one entry.
        let size = needed
            .max((size / 2 * 3).next_multiple_of(SPACE))
            .max(SPACE);
        *table = Some(Table::new(
            &self.device,
            size,
            self.resources.has_table_textures,
        ));
        *group = None;
        true
    }
    fn write_tables(
        &self,
        scene: &mut WebGpuScene,
        frame: &Frame<'_>,
        writer: &mut Writer<'_>,
        counts: &mut Counts,
    ) {
        if let Some(colors) = frame.colors {
            let bytes: &[u8] = bytemuck::cast_slice(colors);
            self.make_room(&mut scene.colors, &mut scene.tables, bytes.len() as u64);
            let table = scene.colors.as_ref().expect("created above");
            table.write(writer, 0, bytes);
            counts.bytes += bytes.len() as u64;
        }
        if !frame.changed_spaces.is_empty() {
            let mut write = |spaces: Range<u32>, table: &Table| {
                let bytes = &frame.spaces[spaces.start as usize..spaces.end as usize];
                let at = u64::from(spaces.start) * SPACE;
                table.write(writer, at, bytemuck::cast_slice(bytes));
                counts.bytes += size_of_val(bytes) as u64;
            };
            let size = size_of_val(frame.spaces) as u64;
            let is_new = self.make_room(&mut scene.spaces, &mut scene.tables, size);
            let table = scene.spaces.as_ref().expect("created above");
            if is_new {
                write(0..frame.spaces.len() as u32, table);
            } else {
                let mut joined = frame.changed_spaces[0].clone();
                for next in &frame.changed_spaces[1..] {
                    if next.start - joined.end <= SPACES_BETWEEN {
                        joined.end = next.end;
                    } else {
                        write(std::mem::replace(&mut joined, next.clone()), table);
                    }
                }
                write(joined, table);
            }
            scene.table_lengths[0] = frame.spaces.len() as u32;
        }
        if let Some(colors) = frame.colors {
            scene.table_lengths[1] = colors.len() as u32;
        }
        let uniforms = Uniforms {
            size: frame.size.map(|v| v as f32),
            scale: frame.scale_factor,
            texture: self.glyph_size.max(1) as f32,
            spaces: scene.table_lengths[0],
            colors: scene.table_lengths[1],
            padding: [0; 2],
        };
        if scene.last_uniforms != Some(uniforms) {
            let bytes = bytemuck::bytes_of(&uniforms);
            let buffer = scene.uniforms.get_or_insert_with(|| {
                let size = bytes.len() as u64;
                create_buffer(&self.device, size, wgpu::BufferUsages::UNIFORM)
            });
            writer.write(buffer, 0, bytes);
            scene.last_uniforms = Some(uniforms);
            counts.bytes += bytes.len() as u64;
        }
        if scene.tables.is_none()
            && let (Some(uniforms), Some(spaces), Some(colors), Some(instances)) = (
                &scene.uniforms,
                &scene.spaces,
                &scene.colors,
                &scene.instances,
            )
        {
            let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
            let blank;
            let points = match &scene.numbers {
                Some(numbers) => wgpu::BindingResource::TextureView(&numbers.view),
                None if self.resources.has_table_textures => {
                    // No shape reads it.
                    blank = self.resources.blank.create_view(&Default::default());
                    wgpu::BindingResource::TextureView(&blank)
                }
                None => instances.as_entire_binding(),
            };
            let entries = [
                entry(0, uniforms.as_entire_binding()),
                entry(1, spaces.resource()),
                entry(2, colors.resource()),
                entry(3, wgpu::BindingResource::Sampler(&self.resources.sampler)),
                entry(4, points),
            ];
            scene.tables = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("RXUI tables"),
                layout: &self.resources.layouts[0],
                entries: &entries,
            }));
        }
    }
    fn write_glyphs(&mut self, size: u32, glyphs: &[GlyphUpload]) -> Result<(), WebGpuError> {
        self.check()?;
        let limit = self.device.limits().max_texture_dimension_2d;
        if !glyphs_are_valid(size, glyphs, limit) {
            return Err(WebGpuError::InvalidFrame);
        }
        if size != self.glyph_size {
            self.glyph_size = size;
            self.glyphs = [None, None];
            self.glyph_group = None;
        }
        for upload in glyphs {
            let (index, format) = match upload.texture {
                GlyphTexture::Mask => (0, wgpu::TextureFormat::R8Unorm),
                GlyphTexture::Color => (1, wgpu::TextureFormat::Rgba8UnormSrgb),
            };
            let texture = self.glyphs[index].get_or_insert_with(|| {
                self.glyph_group = None;
                create_texture(&self.device, format, [size; 2])
            });
            write_texture(&self.queue, texture, upload.rect, &upload.pixels);
        }
        Ok(())
    }
    /// Makes the textures of new images. The smaller copies come from the CPU, so all backends have
    /// the same ones.
    fn take_images(
        &mut self,
        scene: &mut WebGpuScene,
        frame: &Frame<'_>,
        counts: &mut Counts,
    ) -> Result<(), WebGpuError> {
        let (device, queue) = (&self.device, &self.queue);
        let limit = device.limits().max_texture_dimension_2d;
        let make = |image: &Image, first: u32, count: u32| {
            #[cfg(not(target_arch = "wasm32"))]
            if first == 0
                && count == 1
                && let Some((owner, texture)) = image.texture()
                && owner == device
            {
                return Ok(bind_textures(
                    device,
                    &self.resources.layouts[1],
                    [&self.resources.blank, texture],
                ));
            }
            let ([width, height], _) = image.level(first);
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                mip_level_count: count,
                ..texture_descriptor(wgpu::TextureFormat::Rgba8UnormSrgb, [width, height])
            });
            for at in 0..count {
                let ([width, height], pixels) = image.level(first + at);
                write_level(queue, &texture, at, [0, 0, width, height], pixels);
                counts.bytes += pixels.len() as u64;
            }
            Ok(bind_textures(
                device,
                &self.resources.layouts[1],
                [&self.resources.blank, &texture],
            ))
        };
        (self.images).follow(frame.draws, &mut scene.images, limit, make)
    }
    fn write_video_draws(
        &self,
        scene: &mut WebGpuScene,
        frame: &Frame<'_>,
        writer: &mut Writer<'_>,
        counts: &mut Counts,
    ) {
        scene.video_draws.clear();
        for draw in frame.draws {
            if let Draw::Video { video, rect, space } = draw
                && let Some(video) = self.videos.get(video)
            {
                scene.video_draws.push(VideoDraw {
                    rect: *rect,
                    size: video.size.map(|v| v as f32),
                    space: *space,
                    padding: 0,
                });
            }
        }
        if scene.video_draws.is_empty() || scene.video_draws == scene.written_video_draws {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(&scene.video_draws);
        let size = bytes.len() as u64;
        if scene.video_buffer.as_ref().is_none_or(|b| b.size() < size) {
            let usage = wgpu::BufferUsages::VERTEX;
            scene.video_buffer = Some(create_buffer(&self.device, size, usage));
        }
        let buffer = scene.video_buffer.as_ref().expect("created above");
        writer.write(buffer, 0, bytes);
        counts.bytes += size;
        scene.written_video_draws.clone_from(&scene.video_draws);
    }
    fn encode(
        &mut self,
        scene: &mut WebGpuScene,
        frame: &Frame<'_>,
        target: &wgpu::TextureView,
        pipelines: usize,
        mut encoder: wgpu::CommandEncoder,
        counts: &mut Counts,
    ) {
        if self.glyph_group.is_none() {
            let textures =
                (self.glyphs.each_ref()).map(|t| t.as_ref().unwrap_or(&self.resources.blank));
            self.glyph_group = Some(bind_textures(
                &self.device,
                &self.resources.layouts[1],
                textures,
            ));
        }
        let pipelines = &self.resources.pipelines[pipelines];
        let (instances_pipeline, video_pipeline) = match (&scene.rounds, &pipelines.round) {
            (Some(_), [Some(instances), video]) => (instances, video),
            _ => (&pipelines.instances, &pipelines.video),
        };
        if let (Some(numbers), Some(instances)) = (&mut scene.numbers, &scene.instances) {
            numbers.update(&mut encoder, instances);
        }
        {
            let [r, g, b, a] = clear_color(frame.background);
            let clear = wgpu::Color { r, g, b, a };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("RXUI scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_bind_group(0, scene.tables.as_ref(), &[]);
            if let Some(rounds) = &scene.rounds {
                pass.set_bind_group(2, &rounds.group, &[]);
            }
            let mut bound = None;
            let mut videos = 0;
            let mut images = scene.images.iter();
            let mut has_glyphs = false;
            for draw in frame.draws {
                match draw {
                    Draw::Instances(range) => {
                        let Some(instances) =
                            scene.instances.as_ref().filter(|_| !range.is_empty())
                        else {
                            continue;
                        };
                        if bound != Some(false) {
                            pass.set_pipeline(instances_pipeline);
                            pass.set_vertex_buffer(0, instances.slice(..));
                            bound = Some(false);
                        }
                        if !std::mem::replace(&mut has_glyphs, true) {
                            pass.set_bind_group(1, self.glyph_group.as_ref(), &[]);
                        }
                        pass.draw(0..4, range.clone());
                    }
                    Draw::Image {
                        instances: range, ..
                    } => {
                        let (Some(image), Some(instances)) = (images.next(), &scene.instances)
                        else {
                            continue;
                        };
                        if bound != Some(false) {
                            pass.set_pipeline(instances_pipeline);
                            pass.set_vertex_buffer(0, instances.slice(..));
                            bound = Some(false);
                        }
                        pass.set_bind_group(1, &**image, &[]);
                        has_glyphs = false;
                        pass.draw(0..4, range.clone());
                    }
                    Draw::Video { video, .. } => {
                        let (Some(video), Some(draws), Some(pipeline)) =
                            (self.videos.get(video), &scene.video_buffer, video_pipeline)
                        else {
                            continue;
                        };
                        if bound != Some(true) {
                            pass.set_pipeline(pipeline);
                            pass.set_vertex_buffer(0, draws.slice(..));
                            bound = Some(true);
                        }
                        pass.set_bind_group(1, &video.group, &[]);
                        has_glyphs = false;
                        pass.draw(0..4, videos..videos + 1);
                        videos += 1;
                    }
                }
                counts.draws += 1;
            }
        }
        self.uploads.submit(&self.queue, encoder);
        scene.running.fetch_add(1, Ordering::Relaxed);
        let running = scene.running.clone();
        let keeps: Vec<Keep> = (frame.draws.iter())
            .filter_map(|draw| match draw {
                Draw::Video { video, .. } => self.videos.get(video)?.keep.clone(),
                Draw::Instances(_) | Draw::Image { .. } => None,
            })
            .collect();
        let lent = (!keeps.is_empty()).then(|| {
            self.lent.fetch_add(1, Ordering::Relaxed);
            self.lent.clone()
        });
        self.queue.on_submitted_work_done(move || {
            running.fetch_sub(1, Ordering::Relaxed);
            drop(keeps);
            if let Some(lent) = lent {
                lent.fetch_sub(1, Ordering::Relaxed);
            }
        });
    }
    /// Shows a picture that somebody else owns, without a copy. `keep` is dropped after the last
    /// frame that reads it.
    #[cfg(all(target_os = "linux", feature = "native"))]
    pub(crate) fn set_video_textures(
        &mut self,
        video: VideoId,
        size: [u32; 2],
        planes: [wgpu::Texture; 2],
        keep: Arc<dyn std::any::Any + Send + Sync>,
    ) {
        let group = bind_textures(&self.device, &self.resources.layouts[1], planes.each_ref());
        let picture = Video {
            size,
            planes,
            group,
            keep: Some(Keep(keep)),
        };
        self.videos.insert(video, picture);
    }
    /// Lets go of the memory of others that only ended frames read.
    #[cfg(all(target_os = "linux", feature = "native"))]
    pub(crate) fn free_finished(&mut self) {
        if self.lent.load(Ordering::Relaxed) > 0
            && let Err(error) = self.device.poll(wgpu::PollType::Poll)
        {
            report(&self.resources.reports, WebGpuError::Gpu(error.to_string()));
        }
    }
}

impl WebGpu {
    fn write_video(&mut self, video: VideoId, picture: &Nv12<'_>) -> Result<(), WebGpuError> {
        self.check()?;
        let [width, height] = picture.size;
        if !picture_is_valid(picture, self.device.limits().max_texture_dimension_2d) {
            return Err(WebGpuError::InvalidPicture);
        }
        if self
            .videos
            .get(&video)
            .is_none_or(|v| v.size != picture.size || v.keep.is_some())
        {
            let planes = [
                (wgpu::TextureFormat::R8Unorm, [width, height]),
                (wgpu::TextureFormat::Rg8Unorm, [width / 2, height / 2]),
            ]
            .map(|(format, size)| create_texture(&self.device, format, size));
            let group = bind_textures(&self.device, &self.resources.layouts[1], planes.each_ref());
            let size = picture.size;
            self.videos.insert(
                video,
                Video {
                    size,
                    planes,
                    group,
                    keep: None,
                },
            );
        }
        let [luma, chroma] = &self.videos[&video].planes;
        write_texture(&self.queue, luma, [0, 0, width, height], picture.luma);
        let half = [0, 0, width / 2, height / 2];
        write_texture(&self.queue, chroma, half, picture.chroma);
        Ok(())
    }
}
impl Backend for WebGpu {
    type Scene = WebGpuScene;
    type Target<'a> = &'a wgpu::TextureView;
    type Error = WebGpuError;

    fn ready(&mut self, scene: &mut WebGpuScene) -> bool {
        if scene.running.load(Ordering::Relaxed) >= FRAMES
            && let Err(error) = self.device.poll(wgpu::PollType::Poll)
        {
            report(&self.resources.reports, WebGpuError::Gpu(error.to_string()));
        }
        // An error is reported by the next `draw`. Frames of a lost device may never end.
        scene.running.load(Ordering::Relaxed) < FRAMES
            || self
                .resources
                .reports
                .error
                .lock()
                .expect("lock poisoned")
                .is_some()
    }
    fn set_glyphs(&mut self, size: u32, glyphs: &[GlyphUpload]) -> Result<(), WebGpuError> {
        let result = self.guarded(|this| this.write_glyphs(size, glyphs));
        if result.is_err() {
            self.glyph_size = 0;
            self.glyphs = [None, None];
            self.glyph_group = None;
        }
        result
    }
    fn draw(
        &mut self,
        scene: &mut WebGpuScene,
        frame: &Frame<'_>,
        target: &wgpu::TextureView,
    ) -> Result<Counts, WebGpuError> {
        let result = self.guarded(|this| this.try_draw(scene, frame, target));
        scene.valid = result.is_ok();
        result
    }
    fn set_video(&mut self, video: VideoId, picture: &Nv12<'_>) -> Result<(), WebGpuError> {
        self.guarded(|this| this.write_video(video, picture))
    }
    fn remove_video(&mut self, video: VideoId) {
        self.videos.remove(&video);
    }
}

/// The shaders, with those of round clips or without.
fn shader(device: &wgpu::Device, has_table_textures: bool, rounds: &str) -> wgpu::ShaderModule {
    let tables = match has_table_textures {
        false => include_str!("webgpu_buffers.wgsl"),
        true => include_str!("webgpu_textures.wgsl"),
    };
    let source = [include_str!("webgpu.wgsl"), tables, rounds].concat();
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("webgpu.wgsl"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    })
}
/// The background as premultiplied linear light.
fn clear_color(background: [f32; 4]) -> [f64; 4] {
    let [r, g, b, a] = background.map(f64::from);
    let light = |v: f64| {
        a * if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    [light(r), light(g), light(b), a]
}
/// Keeps the first error, but the loss of the device replaces any other.
fn report(reports: &Reports, error: WebGpuError) {
    let mut last = reports.error.lock().expect("lock poisoned");
    if last.is_none() || matches!(error, WebGpuError::DeviceLost(_)) {
        *last = Some(error);
    }
}
fn create_buffer(device: &wgpu::Device, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("RXUI scene"),
        // An empty binding or vertex buffer is not valid.
        size: size.max(16),
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
fn create_texture(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    size: [u32; 2],
) -> wgpu::Texture {
    device.create_texture(&texture_descriptor(format, size))
}
fn texture_descriptor(
    format: wgpu::TextureFormat,
    [width, height]: [u32; 2],
) -> wgpu::TextureDescriptor<'static> {
    wgpu::TextureDescriptor {
        label: Some("RXUI scene"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    }
}
fn write_texture(queue: &wgpu::Queue, texture: &wgpu::Texture, rect: [u32; 4], pixels: &[u8]) {
    write_level(queue, texture, 0, rect, pixels);
}
fn write_level(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    mip_level: u32,
    [x, y, width, height]: [u32; 4],
    pixels: &[u8],
) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level,
            origin: wgpu::Origin3d { x, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        },
        pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(pixels.len() as u32 / height),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}
fn bind_textures(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    textures: [&wgpu::Texture; 2],
) -> wgpu::BindGroup {
    let views = textures.map(|texture| texture.create_view(&Default::default()));
    let entry = |binding: usize| wgpu::BindGroupEntry {
        binding: binding as u32,
        resource: wgpu::BindingResource::TextureView(&views[binding]),
    };
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("RXUI textures"),
        layout,
        entries: &[entry(0), entry(1)],
    })
}

#[cfg(all(
    test,
    feature = "native",
    any(target_os = "linux", target_os = "macos", windows)
))]
#[test]
#[ignore = "requires a wgpu device"]
fn live_switch_prepares_both_surface_formats_off_thread() {
    let (device, queue, resources) = std::thread::spawn(|| {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).unwrap();
        let mut gpu = WebGpu::new(&device, &queue);
        gpu.prepare_switch(true).unwrap();
        (device, queue, gpu.into_resources())
    })
    .join()
    .unwrap();
    let mut gpu = WebGpu::from_resources(&device, &queue, resources);
    assert_eq!(gpu.resources.pipelines.len(), 2);
    for pipelines in &gpu.resources.pipelines {
        assert!(pipelines.round[0].is_some());
        assert!(pipelines.video.is_none());
    }
    gpu.wait();
    gpu.check().unwrap();
}
