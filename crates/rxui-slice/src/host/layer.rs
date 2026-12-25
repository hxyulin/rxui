//! The `CAMetalLayer` of a window, and the images that the system offers for it.
//!
//! `nextDrawable` waits up to a second while all images are in use. The UI thread never does
//! that. A `CAMetalDisplayLink` calls it once per refresh, and brings an image that is free.
//! With the display link of the view, another thread gets the next image in advance.
#![allow(unsafe_code)]
use super::{
    HostError,
    pacing::{Pacing, Refresh},
};
use crate::metal::MetalTarget;
use block2::RcBlock;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::{AnyClass, NSObject, ProtocolObject},
    sel,
};
use objc2_app_kit::{NSApplication, NSColor, NSView, NSWindow, NSWindowOcclusionState};
use objc2_foundation::{NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSSize};
use objc2_metal::{MTLDevice, MTLDrawable, MTLPixelFormat, MTLTexture};
use objc2_quartz_core::{
    CACurrentMediaTime, CADisplayLink, CAFrameRateRange, CAMetalDisplayLink,
    CAMetalDisplayLinkDelegate, CAMetalDisplayLinkUpdate, CAMetalDrawable, CAMetalLayer,
    kCAGravityBottomLeft, kCAGravityTopLeft,
};
use std::{
    cell::Cell,
    ptr::NonNull,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::Duration,
};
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

/// What the last call of a display link brought.
#[derive(Default)]
struct Called {
    refresh: Cell<Option<Refresh>>,
    image: Cell<Option<Image>>,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and Delegate does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Called]
    struct Delegate;

    // SAFETY: NSObjectProtocol has no rules for a subclass of NSObject.
    unsafe impl NSObjectProtocol for Delegate {}

    impl Delegate {
        // SAFETY: The selector of a display link takes the link and returns nothing.
        #[unsafe(method(called:))]
        fn called(&self, link: &CADisplayLink) {
            self.ivars().refresh.set(Some(Refresh {
                call: now(),
                target: link.targetTimestamp(),
                presentation: None,
            }));
        }
    }

    // SAFETY: The method has the signature of the protocol.
    unsafe impl CAMetalDisplayLinkDelegate for Delegate {
        #[unsafe(method(metalDisplayLink:needsUpdate:))]
        fn update(&self, _: &CAMetalDisplayLink, update: &CAMetalDisplayLinkUpdate) {
            // The event loop takes the image in the same turn.
            self.ivars().image.set(Some(Image::new(update.drawable())));
            self.ivars().refresh.set(Some(Refresh {
                call: now(),
                target: update.targetTimestamp(),
                presentation: Some(update.targetPresentationTimestamp()),
            }));
        }
    }
);

enum Link {
    Metal(Retained<CAMetalDisplayLink>),
    View(Retained<CADisplayLink>),
}
impl Link {
    /// Creates a paused link that calls the delegate. The caller keeps the delegate.
    fn new(layer: &Layer) -> Self {
        let delegate = &*layer.delegate;
        // Common modes keep the link running while the user resizes the window.
        let run_loop = NSRunLoop::currentRunLoop();
        if !layer.pacing.has_metal_link() {
            // SAFETY: The delegate has this method with the signature that a link calls.
            let link =
                unsafe { (layer.view).displayLinkWithTarget_selector(delegate, sel!(called:)) };
            link.setPaused(true);
            // SAFETY: This is the run loop of the main thread, on which the delegate lives.
            unsafe { link.addToRunLoop_forMode(&run_loop, NSRunLoopCommonModes) };
            return Self::View(link);
        }
        let link =
            CAMetalDisplayLink::initWithMetalLayer(CAMetalDisplayLink::alloc(), &layer.layer);
        // A frame takes much less than a refresh, so the shortest delay is enough.
        link.setPreferredFrameLatency(1.);
        if layer.pacing == Pacing::MetalLinkFixed
            && let Some(screen) = layer.native.screen()
        {
            let rate = screen.maximumFramesPerSecond() as f32;
            link.setPreferredFrameRateRange(CAFrameRateRange {
                minimum: rate,
                maximum: rate,
                preferred: rate,
            });
        }
        link.setDelegate(Some(ProtocolObject::from_ref(delegate)));
        link.setPaused(true);
        // SAFETY: This is the run loop of the main thread, on which the delegate lives.
        unsafe { link.addToRunLoop_forMode(&run_loop, NSRunLoopCommonModes) };
        Self::Metal(link)
    }
    fn set_paused(&self, paused: bool) {
        match self {
            Self::Metal(link) => link.setPaused(paused),
            Self::View(link) => link.setPaused(paused),
        }
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        // The run loop keeps the link until this call.
        match self {
            Self::Metal(link) => link.invalidate(),
            Self::View(link) => link.invalidate(),
        }
    }
}

/// How long the other thread waits after a layer without images, for example one that is hidden.
const NO_IMAGE_PAUSE: Duration = Duration::from_millis(50);

#[derive(Default)]
struct Images {
    ready: Option<Image>,
    /// The other thread gets an image, or is about to.
    is_asked: bool,
    /// The UI thread waits for the image and wants to be woken.
    is_wanted: bool,
    is_closed: bool,
}
// SAFETY: An image has a drawable and its texture. Metal allows to use both from any thread,
// and only one thread has the image at a time.
unsafe impl Send for Images {}

struct SendLayer(Retained<CAMetalLayer>);
// SAFETY: The other thread only calls `nextDrawable` and releases the layer. Core Animation
// allows both on any thread, while the main thread changes properties.
unsafe impl Send for SendLayer {}
impl SendLayer {
    fn next(&self) -> Option<Image> {
        // The pool releases what the system keeps for the caller, or the image never returns.
        autoreleasepool(|_| self.0.nextDrawable().map(Image::new))
    }
}

struct Shared {
    images: Mutex<Images>,
    asked: Condvar,
}
impl Shared {
    fn lock(&self) -> MutexGuard<'_, Images> {
        self.images.lock().expect("lock poisoned")
    }
}
/// Gets one image in advance on its own thread, because `nextDrawable` can wait.
struct Supply(Arc<Shared>);
impl Supply {
    fn new(layer: &Retained<CAMetalLayer>, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let shared = Arc::new(Shared {
            images: Mutex::default(),
            asked: Condvar::new(),
        });
        let (other, layer) = (shared.clone(), SendLayer(layer.clone()));
        let run = move || {
            let layer = layer;
            loop {
                let images = (other.asked)
                    .wait_while(other.lock(), |images| !images.is_asked && !images.is_closed)
                    .expect("lock poisoned");
                if images.is_closed {
                    return;
                }
                drop(images);
                let image = layer.next();
                if image.is_none() {
                    std::thread::sleep(NO_IMAGE_PAUSE);
                }
                let mut images = other.lock();
                images.ready = image;
                images.is_asked = false;
                let is_wanted = std::mem::take(&mut images.is_wanted);
                drop(images);
                if is_wanted {
                    wake();
                }
            }
        };
        std::thread::Builder::new()
            .name("rxui images".into())
            .spawn(run)
            .expect("the system can start a thread");
        Self(shared)
    }
    /// Takes the image if it is there. Otherwise asks for one and wakes the UI thread later.
    fn take(&self, size: [u32; 2]) -> Option<Image> {
        let mut images = self.0.lock();
        let image = images.ready.take().filter(|image| image.size() == size);
        if image.is_none() {
            images.is_wanted = true;
            self.ask(&mut images);
        }
        image
    }
    fn ask(&self, images: &mut Images) {
        if !images.is_asked {
            images.is_asked = true;
            self.0.asked.notify_one();
        }
    }
    /// Asks for an image without waking the UI thread.
    fn prepare(&self) {
        let mut images = self.0.lock();
        if images.ready.is_none() {
            self.ask(&mut images);
        }
    }
    fn give_back(&self, image: Image) {
        self.0.lock().ready = Some(image);
    }
}
impl Drop for Supply {
    fn drop(&mut self) {
        self.0.lock().is_closed = true;
        self.0.asked.notify_one();
    }
}

pub(super) struct Layer {
    layer: Retained<CAMetalLayer>,
    view: Retained<NSView>,
    native: Retained<NSWindow>,
    pacing: Pacing,
    link: Option<Link>,
    /// The links do not all retain it.
    delegate: Retained<Delegate>,
    supply: Option<Supply>,
    wake: Arc<dyn Fn() + Send + Sync>,
    running: bool,
    background: [f32; 4],
}
impl Layer {
    /// `wake` runs on another thread when an image is there that [`Self::take_image`] did not
    /// have.
    pub fn new(
        window: &Window,
        device: &ProtocolObject<dyn MTLDevice>,
        pacing: Pacing,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, HostError> {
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
        layer.setMaximumDrawableCount(pacing.images());
        layer.setDisplaySyncEnabled(pacing.is_synced());
        // The layer is set first, so the view does not create one. AppKit keeps the frame of
        // the layer equal to the view.
        view.setLayer(Some(&layer));
        view.setWantsLayer(true);
        let delegate = Delegate::alloc(main).set_ivars(Called::default());
        // SAFETY: The `init` of NSObject has this signature.
        let delegate: Retained<Delegate> = unsafe { msg_send![super(delegate), init] };
        Ok(Self {
            layer,
            view: view.retain(),
            native,
            pacing,
            link: None,
            delegate,
            supply: None,
            wake: Arc::new(wake),
            running: false,
            background: [f32::NAN; 4],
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
    /// image is in use. Returns `None` later, because further images come from
    /// the link or the other thread.
    pub fn first_image(&self) -> Option<Image> {
        match (&self.link, &self.supply) {
            (None, None) => self.layer.nextDrawable().map(Image::new),
            _ => None,
        }
    }
    /// Uses a new device. All images of the old one are gone.
    pub fn set_device(&mut self, device: &ProtocolObject<dyn MTLDevice>) {
        self.link = None;
        self.supply = None;
        self.delegate.ivars().image.set(None);
        self.delegate.ivars().refresh.set(None);
        self.running = false;
        self.layer.setDevice(Some(device));
    }
    /// Starts or pauses the images.
    pub fn set_running(&mut self, running: bool) {
        if self.running == running {
            return;
        }
        self.running = running;
        if self.link.is_none() {
            self.link = Some(Link::new(self));
        }
        if let Some(link) = &self.link {
            link.set_paused(!running);
        }
        if !running {
            self.delegate.ivars().image.set(None);
            self.delegate.ivars().refresh.set(None);
        }
    }
    /// The call of the display since the last time, if there was one.
    pub fn take_refresh(&self) -> Option<Refresh> {
        self.delegate.ivars().refresh.take()
    }
    /// The image that came with the last call of a `CAMetalDisplayLink`.
    pub fn take_offered(&self) -> Option<Image> {
        self.delegate.ivars().image.take()
    }
    fn supply(&mut self) -> &Supply {
        self.supply
            .get_or_insert_with(|| Supply::new(&self.layer, self.wake.clone()))
    }
    /// An image of a size, if one is free. Otherwise `wake` runs when there is one. Only
    /// without a `CAMetalDisplayLink`, which does not allow `nextDrawable`.
    pub fn take_image(&mut self, size: [u32; 2]) -> Option<Image> {
        self.supply().take(size)
    }
    /// Gets an image for the next frame in advance.
    pub fn prepare_image(&mut self) {
        self.supply().prepare();
    }
    /// Returns an image that was not used.
    pub fn give_back(&mut self, image: Image) {
        self.supply().give_back(image);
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
