//! Upload buffers that are used again.
//!
//! [`wgpu::Queue::write_buffer`] creates a buffer for each frame, and a second list of commands. A
//! frame that writes through these buffers and its own commands costs a fifth less. A browser has
//! the memory of the GPU in another process, so its own way is the better one there.
use std::sync::{Arc, Mutex};

/// Bytes of the smallest buffer. Most frames need less.
const LEAST: u64 = 16 << 10;
/// Offsets of mapped ranges need this alignment.
const ALIGNMENT: u64 = wgpu::MAP_ALIGNMENT;

#[derive(Debug, Default)]
pub(super) struct Uploads {
    /// The buffers of the frame that is being written, with the bytes that are taken.
    used: Vec<(wgpu::Buffer, u64)>,
    /// Those that the GPU has read. They are mapped.
    free: Arc<Mutex<Vec<wgpu::Buffer>>>,
}
impl Uploads {
    /// Writes bytes before the next command of the encoder. In a browser, they are written before
    /// all of its commands.
    pub fn write(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Buffer,
        at: u64,
        bytes: &[u8],
    ) {
        if bytes.is_empty() {
            return;
        }
        if cfg!(target_arch = "wasm32") {
            return queue.write_buffer(target, at, bytes);
        }
        let size = bytes.len() as u64;
        if (self.used.last()).is_none_or(|(buffer, taken)| buffer.size() - taken < size) {
            let buffer = self.take(device, size);
            self.used.push((buffer, 0));
        }
        let (buffer, taken) = self.used.last_mut().expect("pushed above");
        let start = *taken;
        // A lost device maps nothing.
        let Ok(mut view) = buffer.slice(start..start + size).get_mapped_range_mut() else {
            return queue.write_buffer(target, at, bytes);
        };
        view.copy_from_slice(bytes);
        drop(view);
        encoder.copy_buffer_to_buffer(buffer, start, target, at, size);
        *taken = (start + size)
            .next_multiple_of(ALIGNMENT)
            .min(buffer.size());
    }
    /// A mapped buffer with room for some bytes.
    fn take(&mut self, device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        let mut free = self.free.lock().expect("lock poisoned");
        if let Some(at) = free.iter().position(|buffer| buffer.size() >= size) {
            return free.swap_remove(at);
        }
        drop(free);
        // Several writes of a large frame go into one.
        let last = self.used.last().map_or(0, |(buffer, _)| buffer.size());
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("RXUI uploads"),
            size: size.max(last * 2).max(LEAST).next_multiple_of(ALIGNMENT),
            usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: true,
        })
    }
    /// Submits the commands of the frame, and takes its buffers back when the GPU has read them.
    pub fn submit(&mut self, queue: &wgpu::Queue, encoder: wgpu::CommandEncoder) {
        for (buffer, _) in &self.used {
            buffer.unmap();
        }
        queue.submit([encoder.finish()]);
        let needed: u64 = self.used.iter().map(|(_, taken)| taken).sum();
        // Those of an unusually large frame do not stay.
        let is_usual = move |buffer: &wgpu::Buffer| buffer.size() <= (needed * 4).max(LEAST);
        self.free.lock().expect("lock poisoned").retain(is_usual);
        for (buffer, _) in self.used.drain(..) {
            let free = self.free.clone();
            let mapped = buffer.clone();
            buffer.map_async(wgpu::MapMode::Write, .., move |result| {
                if result.is_ok() {
                    free.lock().expect("lock poisoned").push(mapped);
                }
            });
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn buffers_are_used_again_and_large_ones_go() {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()));
        let Ok(adapter) = adapter else {
            eprintln!("skipped, because there is no gpu");
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))
            .expect("the adapter has a device");
        let large = vec![7; 1 << 20];
        let target = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: large.len() as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let mut uploads = Uploads::default();
        let mut frame = |writes: &[&[u8]]| {
            let mut encoder = device.create_command_encoder(&Default::default());
            for bytes in writes {
                uploads.write(&device, &queue, &mut encoder, &target, 0, bytes);
            }
            uploads.submit(&queue, encoder);
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let free = uploads.free.lock().unwrap();
            free.iter().map(wgpu::Buffer::size).collect::<Vec<_>>()
        };
        for _ in 0..5 {
            // The second write starts at an aligned place.
            assert_eq!(frame(&[&[1; 12], &[2; 48]]), [LEAST]);
        }
        for _ in 0..3 {
            assert_eq!(frame(&[&large]).iter().max(), Some(&(1 << 20)));
        }
        assert_eq!(frame(&[]), [LEAST]);
        assert_eq!(frame(&[&[3; 4]]), [LEAST]);

        // The last write counts.
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&target, 0, &read, 0, 64);
        queue.submit([encoder.finish()]);
        read.map_async(wgpu::MapMode::Read, .., |result| result.unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let bytes = read.get_mapped_range(..).unwrap();
        assert_eq!((bytes[0], bytes[3], bytes[4]), (3, 3, 7));
    }
}
