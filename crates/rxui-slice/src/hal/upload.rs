//! Memory through which data gets into textures, and into buffers that the CPU cannot reach.
use super::{
    HalError,
    device::{Buffer, Gpu, RawBuffer},
};
use std::rc::Rc;
use wgpu_types::BufferUses;

/// Glyphs and small patches share a chunk. Larger data gets one of its own size.
const CHUNK: u64 = 256 * 1024;
/// A chunk that no frame used for so long is freed.
const KEPT_FRAMES: u64 = 120;

#[derive(Debug)]
struct Chunk {
    buffer: Buffer,
    used: u64,
    /// Whether the next frame reads it.
    open: bool,
    /// The last frame that reads it.
    frame: u64,
}
/// Reserved bytes, valid until the next frame is submitted.
#[derive(Clone, Copy, Debug)]
pub(super) struct Place {
    pub chunk: usize,
    pub offset: u64,
    len: u64,
}
#[derive(Debug, Default)]
pub(super) struct Uploads {
    chunks: Vec<Chunk>,
}
impl Uploads {
    pub fn reserve(&mut self, gpu: &Rc<Gpu>, len: u64) -> Result<Place, HalError> {
        // Copies into textures need offsets that are multiples of 4 and of a texel.
        let len = len.next_multiple_of(16);
        let has_room = |chunk: &Chunk| {
            let used = match chunk.open {
                true => chunk.used,
                false if chunk.frame <= gpu.finished() => 0,
                false => return false,
            };
            chunk.buffer.len() - used >= len
        };
        let open = self.chunks.iter().position(|c| c.open && has_room(c));
        let index = match open.or_else(|| self.chunks.iter().position(has_room)) {
            Some(index) => index,
            None => {
                let usage = BufferUses::MAP_WRITE | BufferUses::COPY_SRC;
                self.chunks.push(Chunk {
                    buffer: Buffer::new(gpu, len.max(CHUNK), usage)?,
                    used: 0,
                    open: false,
                    frame: 0,
                });
                self.chunks.len() - 1
            }
        };
        let chunk = &mut self.chunks[index];
        if !chunk.open {
            chunk.open = true;
            chunk.used = 0;
        }
        let offset = chunk.used;
        chunk.used += len;
        Ok(Place {
            chunk: index,
            offset,
            len,
        })
    }
    /// Writes into reserved bytes, from `at` within the place.
    pub fn write(&mut self, place: Place, at: u64, bytes: &[u8]) {
        assert!(at + bytes.len() as u64 <= place.len, "outside of the place");
        let chunk = &mut self.chunks[place.chunk];
        assert!(chunk.open, "the place is from an earlier frame");
        // SAFETY: An open chunk was not submitted since its last frame ended.
        unsafe { chunk.buffer.write(place.offset + at, bytes) };
    }
    pub fn raw(&self, chunk: usize) -> &RawBuffer {
        self.chunks[chunk].buffer.raw()
    }
    /// A frame with all places so far was submitted.
    pub fn submitted(&mut self, frame: u64) {
        for chunk in &mut self.chunks {
            if chunk.open {
                chunk.open = false;
                chunk.frame = frame;
            }
        }
        self.chunks.retain(|c| c.frame + KEPT_FRAMES >= frame);
    }
}
