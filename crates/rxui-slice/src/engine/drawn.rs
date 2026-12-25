//! Images that come from no font.
use crate::icon::{Icon, Segment};
use swash::{
    scale::image::{Content, Image},
    zeno::{Cap, Command, Fill, Join, Mask, Placement, Stroke, Style, Vector},
};

/// Draws an icon into a square with sides of `size` pixels. The place of the image is that of its
/// top left in the square, down and to the right.
pub(super) fn icon(icon: Icon, size: f32) -> Image {
    let shapes = icon.shapes();
    let [w, h] = shapes.view_box;
    let scale = (size / w).min(size / h);
    let [x, y] = [w, h].map(|side| (size - side * scale) / 2.);
    let at = |p: [f32; 2]| Vector::new(p[0] * scale + x, p[1] * scale + y);
    let path: Vec<Command> = (shapes.segments.iter())
        .map(|segment| match *segment {
            Segment::Move(p) => Command::MoveTo(at(p)),
            Segment::Line(p) => Command::LineTo(at(p)),
            Segment::Quad(c, p) => Command::QuadTo(at(c), at(p)),
            Segment::Cubic(a, b, p) => Command::CurveTo(at(a), at(b), at(p)),
            Segment::Close => Command::Close,
        })
        .collect();
    let mut stroke = Stroke::new(w.min(h) * scale / 12.);
    stroke.cap(Cap::Round).join(Join::Round);
    let style = match icon.is_filled() {
        true => Style::Fill(Fill::NonZero),
        false => Style::Stroke(stroke),
    };
    let (data, placement) = Mask::new(&path[..]).style(style).render();
    Image {
        content: Content::Mask,
        placement,
        data,
        ..Image::default()
    }
}

/// The largest shadow around a glyph, in texels on each side.
const MOST: f32 = 64.;

/// Widens the cover of an image by `spread` texels in all directions, and then blurs it with the
/// standard deviation `sigma`. The place is that of the shadow from the top left of the image.
pub(super) fn shadow(
    cover: &[u8],
    [width, height]: [usize; 2],
    sigma: f32,
    spread: f32,
) -> Option<Image> {
    // Three standard deviations hold 99.7% of the light.
    let more = (spread + sigma * 3.).ceil();
    if width == 0 || height == 0 || more.is_nan() || more > MOST {
        return None;
    }
    let more = more as usize;
    let (w, h) = (width + more * 2, height + more * 2);
    let mut wide = vec![0f32; w * h];
    let reach = spread.ceil() as isize;
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            // The circle has a soft edge too.
            let part = (spread + 0.5 - (dx as f32).hypot(dy as f32)).clamp(0., 1.);
            if part == 0. {
                continue;
            }
            let start = (more as isize + dy) as usize * w + (more as isize + dx) as usize;
            for (row, from) in cover.chunks_exact(width).enumerate() {
                for (to, from) in wide[start + row * w..].iter_mut().zip(from) {
                    *to = to.max(f32::from(*from) * part);
                }
            }
        }
    }
    if sigma > 0. {
        let reach = (sigma * 3.).ceil() as usize;
        let weight = |at: usize| (-((at * at) as f32) / (2. * sigma * sigma)).exp();
        let sum = 1. + 2. * (1..=reach).map(weight).sum::<f32>();
        let weights: Vec<f32> = (0..=reach).map(|at| weight(at) / sum).collect();
        for (count, step, lines, next) in [(w, 1, h, w), (h, w, w, 1)] {
            let mut line = vec![0f32; count + reach * 2];
            for start in (0..lines).map(|line| line * next) {
                for (at, to) in line[reach..][..count].iter_mut().enumerate() {
                    *to = wide[start + at * step];
                }
                for at in 0..count {
                    let middle = at + reach;
                    let pairs =
                        (1..=reach).map(|r| weights[r] * (line[middle - r] + line[middle + r]));
                    wide[start + at * step] = weights[0] * line[middle] + pairs.sum::<f32>();
                }
            }
        }
    }
    Some(Image {
        content: Content::Mask,
        placement: Placement {
            left: -(more as i32),
            top: -(more as i32),
            width: w as u32,
            height: h as u32,
        },
        data: wide.into_iter().map(|v| (v + 0.5) as u8).collect(),
        ..Image::default()
    })
}
