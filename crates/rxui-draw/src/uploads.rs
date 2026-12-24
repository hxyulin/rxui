use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::data_texture::DataStorage;

type IdlePage = (DataStorage, Staging, Vec<(u64, wgpu::BindGroup)>);

/// CPU side of a page.
#[derive(Debug, Default)]
pub(crate) struct Staging {
    pub(crate) bytes: Vec<u8>,
    /// What the buffer starts with.
    pub(crate) uploaded: Vec<u8>,
    /// The whole page as points, for shaders that read them.
    points: Option<wgpu::BindGroup>,
    /// Set for a buffer that is written in place: whether it is mapped now.
    mapped: Option<Arc<AtomicBool>>,
}
impl Staging {
    /// Bytes in the buffer after an upload.
    #[cfg(test)]
    pub(crate) fn sent(&self) -> usize {
        self.mapped
            .as_ref()
            .map_or(&self.uploaded, |_| &self.bytes)
            .len()
    }
    fn available(&self) -> bool {
        (self.mapped.as_ref()).is_none_or(|mapped| mapped.load(Ordering::Acquire))
    }
    /// The range of `bytes` that the buffer does not hold yet, aligned for a copy.
    fn changed(&self) -> std::ops::Range<usize> {
        const ALIGN: usize = wgpu::COPY_BUFFER_ALIGNMENT as usize;
        // Slices compare much faster than single bytes.
        const BLOCK: usize = 256;
        let new = &self.bytes[..];
        let old = &self.uploaded[..new.len().min(self.uploaded.len())];
        let same = |(a, b): &(&[u8], &[u8])| a == b;
        let blocks = || new.chunks(BLOCK).zip(old.chunks(BLOCK));
        let start = (blocks().take_while(same).count() * BLOCK).min(new.len());
        if start == new.len() || new.len() > old.len() {
            return start..new.len();
        }
        let equal = (new.rchunks(BLOCK)).zip(old.rchunks(BLOCK));
        let end = new.len() - equal.take_while(same).count() * BLOCK;
        start..end.next_multiple_of(ALIGN).min(new.len())
    }
}

/// Smallest size of a page, if the device allows it.
pub(crate) const PAGE_BYTES: u64 = 64 * 1024;
/// Contents that fill pages of their own.
const DRAWS: usize = 0;
const GLYPHS: usize = 1;
const GLYPH_DRAWS: usize = 2;
const POINTS: usize = 3;

pub(crate) type UploadPool = Arc<Mutex<IdlePages>>;

/// Recordings an idle page may go unused before it is released. A spike frame's
/// extra pages are freed after this many later recordings; pages that steady
/// frames keep using are never idle that long.
pub(crate) const IDLE_RECORDINGS: u64 = 120;

/// Completed upload pages with their CPU staging, most recently returned last.
#[derive(Debug, Default)]
pub(crate) struct IdlePages {
    pages: Vec<(DataStorage, Staging)>,
    // Parallel to pages; binding retention follows the same lease and expiry.
    clip_bindings: Vec<Vec<(u64, wgpu::BindGroup)>>,
    created: u64,
    reused: u64,
    released: u64,
    clip_bindings_created: u64,
    // Recording count when each page was returned, parallel to `pages` and
    // nondecreasing because pages are appended as they return.
    returned: Vec<u64>,
    recordings: u64,
}
impl std::ops::Deref for IdlePages {
    type Target = [(DataStorage, Staging)];
    fn deref(&self) -> &Self::Target {
        &self.pages
    }
}
impl IdlePages {
    fn push(&mut self, page: IdlePage) {
        self.pages.push((page.0, page.1));
        self.clip_bindings.push(page.2);
        self.returned.push(self.recordings);
    }
    // Prefers the most recently returned page so surplus pages stay idle and age out.
    fn take(&mut self, length: u64, texture: bool) -> Option<IdlePage> {
        let index = self.pages.iter().rposition(|(p, s)| {
            p.size() >= length && s.available() && p.as_buffer().is_none() == texture
        })?;
        self.reused += 1;
        self.returned.remove(index);
        let (storage, bytes) = self.pages.remove(index);
        Some((storage, bytes, self.clip_bindings.remove(index)))
    }
    fn finish_recording(&mut self) {
        self.recordings += 1;
        let oldest = self.recordings.saturating_sub(IDLE_RECORDINGS);
        if self.returned.first().is_some_and(|&r| r < oldest) {
            let before = self.pages.len();
            let mut index = 0;
            self.pages.retain(|_| {
                index += 1;
                self.returned[index - 1] >= oldest
            });
            let mut index = 0;
            self.clip_bindings.retain(|_| {
                index += 1;
                self.returned[index - 1] >= oldest
            });
            self.returned.retain(|&r| r >= oldest);
            self.released += (before - self.pages.len()) as u64;
        }
    }
}

#[derive(Debug)]
struct Page {
    storage: DataStorage,
    staging: Staging,
    clip_bindings: Vec<(u64, wgpu::BindGroup)>,
    pool: UploadPool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_uploads_only_what_differs() {
        let held: Vec<u8> = (0..1200).map(|i| (i / 7) as u8).collect();
        let changed = |bytes: &[u8], uploaded: &[u8]| {
            let staging = Staging {
                bytes: bytes.to_vec(),
                uploaded: uploaded.to_vec(),
                points: None,
                mapped: None,
            };
            staging.changed()
        };
        assert!(changed(&held, &held).is_empty());
        // Shorter content leaves the rest of the buffer alone.
        assert!(changed(&held[..300], &held).is_empty());
        assert_eq!(changed(&held, &[]), 0..1200);
        assert_eq!(changed(&held, &held[..600]), 512..1200);
        for at in [0, 3, 255, 256, 700, 1199] {
            let mut bytes = held.clone();
            bytes[at] ^= 1;
            let range = changed(&bytes, &held);
            assert!(
                range.contains(&at) && range.len() <= 512,
                "{at} in {range:?}"
            );
            assert!(range.start % 4 == 0 && range.end % 4 == 0);
        }
    }

    #[test]
    fn recording_leases_deduplicate_small_and_large_collections() {
        let resources: Vec<_> = (0..600).map(Arc::new).collect();
        let weak = Arc::downgrade(&resources[599]);
        let mut uploads = DrawUploads::default();
        for r in &resources {
            uploads.retain(r.clone());
            uploads.retain(r.clone());
        }
        for r in resources.iter().rev() {
            uploads.retain(r.clone());
        }
        assert_eq!(uploads.leases.len(), resources.len());
        drop(resources);
        assert!(weak.upgrade().is_some());
        drop(uploads);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    #[ignore = "requires a GPU; run with -- --ignored"]
    fn clip_binding_retention_is_bounded_and_expires_with_its_page() {
        pollster::block_on(async {
            let g = crate::GraphicsContext::headless().await.unwrap();
            let errors = g.device().push_error_scope(wgpu::ErrorFilter::Validation);
            let clip = crate::RoundedClip::new(
                crate::Rect::new(0., 0., 8., 8.),
                crate::CornerRadii::uniform(2.),
            );
            let bytes = crate::clip::stack_bytes(
                &[clip],
                [0., 0., 16., 16., 0., 1.],
                g.rounded_clip_capacity(),
            );
            let alignment = u64::from(g.device().limits().min_uniform_buffer_offset_alignment);
            // Historical placements within one page must not grow a global cache.
            for offset in 0..80 {
                let mut recording = DrawUploads::new(&g.upload_pool);
                if offset > 0 {
                    recording.append(&g, &vec![0; offset * alignment as usize], 4);
                }
                recording.append_clips(&g, &bytes, alignment);
            }
            let filled = g.upload_stats();
            assert_eq!(filled.pages_created, 1);
            assert_eq!(filled.idle_clip_bindings, 64);
            assert_eq!(filled.clip_bindings_created, 80);
            // Lease the cached page while another recording creates a fresh page.
            // Return the fresh page last so only it stays warm.
            let mut cached = DrawUploads::new(&g.upload_pool);
            cached.append(&g, &[0; 4], 4);
            let mut fresh = DrawUploads::new(&g.upload_pool);
            fresh.append(&g, &[0; 4], 4);
            drop(cached);
            drop(fresh);
            for _ in 0..=IDLE_RECORDINGS {
                let mut recording = DrawUploads::new(&g.upload_pool);
                recording.append(&g, &[0; 4], 4);
            }
            let recovered = g.upload_stats();
            assert_eq!(recovered.pages_released, 1);
            assert_eq!(recovered.idle_pages, 1);
            assert_eq!(recovered.idle_clip_bindings, 0);
            assert!(errors.pop().await.is_none());
        });
    }

    #[test]
    #[ignore = "requires a GPU; run with -- --ignored"]
    fn spike_pages_are_released_after_idle_recordings_and_steady_pages_kept() {
        use crate::{FramebufferOptions, GraphicsContext, Rect, ShapeDraw, ShapeRenderer};
        pollster::block_on(async {
            let g = GraphicsContext::headless().await.unwrap();
            let mut target = g
                .create_framebuffer(FramebufferOptions::new(16, 16))
                .unwrap();
            let mut shapes = ShapeRenderer::new(&g);
            let mut frame = |count: usize| {
                let draws = vec![ShapeDraw::rect(Rect::new(0., 0., 4., 4.), [1.; 4]); count];
                let mut frame = target.begin_frame().unwrap();
                shapes
                    .draw_many(&mut frame.render_pass().begin().unwrap(), &draws)
                    .unwrap();
                frame.finish().unwrap();
                // Pages that are written in place wait for the GPU.
                (g.device().poll(wgpu::PollType::wait_indefinitely())).unwrap();
            };
            // 5,000 records of 96 bytes need eight 64 KiB pages.
            frame(5000);
            assert_eq!(g.upload_pool.lock().unwrap().len(), 8);
            frame(10);
            let steady = g.upload_pool.lock().unwrap().last().unwrap().0.clone();
            for _ in 0..IDLE_RECORDINGS {
                frame(10);
            }
            let pool = g.upload_pool.lock().unwrap();
            assert_eq!(pool.len(), 1);
            assert_eq!(pool[0].0, steady);
        });
    }
}
impl Page {
    fn buffer(&self) -> &wgpu::Buffer {
        (self.storage.as_buffer()).expect("only points are in textures")
    }
}
impl Drop for Page {
    fn drop(&mut self) {
        // The GPU reads a buffer that was written. It maps again when the GPU is done.
        if let Some(mapped) = &self.staging.mapped
            && !self.staging.available()
        {
            let mapped = mapped.clone();
            (self.buffer()).map_async(wgpu::MapMode::Write, .., move |result| {
                mapped.store(result.is_ok(), Ordering::Release);
            });
        }
        self.pool.lock().unwrap_or_else(|e| e.into_inner()).push((
            self.storage.clone(),
            std::mem::take(&mut self.staging),
            std::mem::take(&mut self.clip_bindings),
        ));
    }
}
/// Points in a page, whose storage has `capacity` points in total.
pub(crate) struct PointPage {
    pub(crate) group: wgpu::BindGroup,
    pub(crate) first: u32,
    pub(crate) capacity: u32,
}
/// Pages are leased exclusively until the recording submits or is abandoned.
/// Submitted pages can be reused: subsequent queue writes are ordered after the
/// earlier submission. Never upload a page before its owning recording finishes.
#[derive(Debug, Default)]
pub(crate) struct DrawUploads {
    pages: Vec<Page>,
    /// The page that each kind of content fills.
    open: [Option<usize>; 4],
    leases: Vec<Arc<dyn ResourceLease>>,
    lease_ids: Option<HashSet<usize>>,
    // Counts this recording toward idle page expiry when it ends.
    pool: Option<UploadPool>,
}
impl Drop for DrawUploads {
    fn drop(&mut self) {
        // The first page returns last and is taken first, so a recording like this one
        // finds its content in the same buffers.
        while self.pages.pop().is_some() {}
        if let Some(pool) = &self.pool {
            pool.lock()
                .unwrap_or_else(|e| e.into_inner())
                .finish_recording();
        }
    }
}
pub(crate) trait ResourceLease: std::fmt::Debug + Send + Sync {}
impl<T: std::fmt::Debug + Send + Sync> ResourceLease for T {}
impl DrawUploads {
    pub(crate) fn new(pool: &UploadPool) -> Self {
        let mut uploads = Self::default();
        uploads.pool = Some(pool.clone());
        uploads
    }
    /// Retains `resource` unless it was the last one retained, without touching
    /// its reference count in that case.
    pub(crate) fn retain_ref<T: ResourceLease + 'static>(&mut self, resource: &Arc<T>) {
        if self
            .leases
            .last()
            .is_some_and(|r| std::ptr::addr_eq(Arc::as_ptr(r), Arc::as_ptr(resource)))
        {
            return;
        }
        self.retain(resource.clone());
    }
    pub(crate) fn retain(&mut self, resource: Arc<dyn ResourceLease>) {
        // Small passes need no hash allocation. Larger collections must avoid a
        // quadratic scan when each label retains independent geometry.
        if self
            .leases
            .last()
            .is_some_and(|r| Arc::ptr_eq(r, &resource))
        {
            return;
        }
        if self.lease_ids.is_none() && self.leases.len() >= 8 {
            self.lease_ids = Some(
                self.leases
                    .iter()
                    .map(|r| Arc::as_ptr(r) as *const () as usize)
                    .collect(),
            );
        }
        let fresh = if let Some(ids) = &mut self.lease_ids {
            ids.insert(Arc::as_ptr(&resource) as *const () as usize)
        } else {
            !self.leases.iter().any(|r| Arc::ptr_eq(r, &resource))
        };
        if fresh {
            self.leases.push(resource);
        }
    }
    pub(crate) fn retain_until_complete(&mut self, queue: &wgpu::Queue) {
        if !self.leases.is_empty() {
            let leases = std::mem::take(&mut self.leases);
            self.lease_ids = None;
            queue.on_submitted_work_done(move || drop(leases));
        }
    }
    pub(crate) fn append(
        &mut self,
        graphics: &crate::GraphicsContext,
        bytes: &[u8],
        alignment: u64,
    ) -> (wgpu::Buffer, std::ops::Range<u64>) {
        let (page, start) = self.reserve(graphics, DRAWS, bytes.len() as u64, alignment);
        page.staging.bytes.extend_from_slice(bytes);
        (page.buffer().clone(), start..start + bytes.len() as u64)
    }
    /// Appends the glyphs of a small text to one stream of pages, and a copy of `draw` for
    /// each to another. Both have the same record size, and nothing else goes there, so a
    /// text has the same first record in both, and follows the text before it.
    pub(crate) fn append_text<const N: usize>(
        &mut self,
        graphics: &crate::GraphicsContext,
        glyphs: &[[u8; N]],
        draw: &[u8; N],
    ) -> ([wgpu::Buffer; 2], u32) {
        let length = (glyphs.len() * N) as u64;
        let (page, start) = self.reserve(graphics, GLYPHS, length, N as u64);
        page.staging.bytes.extend_from_slice(glyphs.as_flattened());
        let glyph_buffer = page.buffer().clone();
        let (page, same) = self.reserve(graphics, GLYPH_DRAWS, length, N as u64);
        debug_assert_eq!(start, same);
        for _ in glyphs {
            page.staging.bytes.extend_from_slice(draw);
        }
        let first = (start / N as u64) as u32;
        ([glyph_buffer, page.buffer().clone()], first)
    }
    /// Appends points in two parts. Returns a page of points and the index of the first one.
    pub(crate) fn append_points(
        &mut self,
        graphics: &crate::GraphicsContext,
        points: [&[crate::Point2D]; 2],
    ) -> Result<PointPage, crate::Error> {
        let limits = graphics.device().limits();
        let limit = crate::points::max_bytes(graphics, &limits) & !7;
        let length = 8 * points.iter().map(|part| part.len() as u64).sum::<u64>();
        if length > limit {
            return Err(crate::Error::PointBufferTooLarge);
        }
        let (page, start) = self.reserve(graphics, POINTS, length, 8);
        let size = page.storage.size().min(limit);
        if start + length > size {
            return Err(crate::Error::PointBufferTooLarge);
        }
        for part in points {
            page.staging
                .bytes
                .extend_from_slice(bytemuck::cast_slice(part));
        }
        let (storage, points) = (&page.storage, &mut page.staging.points);
        let group = points.get_or_insert_with(|| {
            crate::points::bind(graphics, "RXUI drawing uploaded points", storage, size)
        });
        Ok(PointPage {
            group: group.clone(),
            first: (start / 8) as u32,
            capacity: (size / 8) as u32,
        })
    }
    /// A page with room for `length` bytes, and where they start.
    fn reserve(
        &mut self,
        graphics: &crate::GraphicsContext,
        content: usize,
        length: u64,
        alignment: u64,
    ) -> (&mut Page, u64) {
        if self.open[content].is_none_or(|open| {
            let p = &self.pages[open];
            (p.staging.bytes.len() as u64).div_ceil(alignment) * alignment + length
                > p.storage.size()
        }) {
            let mut pool = graphics
                .upload_pool
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let texture = content == POINTS && graphics.data_textures();
            let idle = pool.take(length, texture);
            let (storage, mut staging, clip_bindings) = idle.unwrap_or_else(|| {
                pool.created += 1;
                let mapped = graphics.writes_in_place() && !texture;
                let limits = graphics.device().limits();
                // Rounded up, so that a page still fits when its content grows a little.
                let size = length.max(PAGE_BYTES).next_power_of_two();
                let label = "RXUI drawing draw upload page";
                let storage = if texture {
                    let size = size.min(crate::points::max_bytes(graphics, &limits));
                    let format = crate::points::TEXELS;
                    DataStorage::Texture(DataStorage::texture(graphics, label, format, size))
                } else {
                    let storage = if limits.max_storage_buffers_per_shader_stage > 0 {
                        wgpu::BufferUsages::STORAGE
                    } else {
                        wgpu::BufferUsages::empty()
                    };
                    DataStorage::Buffer(graphics.device().create_buffer(&wgpu::BufferDescriptor {
                        label: Some(label),
                        size: size.min(limits.max_buffer_size),
                        usage: wgpu::BufferUsages::VERTEX
                            | wgpu::BufferUsages::UNIFORM
                            | storage
                            | if mapped {
                                wgpu::BufferUsages::MAP_WRITE
                            } else {
                                wgpu::BufferUsages::COPY_DST
                            },
                        mapped_at_creation: mapped,
                    }))
                };
                let capacity = storage.size() as usize;
                let staging = Staging {
                    bytes: Vec::with_capacity(capacity),
                    uploaded: Vec::with_capacity(if mapped { 0 } else { capacity }),
                    points: None,
                    mapped: mapped.then(|| Arc::new(AtomicBool::new(true))),
                };
                (storage, staging, Vec::new())
            });
            staging.bytes.clear();
            self.pages.push(Page {
                staging,
                clip_bindings,
                storage,
                pool: graphics.upload_pool.clone(),
            });
            self.open[content] = Some(self.pages.len() - 1);
        }
        let page = &mut self.pages[self.open[content].unwrap()];
        // Renderers with different instance strides can share a page. Callers
        // using first_instance offsets must align starts to their record stride.
        let start = (page.staging.bytes.len() as u64).div_ceil(alignment) * alignment;
        page.staging.bytes.resize(start as usize, 0);
        (page, start)
    }
    // Cache immutable bindings with their leased page. The binding range never
    // changes; queue ordering protects the contents just like other page uploads.
    // A hard bound avoids accumulating bindings for every historical mixed stride.
    pub(crate) fn append_clips(
        &mut self,
        graphics: &crate::GraphicsContext,
        bytes: &[u8],
        alignment: u64,
    ) -> wgpu::BindGroup {
        let (buffer, range) = self.append(graphics, bytes, alignment);
        let page = &mut self.pages[self.open[DRAWS].unwrap()];
        if let Some((_, group)) = page
            .clip_bindings
            .iter()
            .find(|(offset, _)| *offset == range.start)
        {
            return group.clone();
        }
        let group = graphics.clip_group(Some((&buffer, range.start)));
        graphics
            .upload_pool
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clip_bindings_created += 1;
        if page.clip_bindings.len() < 64 {
            page.clip_bindings.push((range.start, group.clone()));
        }
        group
    }
    /// Writes each page in place, or copies what differs from the last recording that used
    /// the same page.
    pub(crate) fn upload(&mut self, queue: &wgpu::Queue) {
        profiling::scope!("rxui_draw::upload_instances");
        for page in &mut self.pages {
            let staging = &mut page.staging;
            if let (Some(mapped), DataStorage::Buffer(buffer)) = (&staging.mapped, &page.storage) {
                let mut target = (buffer.get_mapped_range_mut(..)).expect("a mapped page");
                target
                    .slice(..staging.bytes.len())
                    .copy_from_slice(&staging.bytes);
                drop(target);
                buffer.unmap();
                mapped.store(false, Ordering::Release);
                continue;
            }
            let changed = staging.changed();
            if changed.is_empty() {
                continue;
            }
            let bytes = &staging.bytes[changed.clone()];
            page.storage.write(queue, changed.start as u64, bytes);
            // The next recording clears `bytes`.
            std::mem::swap(&mut staging.bytes, &mut staging.uploaded);
        }
    }
}

/// Logical upload-pool measurements shared by clones of a context.
///
/// Counts library-owned pages and cached clip bindings, not process RSS, driver
/// allocations, physical GPU memory, or resources retained internally by wgpu.
/// Counters are cumulative for this device; idle gauges exclude active recordings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct UploadStats {
    /// Pages allocated since context creation.
    pub pages_created: u64,
    /// Page leases satisfied from the idle pool.
    pub pages_reused: u64,
    /// Idle pages released by the 120-recording expiry policy.
    pub pages_released: u64,
    /// Clip bindings created for upload pages, including uncached overflow.
    pub clip_bindings_created: u64,
    /// Pages currently retained in the idle pool.
    pub idle_pages: usize,
    /// Sum of idle page GPU sizes in bytes (logical allocation sizes).
    pub idle_buffer_bytes: u64,
    /// Sum of idle CPU staging vector capacities in bytes.
    pub idle_staging_capacity_bytes: usize,
    /// Clip bindings retained by idle pages; at most 64 per page.
    pub idle_clip_bindings: usize,
}
impl crate::GraphicsContext {
    /// Snapshots upload counters without polling or waiting for GPU completion.
    /// Submitted pages return at submit because managed queue writes are ordered;
    /// abandoned recordings return on drop. Surplus pages and their clip bindings
    /// expire after 120 later recordings. This is resource accounting, not a
    /// measurement of physical memory reclamation by the backend.
    pub fn upload_stats(&self) -> UploadStats {
        let pool = self.upload_pool.lock().unwrap_or_else(|e| e.into_inner());
        UploadStats {
            pages_created: pool.created,
            pages_reused: pool.reused,
            pages_released: pool.released,
            clip_bindings_created: pool.clip_bindings_created,
            idle_pages: pool.pages.len(),
            idle_buffer_bytes: pool.pages.iter().map(|(page, _)| page.size()).sum(),
            idle_staging_capacity_bytes: pool
                .pages
                .iter()
                .map(|(_, s)| s.bytes.capacity() + s.uploaded.capacity())
                .sum(),
            idle_clip_bindings: pool.clip_bindings.iter().map(Vec::len).sum(),
        }
    }
}
