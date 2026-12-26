//! Glyphs as pixels that only have to be copied.
//!
//! Numbers and logs draw the same few images again and again, with one color on one background.

/// The largest width and height of a kept image. Larger ones are rare.
const MOST_SIDE: u16 = 48;
/// Images that can be kept at a time.
const SLOTS: usize = 512;
/// Pixels that can be kept at a time, 128 KB. All are dropped when there are more.
const MOST_PIXELS: usize = 1 << 15;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Key {
    /// The number of a table, which has the color and the background. No table has zero.
    table: u32,
    /// The place in the texture.
    texels: u64,
}
/// The pixels of glyphs above one color, for one thread.
#[derive(Debug, Default)]
pub(super) struct Ready {
    /// The place of an image follows from its key. Two images with the same place replace each
    /// other.
    slots: Vec<(Key, u32)>,
    pixels: Vec<u32>,
    /// The number of uploads that the images are from.
    uploads: u64,
}
impl Ready {
    /// Drops all images if the texture has changed.
    pub fn follow(&mut self, uploads: u64) {
        if self.uploads != uploads {
            self.uploads = uploads;
            self.clear();
        }
    }
    fn clear(&mut self) {
        self.slots.clear();
        self.pixels.clear();
    }
    #[inline]
    fn slot(table: u32, [x, y, ..]: [u16; 4]) -> usize {
        let mixed = (u32::from(x) ^ u32::from(y) << 11 ^ table << 22).wrapping_mul(0x9e37_79b1);
        (mixed >> 23) as usize % SLOTS
    }
    #[inline]
    pub fn known(&self, table: u32, texels: [u16; 4]) -> Option<&[u32]> {
        let (key, start) = self.slots.get(Self::slot(table, texels))?;
        if key.table != table || key.texels != bytemuck::cast::<_, u64>(texels) {
            return None;
        }
        Some(&self.pixels[*start as usize..])
    }
    /// The rows of an image. `cover` is the texture from the first texel on, with `side` texels
    /// per row. `None` if the image is too large.
    #[inline]
    pub fn get(
        &mut self,
        table: (u32, &[u32; 256]),
        texels: [u16; 4],
        (cover, side): (&[u8], usize),
    ) -> Option<&[u32]> {
        let [_, _, width, height] = texels;
        if width > MOST_SIDE || height > MOST_SIDE {
            return None;
        }
        let key = Key {
            table: table.0,
            texels: bytemuck::cast(texels),
        };
        let slot = Self::slot(key.table, texels);
        let count = usize::from(width) * usize::from(height);
        let start = match self.slots.get(slot) {
            Some((known, start)) if *known == key => *start as usize,
            _ => self.add(slot, key, table.1, cover, side),
        };
        Some(&self.pixels[start..start + count])
    }
    #[inline(never)]
    fn add(
        &mut self,
        slot: usize,
        key: Key,
        table: &[u32; 256],
        cover: &[u8],
        side: usize,
    ) -> usize {
        let texels: [u16; 4] = bytemuck::cast(key.texels);
        let [_, _, width, height] = texels.map(usize::from);
        if self.pixels.len() + width * height > MOST_PIXELS {
            self.clear();
        }
        self.slots.resize(SLOTS, Default::default());
        let start = self.pixels.len();
        for row in cover.chunks(side).take(height) {
            let pixels = row[..width].iter().map(|c| table[usize::from(*c)]);
            self.pixels.extend(pixels);
        }
        self.slots[slot] = (key, start as u32);
        start
    }
}
