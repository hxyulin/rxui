//! The `CAMetalLayer` of a window, and the images that the system offers for it.
//!
//! `nextDrawable` waits up to a second while all images are in use. A `CAMetalDisplayLink`
//! instead calls the UI thread once per refresh, and brings an image that is free. So the UI
//! thread never waits for an image, and it draws at most once per refresh.
#![allow(unsafe_code)]
use super::HostError;
use crate::metal::MetalTarget;
use block2::RcBlock;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyClass, NSObject, ProtocolObject},
};
use objc2_app_kit::{NSApplication, NSColor, NSView, NSWindow, NSWindowOcclusionState};
use objc2_foundation::{NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSSize};
use objc2_metal::{MTLDevice, MTLDrawable, MTLPixelFormat, MTLTexture};
use objc2_quartz_core::{
    CACurrentMediaTime, CAMetalDisplayLink, CAMetalDisplayLinkDelegate, CAMetalDisplayLinkUpdate,
    CAMetalDrawable, CAMetalLayer, kCAGravityBottomLeft, kCAGravityTopLeft,
};
use std::{cell::Cell, ptr::NonNull};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

/// The format of the layer.
pub(super) const FORMAT: MTLPixelFormat = MTLPixelFormat::BGRA8Unorm_sRGB;

/// One image of the layer. It returns to the layer when it is dropped or was shown.
pub(super) struct Image {
    drawable: Retained<ProtocolObject<dyn CAMetalDrawable>>,
    texture: Retained<ProtocolObject<dyn MTLTexture>>,
}
impl Image {
    fn new(drawable: Retained<ProtocolObject<dyn CAMetalDrawable>>) -> Self {
        let texture = drawable.texture();
        Self { drawable, texture }
    }
    /// Width and height in pixels.
    pub fn size(&self) -> [u32; 2] {
        [self.texture.width(), self.texture.height()].map(|v| v as u32)
    }
    pub fn target(&self) -> MetalTarget<'_> {
        MetalTarget {
            texture: &self.texture,
            present: Some(ProtocolObject::from_ref(&*self.drawable)),
        }
    }
    /// Calls `f` on another thread with the time at which the image was on the screen, in
    /// seconds as [`now`]. The time is zero if the system did not show it.
    pub fn on_presented(&self, f: impl Fn(f64) + Send + 'static) {
        let block = RcBlock::new(move |drawable: NonNull<ProtocolObject<dyn MTLDrawable>>| {
            // SAFETY: Metal passes a drawable that lives during the call.
            f(unsafe { drawable.as_ref() }.presentedTime());
        });
        // SAFETY: The block has the signature of the handler. Metal copies it. It may run on
        // another thread, and `f` is `Send`.
        unsafe { (self.drawable).addPresentedHandler(RcBlock::as_ptr(&block)) };
    }
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and Delegate does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Cell<Option<Image>>]
    struct Delegate;

    // SAFETY: NSObjectProtocol has no rules for a subclass of NSObject.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: The method has the signature of the protocol.
    unsafe impl CAMetalDisplayLinkDelegate for Delegate {
        #[unsafe(method(metalDisplayLink:needsUpdate:))]
        fn update(&self, _: &CAMetalDisplayLink, update: &CAMetalDisplayLinkUpdate) {
            // The event loop takes the image in the same turn.
            self.ivars().set(Some(Image::new(update.drawable())));
        }
    }
);

struct Link {
    link: Retained<CAMetalDisplayLink>,
    /// The link does not retain it.
    delegate: Retained<Delegate>,
}
impl Link {
    /// Creates a paused link.
    fn new(layer: &CAMetalLayer, main: MainThreadMarker) -> Self {
        let delegate = Delegate::alloc(main).set_ivars(Cell::new(None));
        // SAFETY: The `init` of NSObject has this signature.
        let delegate: Retained<Delegate> = unsafe { msg_send![super(delegate), init] };
        let link = CAMetalDisplayLink::initWithMetalLayer(CAMetalDisplayLink::alloc(), layer);
        // A frame takes much less than a refresh, so the shortest delay is enough.
        link.setPreferredFrameLatency(1.);
        link.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        link.setPaused(true);
        // Common modes keep the link running while the user resizes the window.
        // SAFETY: This is the run loop of the main thread, on which the delegate lives.
        unsafe { link.addToRunLoop_forMode(&NSRunLoop::currentRunLoop(), NSRunLoopCommonModes) };
        Self { link, delegate }
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        // The run loop keeps the link until this call.
        self.link.invalidate();
    }
}

pub(super) struct Layer {
    layer: Retained<CAMetalLayer>,
    native: Retained<NSWindow>,
    link: Option<Link>,
    running: bool,
    background: [f32; 4],
    main: MainThreadMarker,
}
impl Layer {
    pub fn new(window: &Window, device: &ProtocolObject<dyn MTLDevice>) -> Result<Self, HostError> {
        let main = MainThreadMarker::new().ok_or(HostError::Unsupported)?;
        if AnyClass::get(c"CAMetalDisplayLink").is_none() {
            return Err(HostError::Unsupported);
        }
        let Ok(RawWindowHandle::AppKit(handle)) = window.window_handle().map(|h| h.as_raw()) else {
            return Err(HostError::Unsupported);
        };
        // SAFETY: The handle points to the NSView of the window, which lives as long as
        // `window` is borrowed. This is the main thread.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        let native = view.window().ok_or(HostError::Unsupported)?;
        let layer = CAMetalLayer::new();
        layer.setDevice(Some(device));
        layer.setPixelFormat(FORMAT);
        // The layer is set first, so the view does not create one. AppKit keeps the frame of
        // the layer equal to the view.
        view.setLayer(Some(&layer));
        view.setWantsLayer(true);
        Ok(Self {
            layer,
            native,
            link: None,
            running: false,
            background: [f32::NAN; 4],
            main,
        })
    }
    /// Sets the size of the next images in pixels, and the pixels per point.
    pub fn resize(&self, size: [u32; 2], scale: f32) {
        // While the user resizes the window, an image can be older than the size of the window.
        // It then keeps its scale and its place at the top left. What it does not cover shows
        // the background of the window. AppKit flips the layer as it does the view, and the
        // names of the constants do not follow that.
        // SAFETY: The constants are valid strings for the whole life of the process.
        let (top, flipped_top) = unsafe { (kCAGravityTopLeft, kCAGravityBottomLeft) };
        self.layer
            .setContentsGravity(match self.layer.isGeometryFlipped() {
                true => flipped_top,
                false => top,
            });
        self.layer.setContentsScale(f64::from(scale));
        self.layer
            .setDrawableSize(NSSize::new(f64::from(size[0]), f64::from(size[1])));
    }
    /// Whether a part of the window can be on the screen. For other windows, the system keeps
    /// the images that it gets, so a frame would never be shown.
    pub fn is_visible(&self) -> bool {
        let state = self.native.occlusionState();
        state.contains(NSWindowOcclusionState::Visible)
    }
    /// Sets the color of what an image does not cover, as straight sRGB.
    pub fn set_background(&mut self, color: [f32; 4]) {
        if self.background != color {
            self.background = color;
            let [r, g, b, a] = color.map(f64::from);
            let color = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a);
            self.native.setBackgroundColor(Some(&color));
        }
    }
    /// An image for the first frame, before the window is visible. It does not wait, because no
    /// image is in use. Returns `None` later, because the link hands out all further images.
    pub fn first_image(&self) -> Option<Image> {
        match self.link {
            Some(_) => None,
            None => self.layer.nextDrawable().map(Image::new),
        }
    }
    /// Uses a new device. All images of the old one are gone.
    pub fn set_device(&mut self, device: &ProtocolObject<dyn MTLDevice>) {
        self.link = None;
        self.running = false;
        self.layer.setDevice(Some(device));
    }
    /// Starts or pauses the images.
    pub fn set_running(&mut self, running: bool) {
        if self.running == running {
            return;
        }
        self.running = running;
        let link = self
            .link
            .get_or_insert_with(|| Link::new(&self.layer, self.main));
        link.link.setPaused(!running);
        if !running {
            link.delegate.ivars().set(None);
        }
    }
    /// The image of this refresh, if the display asked for one.
    pub fn take_image(&self) -> Option<Image> {
        self.link.as_ref()?.delegate.ivars().take()
    }
}

/// Seconds on the clock of events and of the display.
pub fn now() -> f64 {
    CACurrentMediaTime()
}
/// When the event that is handled now happened, on the clock of [`now`].
pub(super) fn event_time() -> Option<f64> {
    let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
    app.currentEvent().map(|event| event.timestamp())
}
