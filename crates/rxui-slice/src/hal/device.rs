//! The device, and resources that end only when the GPU no longer uses them.
use super::{Api, HalError, HalOptions, Memory};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    ptr::NonNull,
    rc::Rc,
};
use wgpu_hal::{self as hal, Adapter as _, Device as _, Instance as _, Queue as _};
use wgpu_types as wt;

type Of<T> = <T as hal::Api>::Device;
pub(super) type RawBuffer = <Api as hal::Api>::Buffer;
pub(super) type RawTexture = <Api as hal::Api>::Texture;
pub(super) type RawView = <Api as hal::Api>::TextureView;
pub(super) type RawGroup = <Api as hal::Api>::BindGroup;
pub(super) type Encoder = <Api as hal::Api>::CommandEncoder;
pub(super) type Commands = <Api as hal::Api>::CommandBuffer;

/// Something that a frame may still use.
enum Garbage {
    Buffer(RawBuffer),
    Texture(RawTexture),
    View(RawView),
    Group(RawGroup),
}

/// A device with its queue. Frames have numbers from 1 in the order in which they are submitted.
///
/// The fields end in this order. The queue and the device keep what they need of the instance.
pub(super) struct Gpu {
    /// For the tables, and for two textures. On Vulkan they own the memory of their groups, so
    /// they have to end after all groups.
    pub layouts: Vec<<Api as hal::Api>::BindGroupLayout>,
    /// `None` only while this is created or dropped.
    fence: Option<<Api as hal::Api>::Fence>,
    queue: <Api as hal::Api>::Queue,
    pub device: Of<Api>,
    _instance: <Api as hal::Api>::Instance,
    pub info: wt::AdapterInfo,
    /// The largest side of a texture.
    pub texture_limit: u32,
    /// Whether the CPU can write into all memory of the GPU.
    pub direct: bool,
    submitted: Cell<u64>,
    finished: Cell<u64>,
    garbage: RefCell<VecDeque<(u64, Garbage)>>,
}
impl std::fmt::Debug for Gpu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (f.debug_struct("Gpu").field("name", &self.info.name)).finish_non_exhaustive()
    }
}

impl Gpu {
    pub fn new(options: &HalOptions) -> Result<Rc<Self>, HalError> {
        let mut flags = wt::InstanceFlags::empty();
        if options.validate {
            flags |= wt::InstanceFlags::VALIDATION | wt::InstanceFlags::DEBUG;
        }
        let descriptor = hal::InstanceDescriptor {
            name: "RXUI",
            flags,
            memory_budget_thresholds: Default::default(),
            backend_options: Default::default(),
            telemetry: None,
            display: None,
        };
        // SAFETY: There are no conditions beyond a working driver.
        let instance = unsafe { <Api as hal::Api>::Instance::init(&descriptor) }
            .map_err(|_| HalError::NoDevice)?;
        // SAFETY: The instance exists.
        let mut adapters = unsafe { instance.enumerate_adapters(None) };
        if let Some(name) = &options.gpu {
            adapters.retain(|adapter| adapter.info.name.contains(name.as_str()));
        }
        // The sort is stable, so the order of the driver decides between equal ones.
        adapters.sort_by_key(|adapter| match adapter.info.device_type {
            wt::DeviceType::DiscreteGpu => 0,
            wt::DeviceType::IntegratedGpu => 1,
            wt::DeviceType::VirtualGpu => 2,
            wt::DeviceType::Other => 3,
            wt::DeviceType::Cpu => 4,
        });
        let chosen = adapters.into_iter().next().ok_or(HalError::NoDevice)?;
        let direct = match options.memory {
            Memory::Automatic => reaches_all_memory(&chosen.adapter),
            Memory::Upload => false,
        };
        let limits = chosen.capabilities.limits;
        // SAFETY: The limits are those of the adapter, and no feature is asked for.
        let opened = unsafe {
            let hints = wt::MemoryHints::MemoryUsage;
            (chosen.adapter).open(wt::Features::empty(), &limits, &hints)
        }?;
        let mut gpu = Self {
            fence: None,
            layouts: Vec::new(),
            queue: opened.queue,
            device: opened.device,
            _instance: instance,
            info: chosen.info,
            texture_limit: limits.max_texture_dimension_2d,
            direct,
            submitted: Cell::new(0),
            finished: Cell::new(0),
            garbage: RefCell::default(),
        };
        // From here on, `drop` frees what was created before an error.
        // SAFETY: The device exists.
        gpu.fence = Some(unsafe { gpu.device.create_fence() }?);
        gpu.create_layouts()?;
        Ok(Rc::new(gpu))
    }
    fn create_layouts(&mut self) -> Result<(), HalError> {
        let entry = |binding, visibility, ty| wt::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let buffer = |ty| wt::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let table = buffer(wt::BufferBindingType::Storage { read_only: true });
        let texture = wt::BindingType::Texture {
            sample_type: wt::TextureSampleType::Float { filterable: true },
            view_dimension: wt::TextureViewDimension::D2,
            multisampled: false,
        };
        let sampler = wt::BindingType::Sampler(wt::SamplerBindingType::Filtering);
        let (vertex, fragment) = (wt::ShaderStages::VERTEX, wt::ShaderStages::FRAGMENT);
        let tables = [
            entry(0, vertex, buffer(wt::BufferBindingType::Uniform)),
            entry(1, vertex, table),
            entry(2, vertex, table),
            entry(3, fragment, sampler),
        ];
        let textures = [entry(0, fragment, texture), entry(1, fragment, texture)];
        for entries in [&tables[..], &textures] {
            let descriptor = hal::BindGroupLayoutDescriptor {
                label: None,
                flags: hal::BindGroupLayoutFlags::empty(),
                entries,
            };
            // SAFETY: The entries are in order.
            let layout = unsafe { self.device.create_bind_group_layout(&descriptor) }?;
            self.layouts.push(layout);
        }
        Ok(())
    }
    fn fence(&self) -> &<Api as hal::Api>::Fence {
        self.fence.as_ref().expect("created by `new`")
    }
    pub fn submitted(&self) -> u64 {
        self.submitted.get()
    }
    /// All frames up to this one have ended, as far as [`Self::collect`] has seen.
    pub fn finished(&self) -> u64 {
        self.finished.get()
    }
    /// Looks which frames have ended, without waiting, and frees what they used.
    pub fn collect(&self) -> Result<(), HalError> {
        if self.finished.get() < self.submitted.get() {
            // SAFETY: The fence belongs to this device.
            let value = unsafe { self.device.get_fence_value(self.fence()) }?;
            self.finished.set(value.max(self.finished.get()));
        }
        self.free();
        Ok(())
    }
    /// Waits until a frame and all before it have ended.
    pub fn wait_for(&self, frame: u64) -> Result<(), HalError> {
        if frame > self.finished.get() {
            // SAFETY: The fence belongs to this device, and a submitted frame will signal it.
            unsafe { self.device.wait(self.fence(), frame, None) }?;
            self.finished.set(frame);
        }
        self.free();
        Ok(())
    }
    /// Starts commands, and returns the number of their frame.
    ///
    /// # Safety
    ///
    /// The commands come from an encoder of this device. They and the encoder have to live until
    /// the frame has ended. So do all resources in them, which those of this module do.
    pub unsafe fn submit(&self, commands: &Commands) -> Result<u64, HalError> {
        let frame = self.submitted.get() + 1;
        // SAFETY: The caller keeps the commands and resources alive. The numbers of the fence
        // increase, and there is only this queue.
        unsafe { (self.queue).submit(&[commands], &[], (self.fence(), frame)) }?;
        self.submitted.set(frame);
        Ok(frame)
    }
    pub fn encoder(&self) -> Result<Encoder, HalError> {
        let descriptor = hal::CommandEncoderDescriptor {
            label: None,
            queue: &self.queue,
        };
        // SAFETY: The queue belongs to this device.
        Ok(unsafe { self.device.create_command_encoder(&descriptor) }?)
    }

    fn discard(&self, garbage: Garbage) {
        // Also the frame that is recorded now can use it.
        let frame = self.submitted.get() + 1;
        self.garbage.borrow_mut().push_back((frame, garbage));
    }
    fn free(&self) {
        let mut garbage = self.garbage.borrow_mut();
        while let Some((_, garbage)) = garbage.pop_front_if(|(f, _)| *f <= self.finished.get()) {
            // SAFETY: The last frame that can use it has ended.
            unsafe { self.destroy(garbage) };
        }
    }
    /// # Safety
    ///
    /// No frame that runs or is recorded may use it.
    unsafe fn destroy(&self, garbage: Garbage) {
        // SAFETY: All of these belong to this device. The caller does the rest.
        unsafe {
            match garbage {
                Garbage::Buffer(raw) => self.device.destroy_buffer(raw),
                Garbage::Texture(raw) => self.device.destroy_texture(raw),
                Garbage::View(raw) => self.device.destroy_texture_view(raw),
                Garbage::Group(raw) => self.device.destroy_bind_group(raw),
            }
        }
    }
}
impl Drop for Gpu {
    fn drop(&mut self) {
        // SAFETY: The queue exists. After an error the device is lost, and runs nothing.
        let _ = unsafe { self.queue.wait_for_idle() };
        for (_, garbage) in std::mem::take(self.garbage.get_mut()) {
            // SAFETY: The queue is idle, and nothing can record without a reference to this.
            unsafe { self.destroy(garbage) };
        }
        for layout in self.layouts.drain(..) {
            // SAFETY: All groups are gone, because each had a reference to this.
            unsafe { self.device.destroy_bind_group_layout(layout) };
        }
        if let Some(fence) = self.fence.take() {
            // SAFETY: As above.
            unsafe { self.device.destroy_fence(fence) };
        }
    }
}

/// Whether a type of memory is fast for the GPU, open to the CPU without flushes, and in the
/// largest heap of the GPU. Without a large window into it, a discrete GPU has an own small heap.
#[cfg(target_os = "linux")]
fn reaches_all_memory(adapter: &<Api as hal::Api>::Adapter) -> bool {
    /// `DEVICE_LOCAL`, `HOST_VISIBLE` and `HOST_COHERENT`.
    const DIRECT: u32 = 1 | 2 | 4;
    let instance = adapter.shared_instance().raw_instance();
    let device = adapter.raw_physical_device();
    // SAFETY: The adapter keeps its instance, and the physical device belongs to it.
    let memory = unsafe { instance.get_physical_device_memory_properties(device) };
    let heaps = memory.memory_heaps_as_slice();
    // Bit 0 of a heap is `DEVICE_LOCAL` too.
    let local = heaps.iter().filter(|heap| heap.flags.as_raw() & 1 != 0);
    let largest = local.map(|heap| heap.size).max().unwrap_or(0);
    memory.memory_types_as_slice().iter().any(|kind| {
        kind.property_flags.as_raw() & DIRECT == DIRECT
            && heaps[kind.heap_index as usize].size == largest
    })
}
/// The backend is only a trial on macOS, for Apple chips.
#[cfg(target_os = "macos")]
fn reaches_all_memory(_: &<Api as hal::Api>::Adapter) -> bool {
    cfg!(target_arch = "aarch64")
}

/// A buffer that the GPU reads. The CPU can write it if it was created for that.
#[derive(Debug)]
pub(super) struct Buffer {
    /// `None` only while this is dropped.
    raw: Option<RawBuffer>,
    gpu: Rc<Gpu>,
    len: u64,
    mapped: Option<NonNull<u8>>,
}
impl Buffer {
    pub fn new(gpu: &Rc<Gpu>, len: u64, usage: wt::BufferUses) -> Result<Self, HalError> {
        let len = len.max(16).next_multiple_of(16);
        let descriptor = hal::BufferDescriptor {
            label: None,
            size: len,
            usage,
            memory_flags: hal::MemoryFlags::PREFER_COHERENT,
        };
        // SAFETY: The size is not zero.
        let (raw, _) = unsafe { gpu.device.create_buffer(&descriptor) }?;
        let mut buffer = Self {
            raw: Some(raw),
            gpu: gpu.clone(),
            len,
            mapped: None,
        };
        if usage.intersects(wt::BufferUses::MAP_WRITE | wt::BufferUses::MAP_READ) {
            // SAFETY: The buffer was created for this. It stays mapped until it is destroyed.
            let mapping = unsafe { gpu.device.map_buffer(buffer.raw(), 0..len) }?;
            if !mapping.is_coherent {
                return Err(HalError::NoDevice);
            }
            buffer.mapped = Some(mapping.ptr);
        }
        Ok(buffer)
    }
    pub fn raw(&self) -> &RawBuffer {
        self.raw.as_ref().expect("taken only by `drop`")
    }
    pub fn len(&self) -> u64 {
        self.len
    }
    /// Writes bytes for frames that are submitted later. The memory can be slow to read, so
    /// there is no way to do that here.
    ///
    /// # Panics
    ///
    /// Panics if the bytes do not fit, or if the buffer was not created for writes.
    ///
    /// # Safety
    ///
    /// No running frame may use these bytes.
    pub unsafe fn write(&mut self, at: u64, bytes: &[u8]) {
        let end = at.checked_add(bytes.len() as u64);
        assert!(
            end.is_some_and(|end| end <= self.len),
            "outside of the buffer"
        );
        let start = self.mapped.expect("the buffer is mapped");
        // SAFETY: The range is inside of the mapping, which only this buffer hands out. The
        // caller keeps the GPU away.
        unsafe {
            (start.as_ptr().add(at as usize)).copy_from_nonoverlapping(bytes.as_ptr(), bytes.len())
        };
    }
    /// Copies the content.
    ///
    /// # Safety
    ///
    /// No running frame may write to the buffer, and all of `to` has to be written before.
    pub unsafe fn read(&self, to: &mut [u8]) {
        assert!(to.len() as u64 <= self.len, "outside of the buffer");
        let start = self.mapped.expect("the buffer is mapped");
        // SAFETY: As in `write`.
        unsafe {
            start
                .as_ptr()
                .copy_to_nonoverlapping(to.as_mut_ptr(), to.len())
        };
    }
}
impl Drop for Buffer {
    fn drop(&mut self) {
        if let Some(raw) = self.raw.take() {
            self.gpu.discard(Garbage::Buffer(raw));
        }
    }
}

/// A texture with one view of all of it.
#[derive(Debug)]
pub(super) struct Texture {
    /// `None` only while this is dropped.
    raw: Option<(RawTexture, RawView)>,
    gpu: Rc<Gpu>,
    pub size: [u32; 2],
    pub format: wt::TextureFormat,
}
impl Texture {
    /// The content is undefined at first. `usage` is all that will be done with it.
    pub fn new(
        gpu: &Rc<Gpu>,
        format: wt::TextureFormat,
        size: [u32; 2],
        usage: wt::TextureUses,
    ) -> Result<Self, HalError> {
        if size
            .iter()
            .any(|&side| side == 0 || side > gpu.texture_limit)
        {
            return Err(HalError::InvalidTarget);
        }
        let descriptor = hal::TextureDescriptor {
            label: None,
            size: extent(size),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wt::TextureDimension::D2,
            format,
            usage,
            memory_flags: hal::MemoryFlags::empty(),
            texture_binding_view_dimension: None,
            view_formats: Vec::new(),
        };
        // SAFETY: The size was compared with the limit above. All devices have these formats.
        let raw = unsafe { gpu.device.create_texture(&descriptor) }?;
        let descriptor = hal::TextureViewDescriptor {
            label: None,
            format,
            dimension: wt::TextureViewDimension::D2,
            usage: usage & (wt::TextureUses::RESOURCE | wt::TextureUses::COLOR_TARGET),
            range: Default::default(),
            swizzle: Default::default(),
        };
        // SAFETY: The view has the format of the texture.
        let view = match unsafe { gpu.device.create_texture_view(&raw, &descriptor) } {
            Ok(view) => view,
            Err(error) => {
                gpu.discard(Garbage::Texture(raw));
                return Err(error.into());
            }
        };
        Ok(Self {
            raw: Some((raw, view)),
            gpu: gpu.clone(),
            size,
            format,
        })
    }
    pub fn gpu(&self) -> &Rc<Gpu> {
        &self.gpu
    }
    pub fn raw(&self) -> &RawTexture {
        &self.raw.as_ref().expect("taken only by `drop`").0
    }
    pub fn view(&self) -> &RawView {
        &self.raw.as_ref().expect("taken only by `drop`").1
    }
}
impl Drop for Texture {
    fn drop(&mut self) {
        if let Some((raw, view)) = self.raw.take() {
            self.gpu.discard(Garbage::View(view));
            self.gpu.discard(Garbage::Texture(raw));
        }
    }
}

/// A bind group.
#[derive(Debug)]
pub(super) struct Group {
    /// `None` only while this is dropped.
    raw: Option<RawGroup>,
    gpu: Rc<Gpu>,
}
impl Group {
    /// Takes over a group of this device.
    pub fn new(gpu: &Rc<Gpu>, raw: RawGroup) -> Self {
        Self {
            raw: Some(raw),
            gpu: gpu.clone(),
        }
    }
    pub fn raw(&self) -> &RawGroup {
        self.raw.as_ref().expect("taken only by `drop`")
    }
}
impl Drop for Group {
    fn drop(&mut self) {
        if let Some(raw) = self.raw.take() {
            self.gpu.discard(Garbage::Group(raw));
        }
    }
}

pub(super) fn extent([width, height]: [u32; 2]) -> wt::Extent3d {
    wt::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}
