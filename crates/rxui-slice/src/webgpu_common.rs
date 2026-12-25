//! What the backends on wgpu and on wgpu-hal have in common: the data of their shader, and the
//! checks of a frame.
use crate::scene::{Draw, Frame, GlyphTexture, GlyphUpload, Nv12};

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Uniforms {
    pub size: [f32; 2],
    pub scale: f32,
    pub texture: f32,
    pub spaces: u32,
    pub colors: u32,
    pub padding: [u32; 2],
}
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct VideoDraw {
    pub rect: [f32; 4],
    pub size: [f32; 2],
    pub space: u32,
    pub padding: u32,
}

/// Whether all ranges of a frame are inside of their data.
pub(crate) fn frame_is_valid(frame: &Frame<'_>) -> bool {
    let writes = frame.writes.iter().all(|write| {
        let count = write.data.end.checked_sub(write.data.start);
        let end = count.and_then(|count| write.at.checked_add(count));
        end.is_some_and(|end| end <= frame.instances) && write.data.end as usize <= frame.data.len()
    });
    let draws = frame.draws.iter().all(|draw| match draw {
        Draw::Instances(range) => range.start <= range.end && range.end <= frame.instances,
        Draw::Video { .. } => true,
    });
    writes && draws
}
/// Whether all glyphs are inside of a texture, which is at most `limit` texels wide.
pub(crate) fn glyphs_are_valid(size: u32, glyphs: &[GlyphUpload], limit: u32) -> bool {
    let valid = glyphs.iter().all(|glyph| {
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
    valid && size <= limit
}
/// Whether the planes of a picture have the right size, which is at most `limit` per side.
pub(crate) fn picture_is_valid(picture: &Nv12<'_>, limit: u32) -> bool {
    let [width, height] = picture.size;
    let bytes = width as usize * height as usize;
    [width, height]
        .iter()
        .all(|&v| v != 0 && v.is_multiple_of(2) && v <= limit)
        && picture.luma.len() == bytes
        && picture.chroma.len() == bytes / 2
}
/// The background as premultiplied linear light.
pub(crate) fn clear_color(background: [f32; 4]) -> [f64; 4] {
    let [r, g, b, a] = background.map(f64::from);
    let light = |v: f64| {
        a * if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    [light(r), light(g), light(b), a]
}
