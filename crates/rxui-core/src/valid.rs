//! Checks of what the core gives to a backend.
use crate::{
    image::Image,
    scene::{Draw, Frame, GlyphTexture, GlyphUpload, Nv12},
};
use std::ops::Range;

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
        Draw::Image {
            image,
            instances,
            levels,
        } => {
            !instances.is_empty()
                && instances.end <= frame.instances
                && image_levels_are_valid(image, levels)
        }
    });
    writes && draws && spaces_are_valid(frame)
}
/// Whether an image has the one or two copies that a frame needs.
fn image_levels_are_valid(image: &Image, levels: &Range<u32>) -> bool {
    matches!(levels.end.checked_sub(levels.start), Some(1 | 2)) && levels.end <= image.level_count()
}
/// Whether the ranges of changed spaces are in order and inside of the table.
fn spaces_are_valid(frame: &Frame<'_>) -> bool {
    let mut end = 0;
    let in_order = frame.changed_spaces.iter().all(|range| {
        let is_next = end <= range.start && range.start <= range.end;
        end = range.end;
        is_next
    });
    let rounds = frame
        .rounds
        .is_none_or(|r| r.spaces() == frame.spaces.len());
    in_order && end as usize <= frame.spaces.len() && rounds
}
/// Whether a frame has all spaces and colors, which the first one needs.
pub(crate) fn tables_are_complete(frame: &Frame<'_>) -> bool {
    let count = changed_spaces(frame);
    count > 0 && count == frame.spaces.len() && frame.colors.is_some()
}
/// Number of the spaces that a frame sends.
pub(crate) fn changed_spaces(frame: &Frame<'_>) -> usize {
    let ranges = frame.changed_spaces.iter();
    ranges.map(|r| (r.end - r.start) as usize).sum()
}
/// Whether all glyphs are inside of a texture, which is at most `limit` texels wide.
pub(crate) fn glyphs_are_valid(size: u32, glyphs: &[GlyphUpload], limit: u32) -> bool {
    size <= limit
        && glyphs.iter().all(|glyph| {
            let [x, y, w, h] = glyph.rect;
            let texel = match glyph.texture {
                GlyphTexture::Mask => 1,
                GlyphTexture::Color => 4,
            };
            w > 0
                && h > 0
                && x.checked_add(w).is_some_and(|right| right <= size)
                && y.checked_add(h).is_some_and(|bottom| bottom <= size)
                && (w as usize)
                    .checked_mul(h as usize)
                    .and_then(|n| n.checked_mul(texel))
                    == Some(glyph.pixels.len())
        })
}
/// Whether the planes of a picture have the right size, which is at most `limit` per side.
pub(crate) fn picture_is_valid(picture: &Nv12<'_>, limit: u32) -> bool {
    let [width, height] = picture.size;
    let Some(bytes) = (width as usize).checked_mul(height as usize) else {
        return false;
    };
    [width, height]
        .iter()
        .all(|&v| v != 0 && v.is_multiple_of(2) && v <= limit)
        && picture.luma.len() == bytes
        && picture.chroma.len() == bytes / 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Instance, Write};

    fn valid_frame(writes: &[Write], draws: &[Draw]) -> bool {
        frame_is_valid(&Frame {
            size: [8, 8],
            scale_factor: 1.,
            background: [0.; 4],
            instances: 4,
            writes,
            data: &[Instance::default(); 4],
            spaces: &[],
            changed_spaces: &[],
            colors: None,
            rounds: None,
            draws,
        })
    }

    #[test]
    fn writes_and_draws_stay_inside_their_buffers() {
        let write = |at, data| Write { at, data };
        assert!(valid_frame(&[write(0, 0..4)], &[Draw::Instances(0..4)]));
        for bad in [
            write(1, 0..4),
            write(0, 1..5),
            write(u32::MAX, 0..1),
            write(0, Range { start: 3, end: 2 }),
        ] {
            assert!(!valid_frame(&[bad], &[]));
        }
        for bad in [0..5, Range { start: 3, end: 2 }] {
            assert!(!valid_frame(&[], &[Draw::Instances(bad)]));
        }
    }

    #[test]
    fn image_batches_need_instances_and_one_or_two_available_levels() {
        let image = Image::from_rgba([4, 4], vec![255; 64]).unwrap();
        let valid = |instances, levels| {
            let batch = Draw::Image {
                image: image.clone(),
                instances,
                levels,
            };
            valid_frame(&[], &[batch])
        };
        assert!(valid(0..4, 0..1));
        assert!(valid(1..4, 1..3));
        let reversed = Range { start: 3, end: 2 };
        for range in [2..2, reversed, 0..5, u32::MAX..u32::MAX] {
            assert!(!valid(range.clone(), 0..1));
            assert!(!valid(0..1, range));
        }
        assert!(!valid(0..1, 0..3));
        assert!(!valid(0..1, 2..4));
    }

    #[test]
    fn glyph_uploads_fit_the_texture_and_have_the_right_byte_count() {
        let upload = |texture, rect, len| GlyphUpload {
            texture,
            rect,
            pixels: vec![0; len],
        };
        use GlyphTexture::{Color, Mask};
        for (glyph, valid) in [
            (upload(Mask, [0, 0, 16, 16], 256), true),
            (upload(Mask, [1, 0, 16, 1], 16), false),
            (upload(Mask, [0, u32::MAX, 1, 1], 1), false),
            (upload(Mask, [0, 0, 2, 2], 3), false),
            (upload(Color, [14, 14, 2, 2], 16), true),
            (upload(Color, [14, 14, 2, 2], 4), false),
        ] {
            assert_eq!(
                glyphs_are_valid(16, std::slice::from_ref(&glyph), 16),
                valid,
                "{glyph:?}"
            );
        }
        assert!(!glyphs_are_valid(17, &[], 16));
        assert!(!glyphs_are_valid(
            u32::MAX,
            &[upload(Color, [0, 0, u32::MAX, u32::MAX], 0)],
            u32::MAX
        ));
    }

    #[test]
    fn video_uploads_need_two_complete_planes_with_even_dimensions() {
        let picture = Nv12 {
            size: [4, 2],
            luma: &[0; 8],
            chroma: &[0; 4],
        };
        assert!(picture_is_valid(&picture, 4));
        assert!(!picture_is_valid(&picture, 2));
        assert!(!picture_is_valid(
            &Nv12 {
                size: [1, 8],
                ..picture
            },
            8
        ));
        assert!(!picture_is_valid(
            &Nv12 {
                luma: &[0; 7],
                ..picture
            },
            4
        ));
        assert!(!picture_is_valid(
            &Nv12 {
                chroma: &[0; 3],
                ..picture
            },
            4
        ));
        assert!(!picture_is_valid(
            &Nv12 {
                size: [u32::MAX - 1; 2],
                ..picture
            },
            u32::MAX
        ));
    }
}
