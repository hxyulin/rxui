//! The layers of a window that show surfaces: the content, and a video below it.
//!
//! The window server draws both. It mixes sRGB values and not light, see
//! [`CpuTarget::is_layer`](crate::cpu::CpuTarget::is_layer).
#![allow(unsafe_code)]
use super::surface::Surface;
use crate::host::hardware::Image;
use objc2::rc::Retained;
use objc2_foundation::{NSPoint, NSRect, NSSize};
use objc2_quartz_core::{CAAutoresizingMask, CALayer, CATransaction, kCAGravityResizeAspect};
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
    video: Option<Sheet>,
}
impl Stage {
    pub fn new(has_video: bool) -> Self {
        let root = CALayer::new();
        // The first one is at the back.
        let video = has_video.then(|| Sheet::new(&root));
        let content = Sheet::new(&root);
        content.layer.setOpaque(!has_video);
        if let Some(video) = &video {
            // SAFETY: The constant is a valid string for the whole life of the process.
            let aspect = unsafe { kCAGravityResizeAspect };
            video.layer.setContentsGravity(aspect);
            video.layer.setOpaque(true);
        }
        Self {
            root,
            content,
            video,
        }
    }
    /// Shows new surfaces at the next refresh, and keeps the others. The content has `scale`
    /// pixels per point. The video follows its size, so both change together.
    pub fn show(&mut self, content: Option<Arc<Surface>>, video: Option<Image>, scale: f32) {
        let is_first = self.content.shown.is_none();
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        let mut old = [None, None];
        if let Some(surface) = content {
            let size = surface.size().map(|v| f64::from(v) / f64::from(scale));
            self.place(size);
            old[0] = self.content.set(Image::Copy(surface));
        }
        if let (Some(sheet), Some(image)) = (&mut self.video, video) {
            old[1] = sheet.set(image);
        }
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
    #[cfg(test)]
    pub fn content_pixels(&self) -> Vec<[u8; 4]> {
        let Some(Image::Copy(surface)) = &self.content.shown else {
            panic!("a frame was shown");
        };
        surface.pixels().as_chunks().0.to_vec()
    }
    /// While the user resizes the window, the content can be older than the size of the window.
    /// It keeps its scale and its place at the top left. What it does not cover shows the
    /// background of the window.
    fn place(&self, size: [f64; 2]) {
        // AppKit flips the layer as it does the view.
        let (top, margin) = match self.root.isGeometryFlipped() {
            true => (0., CAAutoresizingMask::LayerMaxYMargin),
            false => (
                self.root.bounds().size.height - size[1],
                CAAutoresizingMask::LayerMinYMargin,
            ),
        };
        let frame = NSRect::new(NSPoint::new(0., top), NSSize::new(size[0], size[1]));
        for sheet in [Some(&self.content), self.video.as_ref()]
            .into_iter()
            .flatten()
        {
            if sheet.layer.frame() != frame {
                let mask = margin | CAAutoresizingMask::LayerMaxXMargin;
                sheet.layer.setAutoresizingMask(mask);
                sheet.layer.setFrame(frame);
            }
        }
    }
}
