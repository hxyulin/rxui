use super::*;
use crate::scene::Write;

fn left(missed: &[Range<u32>], writes: &[Range<u32>]) -> Vec<Range<u32>> {
    let mut start = 0;
    let writes: Vec<_> = writes
        .iter()
        .map(|range| {
            let data = start..start + range.end - range.start;
            start = data.end;
            Write {
                at: range.start,
                data,
            }
        })
        .collect();
    let mut left = Vec::new();
    without(&mut missed.to_vec(), &writes, &mut left);
    left
}

#[test]
#[expect(clippy::single_range_in_vec_init, reason = "lists of ranges")]
fn a_buffer_copies_only_what_it_missed_and_does_not_get_now() {
    assert_eq!(left(&[0..10], &[]), [0..10]);
    assert_eq!(left(&[0..10], &[2..4, 6..8]), [0..2, 4..6, 8..10]);
    assert_eq!(left(&[0..10], &[6..8, 2..4]), [0..2, 4..6, 8..10]);
    assert_eq!(left(&[0..10], &[0..10]), []);
    assert_eq!(left(&[3..5], &[0..10]), []);
    // Two frames changed the same instances, or neighbors.
    assert_eq!(left(&[4..6, 5..9, 0..2, 4..6], &[]), [0..2, 4..9]);
    assert_eq!(left(&[0..2, 2..4], &[]), [0..4]);
    assert_eq!(left(&[0..8, 2..4], &[3..5]), [0..3, 5..8]);
    assert_eq!(left(&[2..2], &[]), []);
}

#[test]
fn a_frame_cannot_reach_outside_of_its_buffers() {
    let data = [Instance::default(); 4];
    fn frame<'a>(data: &'a [Instance], writes: &'a [Write], draws: &'a [Draw]) -> Frame<'a> {
        Frame {
            size: [8, 8],
            scale_factor: 1.,
            background: [0.; 4],
            instances: 4,
            writes,
            data,
            spaces: None,
            colors: None,
            glyph_texture_size: 16,
            glyphs: &[],
            draws,
        }
    }
    let write = |at, data| Write { at, data };
    assert!(check_frame(&frame(&data, &[write(0, 0..4)], &[Draw::Instances(0..4)])).is_ok());
    let reversed = Range { start: 3, end: 2 };
    for bad in [
        write(1, 0..4),
        write(0, 0..5),
        write(u32::MAX, 0..1),
        write(0, reversed),
    ] {
        assert_eq!(
            check_frame(&frame(&data, &[bad], &[])),
            Err(MetalError::InvalidFrame)
        );
    }
    let draw = [Draw::Instances(0..5)];
    assert_eq!(
        check_frame(&frame(&data, &[], &draw)),
        Err(MetalError::InvalidFrame)
    );
    let upload = |rect, len| crate::scene::GlyphUpload {
        texture: GlyphTexture::Mask,
        rect,
        pixels: vec![0; len],
    };
    for (glyph, valid) in [
        (upload([0, 0, 16, 16], 256), true),
        (upload([1, 0, 16, 1], 16), false),
        (upload([0, u32::MAX, 1, 1], 1), false),
        (upload([0, 0, 2, 2], 3), false),
    ] {
        let glyphs = [glyph];
        let frame = Frame {
            glyphs: &glyphs,
            ..frame(&data, &[], &[])
        };
        assert_eq!(check_frame(&frame).is_ok(), valid, "{glyphs:?}");
    }
}
