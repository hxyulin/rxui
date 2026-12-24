use crate::pipeline_cache::CachedPipeline;
use crate::{Error, GraphicsContext, Material, RenderPass};
use std::collections::{HashMap, hash_map::Entry};

pub(crate) type Pipelines =
    HashMap<(u64, wgpu::TextureFormat, u32, Option<wgpu::TextureFormat>), CachedPipeline>;

pub(crate) fn validate_aspects(pass: &RenderPass<'_>, material: &Material) -> Result<(), Error> {
    if let Some(state) = &material.depth_stencil {
        if pass.depth_read_only() && !state.is_depth_read_only() {
            return Err(Error::ReadOnlyDepth);
        }
        if pass.stencil_read_only() && !state.is_stencil_read_only(material.cull_mode) {
            return Err(Error::ReadOnlyStencil);
        }
    }
    Ok(())
}

pub(crate) fn pipeline<'cache>(
    graphics: &GraphicsContext,
    pipelines: &'cache mut Pipelines,
    material: &Material,
    format: wgpu::TextureFormat,
    sample_count: u32,
    depth_stencil_format: Option<wgpu::TextureFormat>,
    default_material: bool,
) -> Result<&'cache wgpu::RenderPipeline, Error> {
    let cached = entry(
        graphics,
        pipelines,
        material,
        format,
        sample_count,
        depth_stencil_format,
        default_material,
    )?;
    // Waits only if another thread is creating this pipeline.
    Ok(cached.cell().get_or_init(|| {
        create(
            graphics,
            material,
            format,
            sample_count,
            depth_stencil_format,
        )
    }))
}

/// Creates one pipeline, unless another thread has done so or is doing so.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type Create = Box<dyn FnOnce() + Send>;

/// Checks a pipeline of built-in shading and returns the work that creates it, or `None` if
/// the cache has it already. [`pipeline`] waits for that work, or does it if it comes first.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn deferred(
    graphics: &GraphicsContext,
    pipelines: &mut Pipelines,
    material: &Material,
    format: &crate::RenderFormat,
) -> Result<Option<Create>, Error> {
    let color = format.single_color()?;
    let (samples, depth) = (format.sample_count, format.depth_stencil);
    if pipelines.contains_key(&(material.id, color, samples, depth)) {
        return Ok(None);
    }
    let cached = entry(graphics, pipelines, material, color, samples, depth, true)?;
    let (cell, graphics, material) = (cached.cell().clone(), graphics.clone(), material.clone());
    Ok(Some(Box::new(move || {
        cell.get_or_init(|| create(&graphics, &material, color, samples, depth));
    })))
}

/// Finds a variant, or checks it and adds it without a pipeline.
fn entry<'cache>(
    graphics: &GraphicsContext,
    pipelines: &'cache mut Pipelines,
    material: &Material,
    format: wgpu::TextureFormat,
    sample_count: u32,
    depth_stencil_format: Option<wgpu::TextureFormat>,
    default_material: bool,
) -> Result<&'cache CachedPipeline, Error> {
    if !material.graphics.same_device(graphics) {
        return Err(Error::DeviceMismatch);
    }
    if let Some(state) = &material.depth_stencil
        && Some(state.format) != depth_stencil_format
    {
        return Err(Error::DepthStencilMismatch {
            material: state.format,
            pass: depth_stencil_format,
        });
    }
    let entry = match pipelines.entry((material.id, format, sample_count, depth_stencil_format)) {
        Entry::Occupied(entry) => return Ok(entry.into_mut()),
        Entry::Vacant(entry) => entry,
    };
    let features = crate::target::format_features(graphics, format);
    if format.is_depth_stencil_format()
        || format.is_multi_planar_format()
        || !graphics
            .device()
            .features()
            .contains(format.required_features())
        || !features
            .allowed_usages
            .contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
    {
        return Err(Error::UnsupportedColorFormat { format });
    }
    if default_material
        && (!matches!(
            format.sample_type(None, Some(graphics.device().features())),
            Some(wgpu::TextureSampleType::Float { .. })
        ) || (material.blend.is_some()
            && !features
                .flags
                .contains(wgpu::TextureFormatFeatureFlags::BLENDABLE)))
    {
        return Err(Error::UnsupportedMeshFormat { format });
    }
    if material.blend.is_some()
        && !features
            .flags
            .contains(wgpu::TextureFormatFeatureFlags::BLENDABLE)
    {
        return Err(Error::UnsupportedMaterialFormat { format });
    }
    crate::target::validate_sample_count(
        format,
        sample_count,
        &crate::target::sample_counts(features),
    )?;
    if let Some(depth_format) = depth_stencil_format {
        let counts = crate::depth_stencil::supported_counts(
            graphics,
            depth_format,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        )?;
        crate::target::validate_sample_count(depth_format, sample_count, &counts)?;
    }
    Ok(entry.insert(CachedPipeline::empty(&material.lifetime)))
}

fn create(
    graphics: &GraphicsContext,
    material: &Material,
    format: wgpu::TextureFormat,
    sample_count: u32,
    depth_stencil_format: Option<wgpu::TextureFormat>,
) -> wgpu::RenderPipeline {
    profiling::scope!("rxui_draw::create_mesh_pipeline");
    let depth_stencil = material.depth_stencil.clone().or_else(|| {
        depth_stencil_format.map(|format| wgpu::DepthStencilState {
            format,
            depth_write_enabled: format.has_depth_aspect().then_some(false),
            depth_compare: None,
            stencil: Default::default(),
            bias: Default::default(),
        })
    });
    let vertex_layouts: Vec<_> = material
        .vertex_layouts
        .iter()
        .map(|l| Some(l.as_wgpu()))
        .collect();
    profiling::scope!("rxui_draw::wgpu::create_render_pipeline");
    graphics
        .device()
        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("RXUI drawing mesh material pipeline"),
            layout: Some(&material.layout),
            vertex: wgpu::VertexState {
                module: &material.shader,
                entry_point: Some(&material.vertex_entry),
                compilation_options: Default::default(),
                buffers: &vertex_layouts,
            },
            fragment: Some(wgpu::FragmentState {
                module: &material.shader,
                entry_point: Some(&material.fragment_entry),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: material.blend,
                    write_mask: material.write_mask,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                front_face: material.front_face,
                topology: material.topology,
                strip_index_format: material.strip_index_format,
                cull_mode: material.cull_mode,
                ..Default::default()
            },
            depth_stencil,
            multisample: wgpu::MultisampleState {
                count: sample_count,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        })
}

/// Threads that create pipelines. Dropping this skips the pipelines that no thread has
/// started and waits for the others, so no thread outlives the renderers it works for.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Default)]
pub(crate) struct Background {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    threads: Vec<std::thread::JoinHandle<()>>,
}
#[cfg(not(target_arch = "wasm32"))]
impl Background {
    /// Runs `work` in order on a new thread. Without one, a pipeline is created on first use.
    pub(crate) fn run(&mut self, graphics: &GraphicsContext, work: Vec<Create>) {
        if work.is_empty() {
            return;
        }
        let (graphics, stop) = (graphics.clone(), self.stop.clone());
        let thread = std::thread::Builder::new().name("rxui-pipelines".into());
        // The first frame waits for the pipelines it draws with.
        self.threads
            .extend(thread.spawn(crate::priority::inherit(move || {
                for create in work {
                    if stop.load(std::sync::atomic::Ordering::Relaxed) || graphics.is_device_lost()
                    {
                        return;
                    }
                    create();
                }
            })));
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl Drop for Background {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}
