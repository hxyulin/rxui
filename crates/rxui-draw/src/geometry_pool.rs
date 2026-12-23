//! Reuse completed geometry allocations without mutating any retained resource.

use crate::GraphicsContext;
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicBool, Ordering},
};

// This bounds recycled storage, including buffers waiting for GPU completion.
// Live prepared texts keep their own allocations.
const MAX_IDLE_BYTES: u64 = 1024 * 1024;
const MAX_IDLE_BUFFERS: usize = 64;
const MAX_POOLED_BUFFER: u64 = 64 * 1024;

#[derive(Debug, Default)]
pub(crate) struct GeometryPool {
    buffers: Vec<(wgpu::Buffer, Weak<()>)>,
    bytes: u64,
}

#[derive(Debug)]
pub(crate) struct Geometry {
    pub buffer: wgpu::Buffer,
    pub lease: Arc<()>,
    pool: Weak<Mutex<GeometryPool>>,
    /// Bytes for the buffer that no draw has needed yet, and where they start.
    unsent: Mutex<(u64, Vec<u8>)>,
    has_unsent: AtomicBool,
}

impl Geometry {
    fn new(buffer: wgpu::Buffer, pool: &Arc<Mutex<GeometryPool>>) -> Self {
        Self {
            buffer,
            lease: Arc::new(()),
            pool: Arc::downgrade(pool),
            unsent: Mutex::default(),
            has_unsent: AtomicBool::new(false),
        }
    }
    /// Adds bytes after all earlier ones, or returns `None` when they do not fit.
    /// Every draw must call [`Self::send`] first.
    pub fn append(&self, bytes: &[u8]) -> Option<std::ops::Range<u64>> {
        let mut unsent = self.unsent.lock().unwrap_or_else(|e| e.into_inner());
        let start = unsent.0 + unsent.1.len() as u64;
        let end = start + bytes.len() as u64;
        if end > self.buffer.size() {
            return None;
        }
        unsent.1.extend_from_slice(bytes);
        self.has_unsent.store(true, Ordering::Release);
        Some(start..end)
    }
    /// Queues appended bytes in one write. Each queue write costs a staging buffer.
    pub fn send(&self, queue: &wgpu::Queue) {
        if !self.has_unsent.load(Ordering::Acquire) {
            return;
        }
        let mut unsent = self.unsent.lock().unwrap_or_else(|e| e.into_inner());
        queue.write_buffer(&self.buffer, unsent.0, &unsent.1);
        unsent.0 += unsent.1.len() as u64;
        unsent.1.clear();
        self.has_unsent.store(false, Ordering::Release);
    }
}

impl GeometryPool {
    /// Uploads `parts` back to back into an idle completed buffer of this pool,
    /// or a new one. Every buffer in a pool must use the same `usage`.
    pub fn upload(
        pool: &Arc<Mutex<Self>>,
        graphics: &GraphicsContext,
        label: &'static str,
        usage: wgpu::BufferUsages,
        parts: &[&[u8]],
    ) -> (Geometry, bool) {
        let size = parts.iter().map(|part| part.len() as u64).sum::<u64>();
        let reusable = Self::take(pool, size);
        let reused = reusable.is_some();
        let buffer = if let Some(buffer) = reusable {
            let mut offset = 0;
            for part in parts {
                graphics.queue().write_buffer(&buffer, offset, part);
                offset += part.len() as u64;
            }
            buffer
        } else {
            // Keep large geometry exact-sized. Small geometry can grow within a bucket.
            let capacity = if size <= MAX_POOLED_BUFFER {
                size.next_power_of_two()
            } else {
                size
            }
            .min(graphics.device().limits().max_buffer_size & !3);
            let buffer = graphics.device().create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: capacity,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: true,
            });
            {
                let mut mapped = buffer.slice(..).get_mapped_range_mut().unwrap();
                let mut offset = 0;
                for part in parts {
                    mapped
                        .slice(offset..offset + part.len())
                        .copy_from_slice(part);
                    offset += part.len();
                }
            }
            buffer.unmap();
            buffer
        };
        (Geometry::new(buffer, pool), reused)
    }
    /// An empty buffer of `size` bytes for [`Geometry::append`].
    pub fn open(
        pool: &Arc<Mutex<Self>>,
        graphics: &GraphicsContext,
        label: &'static str,
        usage: wgpu::BufferUsages,
        size: u64,
    ) -> (Geometry, bool) {
        let reusable = Self::take(pool, size);
        let reused = reusable.is_some();
        let buffer = reusable.unwrap_or_else(|| {
            graphics.device().create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        (Geometry::new(buffer, pool), reused)
    }
    /// Removes the smallest idle buffer that holds `size` bytes and no submission uses.
    fn take(pool: &Mutex<Self>, size: u64) -> Option<wgpu::Buffer> {
        let mut idle = pool.lock().unwrap_or_else(|e| e.into_inner());
        let index = idle
            .buffers
            .iter()
            .enumerate()
            .filter(|(_, (b, lease))| b.size() >= size && lease.strong_count() == 0)
            .min_by_key(|(_, (b, _))| b.size())
            .map(|(i, _)| i)?;
        let (buffer, _) = idle.buffers.swap_remove(index);
        idle.bytes -= buffer.size();
        Some(buffer)
    }
}

impl Drop for Geometry {
    fn drop(&mut self) {
        let size = self.buffer.size();
        if size > MAX_POOLED_BUFFER {
            return;
        }
        if let Some(pool) = self.pool.upgrade() {
            let mut idle = pool.lock().unwrap_or_else(|e| e.into_inner());
            if idle.buffers.len() < MAX_IDLE_BUFFERS && idle.bytes + size <= MAX_IDLE_BYTES {
                idle.bytes += size;
                idle.buffers
                    .push((self.buffer.clone(), Arc::downgrade(&self.lease)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upload(
        pool: &Arc<Mutex<GeometryPool>>,
        graphics: &GraphicsContext,
        bytes: &[u8],
    ) -> (Geometry, bool) {
        GeometryPool::upload(pool, graphics, "test", wgpu::BufferUsages::VERTEX, &[bytes])
    }

    #[test]
    #[ignore = "requires a GPU; run with -- --ignored"]
    fn idle_geometry_storage_is_bounded_and_large_buffers_are_released() {
        pollster::block_on(async {
            let graphics = GraphicsContext::headless().await.unwrap();
            let pool = Arc::default();
            let bytes = vec![0; 16 * 1024];
            let live: Vec<_> = (0..70)
                .map(|_| upload(&pool, &graphics, &bytes).0)
                .collect();
            assert_eq!(pool.lock().unwrap().bytes, 0);
            drop(live);
            assert_eq!(pool.lock().unwrap().buffers.len(), MAX_IDLE_BUFFERS);
            assert_eq!(pool.lock().unwrap().bytes, MAX_IDLE_BYTES);
            let (large, reused) = upload(&pool, &graphics, &vec![0; 128 * 1024]);
            assert!(!reused);
            drop(large);
            assert_eq!(pool.lock().unwrap().bytes, MAX_IDLE_BYTES);
            let (small, reused) = upload(&pool, &graphics, &[0; 1024]);
            assert!(reused);
            assert_eq!(pool.lock().unwrap().bytes, MAX_IDLE_BYTES - 16 * 1024);
            // Pool ownership is weak: a retained allocation cannot keep idle buffers alive.
            let weak = Arc::downgrade(&pool);
            drop(pool);
            assert!(weak.upgrade().is_none());
            drop(small);
        });
    }
}
