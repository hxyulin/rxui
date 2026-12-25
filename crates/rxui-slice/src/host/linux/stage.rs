//! The surfaces of a window that show buffers: the content, and a video below it.
//!
//! The compositor mixes both, and most mix sRGB values and not light, see
//! [`CpuTarget::is_layer`](crate::cpu::CpuTarget::is_layer).
//!
//! The surfaces below change only together with that of the window. So a picture, a frame of the
//! content and a new size of the window appear at once.
use super::{
    display::{Display, Layers},
    shm::Surface,
};
use crate::cpu::Area;
use std::sync::Arc;
use wayland_client::protocol::{wl_subsurface::WlSubsurface, wl_surface::WlSurface};
use wayland_protocols::wp::{
    color_representation::v1::client::wp_color_representation_surface_v1::WpColorRepresentationSurfaceV1,
    viewporter::client::wp_viewport::WpViewport,
};

/// A surface below that of the window.
struct Sheet {
    surface: WlSurface,
    below: WlSubsurface,
    viewport: WpViewport,
    shown: Option<Arc<Surface>>,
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
    fn show(&mut self, image: Arc<Surface>) {
        image.attach(&self.surface);
        self.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        self.shown = Some(image);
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
    /// Size of the window and of the picture for the last place.
    placed: Option<([i32; 2], [u32; 2])>,
    matrix: Option<WpColorRepresentationSurfaceV1>,
}
impl Drop for Video {
    fn drop(&mut self) {
        if let Some(matrix) = &self.matrix {
            matrix.destroy();
        }
    }
}

/// What a frame changes.
pub(super) struct Change<'a> {
    /// The new content, and where it differs from the last one.
    pub content: Option<(Arc<Surface>, &'a [Area])>,
    pub picture: Option<Arc<Surface>>,
    /// Size of the window in logical pixels.
    pub size: [i32; 2],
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
    pub fn new(display: &Arc<Display>, window: WlSurface, has_video: bool) -> Self {
        let layers = display.layers.as_ref().filter(|_| has_video);
        let video = layers.map(|layers| {
            let picture = Sheet::new(display, layers, &window, &window);
            let back = Sheet::new(display, layers, &window, &picture.surface);
            Video {
                matrix: display.set_bt709(&picture.surface),
                picture,
                back,
                background: [f32::NAN; 4],
                placed: None,
            }
        });
        Self {
            display: display.clone(),
            window,
            content: None,
            video,
        }
    }
    /// Lets go of buffers that the compositor has returned, so that they can be used again.
    pub fn free_returned(&mut self) {
        let video = self.video.iter_mut().map(|video| &mut video.picture.shown);
        for shown in video.chain([&mut self.content]) {
            shown.take_if(|surface| !surface.is_in_use());
        }
    }
    /// Shows a change with the next refresh, and asks when that was for a frame with a number.
    pub fn show(&mut self, change: Change<'_>, frame: u64) {
        if let Some(video) = &mut self.video {
            video.show(&self.display, &change);
        }
        if let Some((surface, damage)) = change.content {
            surface.attach(&self.window);
            for Area([left, top, right, bottom]) in damage {
                (self.window).damage_buffer(*left, *top, right - left, bottom - top);
            }
            self.content = Some(surface);
        }
        self.display.watch(&self.window, frame);
        self.commit();
    }
    /// Tells the compositor that the window has taken its new state.
    pub fn commit(&self) {
        self.window.commit();
        self.display.flush();
    }
}
impl Video {
    fn show(&mut self, display: &Arc<Display>, change: &Change<'_>) {
        let mut picture_changes = false;
        let mut back_changes = false;
        let picture_size = (change.picture.as_ref().map(|p| p.size()))
            .or(self.placed.map(|(_, picture)| picture))
            .unwrap_or_default();
        if self.placed != Some((change.size, picture_size)) {
            self.placed = Some((change.size, picture_size));
            self.picture.place(fit(change.size, picture_size));
            let [width, height] = change.size;
            self.back.place([0, 0, width, height]);
            (picture_changes, back_changes) = (true, true);
        }
        if let Some(picture) = &change.picture {
            self.picture.show(picture.clone());
            picture_changes = true;
        }
        if self.background != change.background
            && let Some(mut pixel) = Surface::bgra(display, [1, 1], true)
        {
            self.background = change.background;
            let [r, g, b, _] = change.background.map(|v| (v * 255.).round() as u8);
            pixel.write(|pixels, _| pixels.copy_from_slice(&[b, g, r, 255]));
            self.back.show(Arc::new(pixel));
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
    use super::fit;

    #[test]
    fn a_picture_keeps_its_aspect_in_the_middle() {
        assert_eq!(fit([1920, 1080], [1280, 720]), [0, 0, 1920, 1080]);
        assert_eq!(fit([1000, 1000], [1920, 1080]), [0, 218, 1000, 563]);
        assert_eq!(fit([1920, 540], [1920, 1080]), [480, 0, 960, 540]);
        assert_eq!(fit([300, 200], [0, 0]), [0, 0, 300, 200]);
    }
}
