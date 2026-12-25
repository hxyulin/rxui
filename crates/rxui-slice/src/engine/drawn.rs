//! Images that come from no font.
use crate::icon::{Icon, Segment};
use swash::{
    scale::image::{Content, Image},
    zeno::{Cap, Command, Fill, Join, Mask, Stroke, Style, Vector},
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
