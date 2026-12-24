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
    buffers: Vec<IdleBuffer>,
    bytes: u64,
}
#[derive(Debug)]
struct IdleBuffer {
    buffer: wgpu::Buffer,
    lease: Weak<()>,
    /// Set when a buffer that is written in place maps again: whether it has.
    mapped: Option<Arc<AtomicBool>>,
}

#[derive(Debug)]
pub(crate) struct Geometry {
    pub buffer: wgpu::Buffer,
    pub lease: Arc<()>,
    pool: Weak<Mutex<GeometryPool>>,
}

impl Geometry {
    fn new(buffer: wgpu::Buffer, pool: &Arc<Mutex<GeometryPool>>) -> Self {
        Self {
            buffer,
            lease: Arc::new(()),
            pool: Arc::downgrade(pool),
        }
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
        let in_place = graphics.writes_in_place();
        let reusable = Self::take(pool, size, in_place);
        let reused = reusable.is_some();
        let buffer = if !in_place && let Some(buffer) = reusable {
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
            let write = if in_place {
                wgpu::BufferUsages::MAP_WRITE
            } else {
                wgpu::BufferUsages::COPY_DST
            };
            let buffer = reusable.unwrap_or_else(|| {
                graphics.device().create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: capacity,
                    usage: usage | write,
                    mapped_at_creation: true,
                })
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
    /// Waits until idle buffers can be written again.
    #[cfg(test)]
    pub fn settle(pool: &Mutex<Self>, graphics: &GraphicsContext) {
        let poll = || (graphics.device()).poll(wgpu::PollType::wait_indefinitely());
        poll().unwrap();
        assert!(Self::take(pool, u64::MAX, graphics.writes_in_place()).is_none());
        poll().unwrap();
    }
    /// Removes the smallest idle buffer that holds `size` bytes and no submission uses.
    /// It is mapped if it is written in place.
    fn take(pool: &Mutex<Self>, size: u64, in_place: bool) -> Option<wgpu::Buffer> {
        let mut idle = pool.lock().unwrap_or_else(|e| e.into_inner());
        let mut best: Option<(usize, u64)> = None;
        for (index, entry) in idle.buffers.iter_mut().enumerate() {
            if entry.lease.strong_count() > 0 {
                continue;
            }
            if in_place {
                let mapped = entry.mapped.get_or_insert_with(|| {
                    let mapped = Arc::new(AtomicBool::new(false));
                    let done = mapped.clone();
                    (entry.buffer).map_async(wgpu::MapMode::Write, .., move |result| {
                        done.store(result.is_ok(), Ordering::Release);
                    });
                    mapped
                });
                if !mapped.load(Ordering::Acquire) {
                    continue;
                }
            }
            let found = entry.buffer.size();
            if found >= size && best.is_none_or(|(_, best)| found < best) {
                best = Some((index, found));
            }
        }
        let (index, size) = best?;
        idle.bytes -= size;
        Some(idle.buffers.swap_remove(index).buffer)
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
                idle.buffers.push(IdleBuffer {
                    buffer: self.buffer.clone(),
                    lease: Arc::downgrade(&self.lease),
                    mapped: None,
                });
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
            GeometryPool::settle(&pool, &graphics);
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
