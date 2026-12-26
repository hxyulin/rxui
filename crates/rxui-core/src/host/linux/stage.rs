//! The surfaces of a window that show buffers: the content, and a video below it.
//!
//! The compositor mixes both, and most mix sRGB values and not light, see
//! [`CpuTarget::is_layer`](crate::cpu::CpuTarget::is_layer).
//!
//! The surfaces below change only together with that of the window. So a picture, a frame of the
//! content and a new size of the window appear at once.
use super::{
    display::{Display, Layers},
    dmabuf::{Colors, Matrix},
    shm::Surface,
};
use crate::{
    cpu::Area,
    host::{hardware::Image, video::Spot},
};
use std::sync::Arc;
use wayland_client::protocol::{wl_subsurface::WlSubsurface, wl_surface::WlSurface};
use wayland_protocols::wp::{
    color_representation::v1::client::wp_color_representation_surface_v1::{
        Coefficients, Range, WpColorRepresentationSurfaceV1,
    },
    viewporter::client::wp_viewport::WpViewport,
};

/// A surface below that of the window.
struct Sheet {
    surface: WlSurface,
    below: WlSubsurface,
    viewport: WpViewport,
    shown: Option<Image>,
}
impl Sheet {
    /// Puts a new one directly below another surface of the same window.
    fn new(display: &Display, layers: &Layers, window: &WlSurface, above: &WlSurface) -> Self {
        let handle = &display.handle;
        let surface = layers.compositor.create_surface(handle, ());
        let below = (layers.subcompositor).get_subsurface(&surface, window, handle, ());
        below.place_below(above);
        // The window gets all input.
        let region = layers.compositor.create_region(handle, ());
        surface.set_input_region(Some(&region));
        region.destroy();
        let viewport = layers.viewporter.get_viewport(&surface, handle, ());
        Self {
            surface,
            below,
            viewport,
            shown: None,
        }
    }
    /// Left, top, width and height in logical pixels.
    fn place(&self, [x, y, width, height]: [i32; 4]) {
        self.below.set_position(x, y);
        self.viewport.set_destination(width.max(1), height.max(1));
    }
    /// Shows only a part of the buffer, with left, top, width and height in its pixels.
    fn crop(&self, part: Option<[f64; 4]>) {
        let [x, y, width, height] = part.unwrap_or([-1.; 4]);
        self.viewport.set_source(x, y, width, height);
    }
    /// Returns what it had before, which the compositor may still read.
    fn show(&mut self, image: Image) -> Option<Image> {
        image.attach(&self.surface);
        self.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        self.shown.replace(image)
    }
}
impl Drop for Sheet {
    fn drop(&mut self) {
        self.viewport.destroy();
        self.below.destroy();
        self.surface.destroy();
    }
}
struct Video {
    picture: Sheet,
    /// One pixel, for what the picture leaves free. Nothing of the window is behind it.
    back: Sheet,
    background: [f32; 4],
    picture_size: [u32; 2],
    /// The last place in the window.
    placed: Option<Part>,
    /// The size of the window for the last place of `back`.
    window: [i32; 2],
    /// What the compositor was told about the values of the picture.
    colors: Option<(WpColorRepresentationSurfaceV1, Colors)>,
    /// Pictures of a decoder from before, until the compositor returns them.
    returning: Vec<Image>,
}
impl Drop for Video {
    fn drop(&mut self) {
        if let Some((representation, _)) = &self.colors {
            representation.destroy();
        }
    }
}

/// What a frame changes.
pub(super) struct Change<'a> {
    /// The new content, and where it differs from the last one.
    pub content: Option<(Arc<Surface>, &'a [Area])>,
    pub picture: Option<Image>,
    /// Where the picture is, if the window has a video.
    pub spot: Option<Spot>,
    /// Size of the window in logical pixels.
    pub size: [i32; 2],
    /// Pixels of the content for each logical pixel.
    pub scale: f32,
    /// Straight sRGB color behind everything.
    pub background: [f32; 4],
}
pub(super) struct Stage {
    display: Arc<Display>,
    window: WlSurface,
    content: Option<Arc<Surface>>,
    video: Option<Video>,
}
impl Stage {
    pub fn new(display: &Arc<Display>, window: WlSurface) -> Self {
        Self {
            display: display.clone(),
            window,
            content: None,
            video: None,
        }
    }
    /// Lets go of buffers that the compositor has returned, so that they can be used again.
    pub fn free_returned(&mut self) {
        self.content.take_if(|surface| !surface.is_in_use());
        if let Some(video) = &mut self.video {
            video.picture.shown.take_if(|image| !image.is_in_use());
            video.returning.retain(Image::is_in_use);
        }
    }
    /// Shows a change with the next refresh, and asks when that was for a frame with a number.
    pub fn show(&mut self, change: Change<'_>, frame: u64) {
        let layers = self
            .display
            .layers
            .as_ref()
            .filter(|_| change.spot.is_some());
        let old = match layers {
            Some(layers) => {
                let new = || Video::new(&self.display, layers, &self.window);
                let video = self.video.get_or_insert_with(new);
                video.show(&self.display, &change);
                None
            }
            None => self.video.take(),
        };
        if let Some((surface, damage)) = change.content {
            surface.attach(&self.window);
            for Area([left, top, right, bottom]) in damage {
                (self.window).damage_buffer(*left, *top, right - left, bottom - top);
            }
            self.content = Some(surface);
        }
        self.display.watch(&self.window, frame);
        self.window.commit();
        // A surface disappears at once. The content has no hole any more now.
        drop(old);
        self.display.flush();
    }
    /// Tells the compositor that the window has taken its new state.
    pub fn commit(&self) {
        self.window.commit();
        self.display.flush();
    }
}
impl Video {
    fn new(display: &Display, layers: &Layers, window: &WlSurface) -> Self {
        let picture = Sheet::new(display, layers, window, window);
        let back = Sheet::new(display, layers, window, &picture.surface);
        Self {
            picture,
            back,
            background: [f32::NAN; 4],
            picture_size: [0; 2],
            placed: None,
            window: [0; 2],
            colors: None,
            returning: Vec::new(),
        }
    }
    /// Tells the compositor what the values of the next picture mean.
    fn tell_colors(&mut self, display: &Display, colors: Option<Colors>) {
        if self.colors.as_ref().map(|(_, colors)| *colors) == colors {
            return;
        }
        let old = self.colors.take().map(|(representation, _)| representation);
        let Some(colors) = colors else {
            // The compositor forgets what it was told.
            old.inspect(WpColorRepresentationSurfaceV1::destroy);
            return;
        };
        let Some(representation) = old.or_else(|| display.representation(&self.picture.surface))
        else {
            return;
        };
        let matrix = match colors.matrix {
            Matrix::Bt601 => Coefficients::Bt601,
            Matrix::Bt709 => Coefficients::Bt709,
            Matrix::Bt2020 => Coefficients::Bt2020,
        };
        let range = match colors.is_full_range {
            true => Range::Full,
            false => Range::Limited,
        };
        representation.set_coefficients_and_range(matrix, range);
        self.colors = Some((representation, colors));
    }
    fn show(&mut self, display: &Arc<Display>, change: &Change<'_>) {
        let mut picture_changes = false;
        let mut back_changes = false;
        if let Some(picture) = &change.picture {
            self.picture_size = picture.size();
        }
        let part = match change.spot {
            Some(Spot::At(area)) => part_of(area, change.scale, change.size, self.picture_size),
            _ => Part {
                place: fit(change.size, self.picture_size),
                crop: None,
            },
        };
        if self.placed != Some(part) {
            self.placed = Some(part);
            self.picture.place(part.place);
            self.picture.crop(part.crop);
            picture_changes = true;
        }
        if self.window != change.size {
            self.window = change.size;
            let [width, height] = change.size;
            self.back.place([0, 0, width, height]);
            back_changes = true;
        }
        if let Some(picture) = &change.picture {
            self.tell_colors(display, picture.colors());
            // A writer looks itself whether its copy has returned.
            let old = self.picture.show(picture.clone());
            (self.returning).extend(old.filter(|image| matches!(image, Image::Lent(_))));
            picture_changes = true;
        }
        if self.background != change.background
            && let Some(mut pixel) = Surface::bgra(display, [1, 1], true)
        {
            self.background = change.background;
            let [r, g, b, _] = change.background.map(|v| (v * 255.).round() as u8);
            pixel.write(|pixels, _| pixels.copy_from_slice(&[b, g, r, 255]));
            self.back.show(Image::Copy(Arc::new(pixel)));
            back_changes = true;
        }
        // A video needs no other commits when only the content changes.
        for (sheet, changes) in [(&self.picture, picture_changes), (&self.back, back_changes)] {
            if changes {
                sheet.surface.commit();
            }
        }
    }
}
/// The part of a picture that a window shows.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    /// Left, top, width and height in logical pixels of the window.
    place: [i32; 4],
    /// The same in pixels of the picture, or nothing for all of it.
    crop: Option<[f64; 4]>,
}
/// The part of a picture inside of a window. All of the picture belongs to an area of the content
/// in pixels.
///
/// A surface below the window has whole logical pixels, and the compositor shows it also outside
/// of the window. So this is a bit larger than the hole in the content, and ends with the window.
fn part_of(Area(area): Area, scale: f32, window: [i32; 2], picture: [u32; 2]) -> Part {
    let scale = f64::from(scale);
    let mut part = Part {
        place: [0, 0, 1, 1],
        crop: None,
    };
    let mut crop = [0.; 4];
    for axis in [0, 1] {
        let [from, to] = [area[axis], area[axis + 2]].map(f64::from);
        let first = ((from / scale).floor() as i32).max(0);
        let end = ((to / scale).ceil() as i32).min(window[axis]);
        if first >= end || picture[axis] == 0 {
            // Nothing of it is in the window. The content covers this pixel.
            return Part {
                place: [0, 0, 1, 1],
                crop: None,
            };
        }
        let texels = f64::from(picture[axis]);
        let texel = |v: i32| {
            let at = (f64::from(v) * scale - from) / (to - from) * texels;
            // As exact as the protocol is.
            (at.clamp(0., texels) * 256.).round() / 256.
        };
        (part.place[axis], part.place[axis + 2]) = (first, end - first);
        crop[axis] = texel(first).min(texels - 1.);
        crop[axis + 2] = (texel(end) - crop[axis]).max(1.);
    }
    let all = [0., 0., f64::from(picture[0]), f64::from(picture[1])];
    part.crop = (crop != all).then_some(crop);
    part
}
/// The largest place with the aspect of a picture in the middle of a window.
fn fit(window: [i32; 2], picture: [u32; 2]) -> [i32; 4] {
    if picture.contains(&0) {
        return [0, 0, window[0], window[1]];
    }
    let [width, height] = window.map(f64::from);
    let [w, h] = picture.map(f64::from);
    let scale = (width / w).min(height / h);
    let size = [w * scale, h * scale].map(|v| v.round() as i32);
    let at = [0, 1].map(|axis| (window[axis] - size[axis]) / 2);
    [at[0], at[1], size[0], size[1]]
}

#[cfg(test)]
mod tests {
    use super::{Part, fit, part_of};
    use crate::cpu::Area;

    #[test]
    fn a_picture_keeps_its_aspect_in_the_middle() {
        assert_eq!(fit([1920, 1080], [1280, 720]), [0, 0, 1920, 1080]);
        assert_eq!(fit([1000, 1000], [1920, 1080]), [0, 218, 1000, 563]);
        assert_eq!(fit([1920, 540], [1920, 1080]), [480, 0, 960, 540]);
        assert_eq!(fit([300, 200], [0, 0]), [0, 0, 300, 200]);
    }
    #[test]
    fn a_picture_ends_with_its_window() {
        let part = |area, scale| part_of(Area(area), scale, [400, 300], [640, 360]);
        let all = |place| Part { place, crop: None };
        assert_eq!(part([20, 40, 340, 220], 1.), all([20, 40, 320, 180]));
        assert_eq!(part([40, 80, 680, 440], 2.), all([20, 40, 320, 180]));
        // It covers the pixels at the edges of the hole.
        assert_eq!(part([25, 25, 345, 205], 1.25), all([20, 20, 256, 144]));
        assert_eq!(part([21, 41, 341, 221], 2.), all([10, 20, 161, 91]));
        // The left half and the lower quarter are outside.
        let cut = Part {
            place: [0, 165, 160, 135],
            crop: Some([320., 0., 320., 270.]),
        };
        assert_eq!(part([-160, 165, 160, 345], 1.), cut);
        for outside in [[500, 0, 820, 180], [0, -200, 320, -20], [0; 4]] {
            assert_eq!(part(outside, 1.), all([0, 0, 1, 1]));
        }
    }
}
