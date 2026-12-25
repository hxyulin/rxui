//! The layers of a window that show surfaces: the content, and a video below it.
//!
//! The window server draws both. It mixes sRGB values and not light, see
//! [`CpuTarget::is_layer`](crate::cpu::CpuTarget::is_layer).
#![allow(unsafe_code)]
use super::surface::Surface;
use crate::{
    cpu::Area,
    host::{hardware::Image, video::Spot},
};
use objc2::rc::Retained;
use objc2_foundation::{NSPoint, NSRect, NSSize};
use objc2_quartz_core::{
    CAAutoresizingMask, CALayer, CATransaction, kCAGravityResize, kCAGravityResizeAspect,
};
use std::sync::Arc;

/// A layer and what it shows.
struct Sheet {
    layer: Retained<CALayer>,
    /// Kept, so that nobody writes to it.
    shown: Option<Image>,
}
impl Sheet {
    fn new(root: &CALayer) -> Self {
        let layer = CALayer::new();
        root.addSublayer(&layer);
        Self { layer, shown: None }
    }
    /// Does the same as [`Self::set`] if there is a new image.
    fn set_if(&mut self, image: Option<Image>) -> Option<Image> {
        image.and_then(|image| self.set(image))
    }
    /// Shows a surface. Returns the one before, which must live until the transaction ends.
    fn set(&mut self, image: Image) -> Option<Image> {
        // SAFETY: A layer accepts a surface as its contents, and retains it.
        unsafe { self.layer.setContents(Some(image.contents())) };
        self.shown.replace(image)
    }
}
/// A layer for the view of a window, with layers for surfaces in it.
pub(super) struct Stage {
    pub root: Retained<CALayer>,
    content: Sheet,
    /// The size of the content in points, and the pixels per point.
    size: [f64; 2],
    scale: f64,
    /// Below the content, which is not opaque then.
    video: Option<Sheet>,
}
impl Stage {
    pub fn new() -> Self {
        let root = CALayer::new();
        // A video can have parts that are outside of the window.
        root.setMasksToBounds(true);
        let content = Sheet::new(&root);
        content.layer.setOpaque(true);
        Self {
            root,
            content,
            size: [0.; 2],
            scale: 1.,
            video: None,
        }
    }
    /// Shows new surfaces at the next refresh, and keeps the others. The content has `scale`
    /// pixels per point. There is a layer for a video as long as there is a `spot`, and it changes
    /// together with the content.
    pub fn show(
        &mut self,
        content: Option<Arc<Surface>>,
        spot: Option<Spot>,
        video: Option<Image>,
        scale: f32,
    ) {
        let is_first = self.content.shown.is_none();
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        let mut old = [None, None];
        if let Some(surface) = content {
            self.scale = f64::from(scale);
            self.size = surface.size().map(|v| f64::from(v) / self.scale);
            self.place(&self.content, [0., 0., self.size[0], self.size[1]]);
            old[0] = self.content.set(Image::Copy(surface));
        }
        old[1] = self.show_video(spot, video);
        CATransaction::commit();
        // Without this, the change waits until the thread has nothing else to do. The first
        // content does that, because it appears together with the window.
        if !is_first {
            CATransaction::flush();
        }
        // The layers have the new surfaces now, so the writers can have the old ones. The window
        // server can still read them for a moment, which a pool of the system notices itself.
        drop(old);
    }
    /// Returns the picture that the layer had before.
    fn show_video(&mut self, spot: Option<Spot>, video: Option<Image>) -> Option<Image> {
        let Some(spot) = spot else {
            let sheet = self.video.take()?;
            sheet.layer.removeFromSuperlayer();
            self.content.layer.setOpaque(true);
            return sheet.shown;
        };
        if self.video.is_none() {
            let layer = CALayer::new();
            self.root
                .insertSublayer_below(&layer, Some(&self.content.layer));
            layer.setOpaque(true);
            self.content.layer.setOpaque(false);
            self.video = Some(Sheet { layer, shown: None });
        }
        let sheet = self.video.as_ref()?;
        self.place(
            sheet,
            match spot {
                Spot::Fill => [0., 0., self.size[0], self.size[1]],
                Spot::At(Area(edges)) => {
                    let [left, top, right, bottom] = edges.map(|v| f64::from(v) / self.scale);
                    [left, top, right - left, bottom - top]
                }
            },
        );
        // The hole in the content has the aspect of the picture, but whole pixels.
        // SAFETY: The constants are valid strings for the whole life of the process.
        sheet.layer.setContentsGravity(unsafe {
            match spot {
                Spot::Fill => kCAGravityResizeAspect,
                Spot::At(_) => kCAGravityResize,
            }
        });
        self.video.as_mut()?.set_if(video)
    }
    #[cfg(test)]
    pub fn content_pixels(&self) -> Vec<[u8; 4]> {
        let Some(Image::Copy(surface)) = &self.content.shown else {
            panic!("a frame was shown");
        };
        surface.pixels().as_chunks().0.to_vec()
    }
    /// Left, top, width and height of the video in points, if there is a layer for it.
    #[cfg(test)]
    pub fn video_frame(&self) -> Option<[f64; 4]> {
        let frame = self.video.as_ref()?.layer.frame();
        let below = self.root.bounds().size.height - frame.origin.y - frame.size.height;
        Some([frame.origin.x, below, frame.size.width, frame.size.height])
    }
    /// While the user resizes the window, the content can be older than the size of the window.
    /// It keeps its scale and its place at the top left. What it does not cover shows the
    /// background of the window.
    ///
    /// The place is left, top, width and height within the content in points.
    fn place(&self, sheet: &Sheet, [left, top, width, height]: [f64; 4]) {
        // AppKit flips the layer as it does the view.
        let (top, margin) = match self.root.isGeometryFlipped() {
            true => (top, CAAutoresizingMask::LayerMaxYMargin),
            false => (
                self.root.bounds().size.height - top - height,
                CAAutoresizingMask::LayerMinYMargin,
            ),
        };
        let frame = NSRect::new(NSPoint::new(left, top), NSSize::new(width, height));
        if sheet.layer.frame() != frame {
            let mask = margin | CAAutoresizingMask::LayerMaxXMargin;
            sheet.layer.setAutoresizingMask(mask);
            sheet.layer.setFrame(frame);
        }
    }
}
