//! A backend on wgpu, which runs everywhere and is the reference for pixels.
//!
//! wgpu cannot write a buffer that the GPU still reads. So the instances are in one buffer in
//! GPU memory, and each change goes there through the upload buffers of wgpu.
use crate::scene::{Backend, Counts, Draw, Frame, GlyphTexture, Instance, Nv12, Space, VideoId};
use rustc_hash::FxHashMap;
use std::{
    ops::Range,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
};

/// Frames that the GPU can have at the same time.
const FRAMES: u32 = 3;
const INSTANCE: u64 = size_of::<Instance>() as u64;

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
    video: wgpu::RenderPipeline,
}
#[derive(Debug)]
struct Video {
    size: [u32; 2],
    planes: [wgpu::Texture; 2],
    group: wgpu::BindGroup,
}
/// What wgpu reports outside of calls.
#[derive(Debug, Default)]
struct Reports {
    running: AtomicU32,
    error: Mutex<Option<WebGpuError>>,
}

/// Draws frames with wgpu.
#[derive(Debug)]
pub struct WebGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    shader: wgpu::ShaderModule,
    /// For the tables, and for two textures.
    layouts: [wgpu::BindGroupLayout; 2],
    pipeline_layout: wgpu::PipelineLayout,
    pipelines: Vec<Pipelines>,
    sampler: wgpu::Sampler,
    reports: Arc<Reports>,
    /// Whether the buffers hold what the core believes. Not at the start and after an error.
    valid: bool,
    instances: Option<wgpu::Buffer>,
    uniforms: wgpu::Buffer,
    last_uniforms: Option<Uniforms>,
    spaces: Option<wgpu::Buffer>,
    colors: Option<wgpu::Buffer>,
    table_lengths: [u32; 2],
    tables: Option<wgpu::BindGroup>,
    glyphs: [Option<wgpu::Texture>; 2],
    glyph_size: u32,
    glyph_group: Option<wgpu::BindGroup>,
    /// In place of a texture that has no content yet.
    blank: wgpu::Texture,
    videos: FxHashMap<VideoId, Video>,
    video_draws: Vec<VideoDraw>,
    written_video_draws: Vec<VideoDraw>,
    video_buffer: Option<wgpu::Buffer>,
    timer: Option<Timer>,
}

/// Measures the GPU time of a frame.
#[derive(Debug)]
struct Timer {
    queries: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    readable: wgpu::Buffer,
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
                // Frames of a lost device never end.
                reports.running.store(0, Ordering::Relaxed);
                report(&reports, WebGpuError::DeviceLost(message));
            });
        }
        let shader = device.create_shader_module(wgpu::include_wgsl!("webgpu.wgsl"));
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
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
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
        let layouts = [
            layout(&[
                buffer(0, vertex, wgpu::BufferBindingType::Uniform),
                buffer(1, vertex, storage),
                buffer(2, vertex, storage),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ]),
            layout(&[texture(0), texture(1)]),
        ];
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("RXUI scene"),
            bind_group_layouts: &[Some(&layouts[0]), Some(&layouts[1])],
            immediate_size: 0,
        });
        Self {
            shader,
            pipeline_layout,
            layouts,
            pipelines: Vec::new(),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("RXUI scene"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            reports,
            valid: false,
            instances: None,
            uniforms: create_buffer(
                device,
                size_of::<Uniforms>() as u64,
                wgpu::BufferUsages::UNIFORM,
            ),
            last_uniforms: None,
            spaces: None,
            colors: None,
            table_lengths: [0; 2],
            tables: None,
            glyphs: [None, None],
            glyph_size: 0,
            glyph_group: None,
            blank: create_texture(device, wgpu::TextureFormat::R8Unorm, [1, 1]),
            videos: FxHashMap::default(),
            video_draws: Vec::new(),
            written_video_draws: Vec::new(),
            video_buffer: None,
            timer: None,
            device: device.clone(),
            queue: queue.clone(),
        }
    }
    /// Creates the pipelines for a format, which the first frame would do otherwise.
    ///
    /// # Errors
    ///
    /// Fails if the format cannot be a target.
    pub fn prepare(&mut self, format: wgpu::TextureFormat) -> Result<(), WebGpuError> {
        self.pipelines(format).map(drop)
    }
    /// Waits for all frames. Tests and measurements need it, a window does not.
    pub fn wait(&mut self) {
        if let Err(error) = self.device.poll(wgpu::PollType::wait_indefinitely()) {
            report(&self.reports, WebGpuError::Gpu(error.to_string()));
        }
    }
    /// Starts to measure the GPU time of frames, if the device has timestamp queries. This
    /// adds work to each frame.
    pub fn measure_gpu(&mut self) {
        if !(self.device.features()).contains(wgpu::Features::TIMESTAMP_QUERY) {
            return;
        }
        let buffer = |usage| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("RXUI GPU time"),
                size: 16,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        self.timer = Some(Timer {
            queries: self.device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("RXUI GPU time"),
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            }),
            resolved: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            readable: buffer(wgpu::BufferUsages::MAP_READ),
        });
    }
    /// Waits for the last frame and returns its GPU time in seconds, after
    /// [`Self::measure_gpu`].
    pub fn last_gpu_seconds(&mut self) -> Option<f64> {
        let readable = self.timer.as_ref()?.readable.clone();
        readable.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.wait();
        let ticks: [u64; 2] = {
            let bytes = readable.slice(..).get_mapped_range().ok()?;
            bytemuck::pod_read_unaligned(&bytes)
        };
        readable.unmap();
        let period = f64::from(self.queue.get_timestamp_period());
        Some(ticks[1].saturating_sub(ticks[0]) as f64 * period / 1e9)
    }

    fn check(&self) -> Result<(), WebGpuError> {
        let mut error = self.reports.error.lock().expect("lock poisoned");
        match &*error {
            // A lost device does not come back.
            Some(WebGpuError::DeviceLost(_)) => Err(error.clone().expect("matched above")),
            _ => error.take().map_or(Ok(()), Err),
        }
    }
    fn pipelines(&mut self, format: wgpu::TextureFormat) -> Result<usize, WebGpuError> {
        if let Some(index) = self.pipelines.iter().position(|p| p.format == format) {
            return Ok(index);
        }
        if !matches!(
            format,
            wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Rgba8UnormSrgb
        ) {
            return Err(WebGpuError::InvalidTarget);
        }
        let create = |vertex, fragment, stride, attributes: &[wgpu::VertexAttribute]| {
            self.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(vertex),
                    layout: Some(&self.pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &self.shader,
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
                        module: &self.shader,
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
        let instances = create(
            "instance_vertex",
            "instance_fragment",
            INSTANCE,
            &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Uint32x2,
                3 => Float32, 4 => Uint32],
        );
        let video = create(
            "video_vertex",
            "video_fragment",
            VIDEO_DRAW,
            &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x2, 2 => Uint32],
        );
        self.pipelines.push(Pipelines {
            format,
            instances,
            video,
        });
        Ok(self.pipelines.len() - 1)
    }

    fn try_draw(
        &mut self,
        frame: &Frame<'_>,
        target: &wgpu::TextureView,
    ) -> Result<Counts, WebGpuError> {
        self.check()?;
        let texture = target.texture();
        if [texture.width(), texture.height()] != frame.size {
            return Err(WebGpuError::InvalidTarget);
        }
        check_frame(frame, self.device.limits().max_texture_dimension_2d)?;
        if !self.valid {
            if frame.spaces.is_none() || frame.colors.is_none() {
                return Err(WebGpuError::IncompleteFrame);
            }
            self.instances = None;
            self.last_uniforms = None;
            self.glyphs = [None, None];
            self.glyph_size = 0;
            self.glyph_group = None;
            self.written_video_draws.clear();
        }
        let pipelines = self.pipelines(texture.format())?;
        let mut counts = Counts::default();
        self.write_instances(frame, &mut counts);
        self.write_tables(frame, &mut counts);
        self.write_glyphs(frame, &mut counts);
        self.write_video_draws(frame, &mut counts);
        self.encode(frame, target, pipelines, &mut counts);
        self.check()?;
        self.valid = true;
        Ok(counts)
    }
    fn write_instances(&mut self, frame: &Frame<'_>, counts: &mut Counts) {
        let needed = u64::from(frame.instances) * INSTANCE;
        let size = self.instances.as_ref().map_or(0, wgpu::Buffer::size);
        if self.instances.is_none() || size < needed {
            // Room for half as much again, as in the Metal backend.
            let room = (size / 2 * 3).next_multiple_of(INSTANCE);
            let buffer = create_buffer(
                &self.device,
                needed.max(room),
                wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_SRC,
            );
            if let Some(old) = &self.instances {
                // The writes of this frame go into the new buffer, so the copy has to be
                // submitted before them.
                let mut encoder = self.device.create_command_encoder(&Default::default());
                encoder.copy_buffer_to_buffer(old, 0, &buffer, 0, size);
                self.queue.submit([encoder.finish()]);
            }
            self.instances = Some(buffer);
        }
        let buffer = self.instances.as_ref().expect("created above");
        // Neighboring writes become one, because each costs wgpu a copy command.
        let mut joined: Option<(u32, Range<u32>)> = None;
        let write = |(at, data): (u32, Range<u32>)| {
            let data = &frame.data[data.start as usize..data.end as usize];
            let at = u64::from(at) * INSTANCE;
            self.queue
                .write_buffer(buffer, at, bytemuck::cast_slice(data));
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
    fn write_tables(&mut self, frame: &Frame<'_>, counts: &mut Counts) {
        let spaces = frame.spaces.map(bytemuck::cast_slice);
        let colors = frame.colors.map(bytemuck::cast_slice);
        for (table, buffer) in [(spaces, &mut self.spaces), (colors, &mut self.colors)] {
            let Some(table): Option<&[u8]> = table else {
                continue;
            };
            let size = buffer.as_ref().map_or(0, wgpu::Buffer::size);
            if size < table.len() as u64 || size == 0 {
                // A binding needs at least one entry.
                let size = table.len().max(size_of::<Space>()) as u64;
                let usage = wgpu::BufferUsages::STORAGE;
                *buffer = Some(create_buffer(&self.device, size, usage));
                self.tables = None;
            }
            let buffer = buffer.as_ref().expect("created above");
            self.queue.write_buffer(buffer, 0, table);
            counts.bytes += table.len() as u64;
        }
        if let Some(spaces) = frame.spaces {
            self.table_lengths[0] = spaces.len() as u32;
        }
        if let Some(colors) = frame.colors {
            self.table_lengths[1] = colors.len() as u32;
        }
        let uniforms = Uniforms {
            size: frame.size.map(|v| v as f32),
            scale: frame.scale_factor,
            texture: frame.glyph_texture_size.max(1) as f32,
            spaces: self.table_lengths[0],
            colors: self.table_lengths[1],
            padding: [0; 2],
        };
        if self.last_uniforms != Some(uniforms) {
            let bytes = bytemuck::bytes_of(&uniforms);
            self.queue.write_buffer(&self.uniforms, 0, bytes);
            self.last_uniforms = Some(uniforms);
            counts.bytes += bytes.len() as u64;
        }
        if self.tables.is_none()
            && let (Some(spaces), Some(colors)) = (&self.spaces, &self.colors)
        {
            let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
            self.tables = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("RXUI tables"),
                layout: &self.layouts[0],
                entries: &[
                    entry(0, self.uniforms.as_entire_binding()),
                    entry(1, spaces.as_entire_binding()),
                    entry(2, colors.as_entire_binding()),
                    entry(3, wgpu::BindingResource::Sampler(&self.sampler)),
                ],
            }));
        }
    }
    fn write_glyphs(&mut self, frame: &Frame<'_>, counts: &mut Counts) {
        if frame.glyph_texture_size != self.glyph_size {
            self.glyph_size = frame.glyph_texture_size;
            self.glyphs = [None, None];
            self.glyph_group = None;
        }
        for upload in frame.glyphs {
            let (index, format) = match upload.texture {
                GlyphTexture::Mask => (0, wgpu::TextureFormat::R8Unorm),
                GlyphTexture::Color => (1, wgpu::TextureFormat::Rgba8UnormSrgb),
            };
            let texture = self.glyphs[index].get_or_insert_with(|| {
                self.glyph_group = None;
                create_texture(&self.device, format, [self.glyph_size; 2])
            });
            write_texture(&self.queue, texture, upload.rect, &upload.pixels);
            counts.bytes += upload.pixels.len() as u64;
        }
        if self.glyph_group.is_none() {
            let textures = (self.glyphs.each_ref()).map(|t| t.as_ref().unwrap_or(&self.blank));
            self.glyph_group = Some(bind_textures(&self.device, &self.layouts[1], textures));
        }
    }
    fn write_video_draws(&mut self, frame: &Frame<'_>, counts: &mut Counts) {
        self.video_draws.clear();
        for draw in frame.draws {
            if let Draw::Video { video, rect, space } = draw
                && let Some(video) = self.videos.get(video)
            {
                self.video_draws.push(VideoDraw {
                    rect: *rect,
                    size: video.size.map(|v| v as f32),
                    space: *space,
                    padding: 0,
                });
            }
        }
        if self.video_draws.is_empty() || self.video_draws == self.written_video_draws {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(&self.video_draws);
        let size = bytes.len() as u64;
        if self.video_buffer.as_ref().is_none_or(|b| b.size() < size) {
            let usage = wgpu::BufferUsages::VERTEX;
            self.video_buffer = Some(create_buffer(&self.device, size, usage));
        }
        let buffer = self.video_buffer.as_ref().expect("created above");
        self.queue.write_buffer(buffer, 0, bytes);
        counts.bytes += size;
        self.written_video_draws.clone_from(&self.video_draws);
    }
    fn encode(
        &mut self,
        frame: &Frame<'_>,
        target: &wgpu::TextureView,
        pipelines: usize,
        counts: &mut Counts,
    ) {
        let pipelines = &self.pipelines[pipelines];
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let [r, g, b, a] = frame.background.map(f64::from);
            let light = |v: f64| {
                a * if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            let clear = wgpu::Color {
                r: light(r),
                g: light(g),
                b: light(b),
                a,
            };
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
                timestamp_writes: self.timer.as_ref().map(|timer| {
                    wgpu::RenderPassTimestampWrites {
                        query_set: &timer.queries,
                        beginning_of_pass_write_index: Some(0),
                        end_of_pass_write_index: Some(1),
                    }
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, self.tables.as_ref(), &[]);
            let mut bound = None;
            let mut videos = 0;
            for draw in frame.draws {
                match draw {
                    Draw::Instances(range) => {
                        let Some(instances) = self.instances.as_ref().filter(|_| !range.is_empty())
                        else {
                            continue;
                        };
                        if bound != Some(false) {
                            pass.set_pipeline(&pipelines.instances);
                            pass.set_vertex_buffer(0, instances.slice(..));
                            pass.set_bind_group(1, self.glyph_group.as_ref(), &[]);
                            bound = Some(false);
                        }
                        pass.draw(0..4, range.clone());
                    }
                    Draw::Video { video, .. } => {
                        let (Some(video), Some(draws)) =
                            (self.videos.get(video), &self.video_buffer)
                        else {
                            continue;
                        };
                        if bound != Some(true) {
                            pass.set_pipeline(&pipelines.video);
                            pass.set_vertex_buffer(0, draws.slice(..));
                            bound = Some(true);
                        }
                        pass.set_bind_group(1, &video.group, &[]);
                        pass.draw(0..4, videos..videos + 1);
                        videos += 1;
                    }
                }
                counts.draws += 1;
            }
        }
        if let Some(timer) = &self.timer {
            encoder.resolve_query_set(&timer.queries, 0..2, &timer.resolved, 0);
            encoder.copy_buffer_to_buffer(&timer.resolved, 0, &timer.readable, 0, 16);
        }
        self.queue.submit([encoder.finish()]);
        self.reports.running.fetch_add(1, Ordering::Relaxed);
        let reports = self.reports.clone();
        self.queue.on_submitted_work_done(move || {
            // The loss of the device may have set it to zero.
            let _ = reports
                .running
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
        });
    }
}

impl Backend for WebGpu {
    type Target<'a> = &'a wgpu::TextureView;
    type Error = WebGpuError;

    fn ready(&mut self) -> bool {
        if self.reports.running.load(Ordering::Relaxed) >= FRAMES
            && let Err(error) = self.device.poll(wgpu::PollType::Poll)
        {
            report(&self.reports, WebGpuError::Gpu(error.to_string()));
        }
        // An error is reported by the next `draw`.
        self.reports.running.load(Ordering::Relaxed) < FRAMES
            || self.reports.error.lock().expect("lock poisoned").is_some()
    }
    fn draw(
        &mut self,
        frame: &Frame<'_>,
        target: &wgpu::TextureView,
    ) -> Result<Counts, WebGpuError> {
        let result = self.try_draw(frame, target);
        self.valid = result.is_ok();
        result
    }
    fn set_video(&mut self, video: VideoId, picture: &Nv12<'_>) -> Result<(), WebGpuError> {
        self.check()?;
        let [width, height] = picture.size;
        let limit = self.device.limits().max_texture_dimension_2d;
        let bytes = width as usize * height as usize;
        if [width, height]
            .iter()
            .any(|&v| v == 0 || !v.is_multiple_of(2) || v > limit)
            || picture.luma.len() != bytes
            || picture.chroma.len() != bytes / 2
        {
            return Err(WebGpuError::InvalidPicture);
        }
        if self
            .videos
            .get(&video)
            .is_none_or(|v| v.size != picture.size)
        {
            let planes = [
                (wgpu::TextureFormat::R8Unorm, [width, height]),
                (wgpu::TextureFormat::Rg8Unorm, [width / 2, height / 2]),
            ]
            .map(|(format, size)| create_texture(&self.device, format, size));
            let group = bind_textures(&self.device, &self.layouts[1], planes.each_ref());
            let size = picture.size;
            self.videos.insert(
                video,
                Video {
                    size,
                    planes,
                    group,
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

/// Keeps the first error, but the loss of the device replaces any other.
fn report(reports: &Reports, error: WebGpuError) {
    let mut last = reports.error.lock().expect("lock poisoned");
    if last.is_none() || matches!(error, WebGpuError::DeviceLost(_)) {
        *last = Some(error);
    }
}
fn check_frame(frame: &Frame<'_>, limit: u32) -> Result<(), WebGpuError> {
    let writes = frame.writes.iter().all(|write| {
        let count = write.data.end.checked_sub(write.data.start);
        let end = count.and_then(|count| write.at.checked_add(count));
        end.is_some_and(|end| end <= frame.instances) && write.data.end as usize <= frame.data.len()
    });
    let draws = frame.draws.iter().all(|draw| match draw {
        Draw::Instances(range) => range.start <= range.end && range.end <= frame.instances,
        Draw::Video { .. } => true,
    });
    let size = frame.glyph_texture_size;
    let glyphs = frame.glyphs.iter().all(|glyph| {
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
    (writes && draws && glyphs && size <= limit)
        .then_some(())
        .ok_or(WebGpuError::InvalidFrame)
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
    [width, height]: [u32; 2],
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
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
    })
}
fn write_texture(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    [x, y, width, height]: [u32; 4],
    pixels: &[u8],
) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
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
