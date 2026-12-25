//! Places glyph images in a texture, and keeps its content for the next upload.
use crate::scene::{GlyphTexture, GlyphUpload};

/// Uploads cover whole tiles of this size. On an M5 Max, Metal sometimes damaged a tile when
/// several writes each covered a part of it.
const TILE: u32 = 16;

/// A free part of the texture, filled in rows from the top.
#[derive(Clone, Copy, Debug)]
struct Region {
    /// Left, top, right and bottom.
    rect: [u32; 4],
    x: u32,
    y: u32,
    row: u32,
}
impl Region {
    fn new(rect: [u32; 4]) -> Self {
        let [x, y, ..] = rect;
        Self { rect, x, y, row: 0 }
    }
    fn place(&mut self, w: u32, h: u32) -> Option<[u32; 2]> {
        let (mut x, mut y, mut row) = (self.x, self.y, self.row);
        if x + w > self.rect[2] {
            (x, y, row) = (self.rect[0], y + row, 0);
        }
        if x + w > self.rect[2] || y + h > self.rect[3] {
            return None;
        }
        (self.x, self.y, self.row) = (x + w, y, row.max(h));
        Some([x, y])
    }
}

/// The content of one glyph texture. It takes no memory before the first image.
#[derive(Debug)]
pub(super) struct Atlas {
    kind: GlyphTexture,
    texel: usize,
    size: u32,
    texels: Vec<u8>,
    regions: Vec<Region>,
    /// Left, top, right and bottom of what the texture lacks.
    pending: Option<[u32; 4]>,
    /// Right and bottom of all images.
    used: [u32; 2],
}
impl Atlas {
    pub fn new(kind: GlyphTexture, size: u32) -> Self {
        Self {
            kind,
            texel: match kind {
                GlyphTexture::Mask => 1,
                GlyphTexture::Color => 4,
            },
            size,
            texels: Vec::new(),
            regions: vec![Region::new([0, 0, size, size])],
            pending: None,
            used: [0; 2],
        }
    }
    /// Places an image with an empty border of one texel, and returns its left and top.
    pub fn place(&mut self, [w, h]: [u32; 2], pixels: &[u8]) -> Option<[u32; 2]> {
        debug_assert_eq!(pixels.len(), w as usize * h as usize * self.texel);
        let [left, top] = self
            .regions
            .iter_mut()
            .find_map(|region| region.place(w + 2, h + 2))?;
        let stride = self.size as usize * self.texel;
        if self.texels.is_empty() {
            self.texels.resize(self.size as usize * stride, 0);
        }
        let width = w as usize * self.texel;
        let start = (top as usize + 1) * stride + (left as usize + 1) * self.texel;
        for (to, from) in self.texels[start..]
            .chunks_mut(stride)
            .zip(pixels.chunks_exact(width))
        {
            to[..width].copy_from_slice(from);
        }
        let (right, bottom) = (left + w + 2, top + h + 2);
        let [l, t, r, b] = self.pending.unwrap_or([left, top, right, bottom]);
        self.pending = Some([l.min(left), t.min(top), r.max(right), b.max(bottom)]);
        self.used = [self.used[0].max(right), self.used[1].max(bottom)];
        Some([left + 1, top + 1])
    }
    /// The coverage of an image: its texels, or the alpha of its colors.
    pub fn coverage(&self, [x, y, w, h]: [usize; 4]) -> Vec<u8> {
        let stride = self.size as usize * self.texel;
        let row = |row| {
            let start = (y + row) * stride + x * self.texel;
            let texels = self.texels[start..][..w * self.texel].chunks_exact(self.texel);
            texels.map(|t| t[t.len() - 1])
        };
        (0..h).flat_map(row).collect()
    }
    /// Makes the texture larger. All images stay where they are.
    pub fn grow(&mut self, size: u32) {
        let old = std::mem::replace(&mut self.size, size);
        if !self.texels.is_empty() {
            let (from, to) = (old as usize * self.texel, size as usize * self.texel);
            let mut texels = vec![0; size as usize * to];
            for (to, from) in texels
                .chunks_exact_mut(to)
                .zip(self.texels.chunks_exact(from))
            {
                to[..from.len()].copy_from_slice(from);
            }
            self.texels = texels;
        }
        self.regions.push(Region::new([old, 0, size, old]));
        self.regions.push(Region::new([0, old, size, size]));
        self.upload_again();
    }
    /// Removes all images.
    pub fn clear(&mut self) {
        *self = Self::new(self.kind, self.size);
    }
    pub fn upload_again(&mut self) {
        let [right, bottom] = self.used;
        self.pending = (right > 0).then_some([0, 0, right, bottom]);
    }
    /// What the texture lacks, as one block of whole tiles.
    pub fn take_upload(&mut self) -> Option<GlyphUpload> {
        let [left, top, right, bottom] = self.pending.take()?;
        let (left, top) = (left / TILE * TILE, top / TILE * TILE);
        let end = |v: u32| v.next_multiple_of(TILE).min(self.size);
        let (width, height) = (end(right) - left, end(bottom) - top);
        let stride = self.size as usize * self.texel;
        let mut pixels = Vec::with_capacity(width as usize * height as usize * self.texel);
        for row in top as usize..(top + height) as usize {
            let start = row * stride + left as usize * self.texel;
            pixels.extend_from_slice(&self.texels[start..][..width as usize * self.texel]);
        }
        Some(GlyphUpload {
            texture: self.kind,
            rect: [left, top, width, height],
            pixels,
        })
    }
}
