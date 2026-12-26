//! The layer of a window, and the images for it.
//!
//! For Metal, this is a `CAMetalLayer` with images from the system. `nextDrawable` waits up to a
//! second while all images are in use. The UI thread never does that. Another thread gets the next
//! image in advance.
//!
//! For the CPU, the images are surfaces of the window, see `surfaces.rs`, `surface.rs` and `stage.rs`.
#![allow(unsafe_code)]
use super::{
    stage::Stage,
    surface::{Surface, srgb},
};
use crate::{
    host::{
        AppError, GraphicsError, Refresh, Target,
        hardware::Image as Picture,
        surfaces::{NoSurface, Surfaces},
        video::Spot,
    },
    metal::MetalTarget,
};
use block2::RcBlock;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::{NSObject, NSObjectProtocol, ProtocolObject},
    sel,
};
use objc2_app_kit::{NSApplication, NSColor, NSView, NSWindow, NSWindowOcclusionState};
use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes, NSSize};
use objc2_metal::{MTLDevice, MTLDrawable, MTLPixelFormat, MTLTexture};
use objc2_quartz_core::{
    CACurrentMediaTime, CADisplayLink, CAMetalDrawable, CAMetalLayer, kCAGravityBottomLeft,
    kCAGravityTopLeft,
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

/// The format of a Metal layer.
pub(in crate::host) const FORMAT: MTLPixelFormat = MTLPixelFormat::BGRA8Unorm_sRGB;

/// What the next frame of a window is drawn to.
pub(super) enum Image {
    Drawable(Drawable),
    /// The place in the [`Surfaces`] of the window.
    Surface(usize),
}
/// One image of a Metal layer. It returns to the layer when it is dropped or was shown.
pub(super) struct Drawable {
    drawable: Retained<ProtocolObject<dyn CAMetalDrawable>>,
    texture: Retained<ProtocolObject<dyn MTLTexture>>,
}
impl Drawable {
    fn new(drawable: Retained<ProtocolObject<dyn CAMetalDrawable>>) -> Self {
        let texture = drawable.texture();
        Self { drawable, texture }
    }
    /// Width and height in pixels.
    fn size(&self) -> [u32; 2] {
        [self.texture.width(), self.texture.height()].map(|v| v as u32)
    }
    fn target(&self) -> MetalTarget<'_> {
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
    #[ivars = Cell<Option<Refresh>>]
    /// Keeps the last call of the display link.
    struct Delegate;

    // SAFETY: NSObjectProtocol has no rules for a subclass of NSObject.
    unsafe impl NSObjectProtocol for Delegate {}

    impl Delegate {
        // SAFETY: The selector of a display link takes the link and returns nothing.
        #[unsafe(method(called:))]
        fn called(&self, link: &CADisplayLink) {
            self.ivars().set(Some(Refresh {
                call: now(),
                target: link.targetTimestamp(),
            }));
        }
    }
);

/// Calls the delegate on each refresh of the display.
struct Link(Retained<CADisplayLink>);
impl Link {
    /// Creates a paused link. The caller keeps the delegate.
    fn new(view: &NSView, delegate: &Delegate) -> Self {
        // SAFETY: The delegate has this method with the signature that a link calls.
        let link = unsafe { view.displayLinkWithTarget_selector(delegate, sel!(called:)) };
        link.setPaused(true);
        // Common modes keep the link running while the user resizes the window.
        // SAFETY: This is the run loop of the main thread, on which the delegate lives.
        unsafe { link.addToRunLoop_forMode(&NSRunLoop::currentRunLoop(), NSRunLoopCommonModes) };
        Self(link)
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        // The run loop keeps the link until this call.
        self.0.invalidate();
    }
}

/// How long the other thread waits after a layer without images, for example one that is hidden.
const NO_IMAGE_PAUSE: Duration = Duration::from_millis(50);

#[derive(Default)]
struct Images {
    ready: Option<Drawable>,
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
    fn next(&self) -> Option<Drawable> {
        // The pool releases what the system keeps for the caller, or the image never returns.
        autoreleasepool(|_| self.0.nextDrawable().map(Drawable::new))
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
    fn take(&self, size: [u32; 2]) -> Option<Drawable> {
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
    fn give_back(&self, image: Drawable) {
        self.0.lock().ready = Some(image);
    }
}
impl Drop for Supply {
    fn drop(&mut self) {
        self.0.lock().is_closed = true;
        self.0.asked.notify_one();
    }
}

/// A Metal layer and its images.
struct MetalContent {
    layer: Retained<CAMetalLayer>,
    supply: Option<Supply>,
    wake: Arc<dyn Fn() + Send + Sync>,
}
impl MetalContent {
    fn new(
        device: &ProtocolObject<dyn MTLDevice>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let layer = CAMetalLayer::new();
        layer.setDevice(Some(device));
        layer.setPixelFormat(FORMAT);
        // Without this, a display with more colors shows stronger ones than those of the
        // window's background and of surfaces.
        layer.setColorspace(srgb().as_deref());
        Self {
            layer,
            supply: None,
            wake: Arc::new(wake),
        }
    }
    fn resize(&self, size: [u32; 2], scale: f32) {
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
    fn supply(&mut self) -> &Supply {
        self.supply
            .get_or_insert_with(|| Supply::new(&self.layer, self.wake.clone()))
    }
}
enum Content {
    Metal(MetalContent),
    Cpu { stage: Stage, surfaces: Surfaces },
}

pub(super) struct Layer {
    content: Content,
    /// The previous layer stays in the view until the first frame on this one.
    needs_attach: bool,
    view: Retained<NSView>,
    native: Retained<NSWindow>,
    link: Option<Link>,
    delegate: Retained<Delegate>,
    running: bool,
    background: [f32; 4],
}
/// The view of a window.
pub fn view(window: &Window) -> Result<&NSView, AppError> {
    let Ok(RawWindowHandle::AppKit(handle)) = window.window_handle().map(|h| h.as_raw()) else {
        return Err(AppError::Unsupported);
    };
    // SAFETY: The handle points to the NSView of the window, which lives as long as `window` is
    // borrowed.
    Ok(unsafe { handle.ns_view.cast::<NSView>().as_ref() })
}
impl Layer {
    /// A layer for images of a Metal device. `wake` runs on another thread when an image is
    /// there that [`Self::take_image`] did not have.
    pub fn metal(
        window: &Window,
        device: &ProtocolObject<dyn MTLDevice>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, AppError> {
        Self::new(window, Content::Metal(MetalContent::new(device, wake)))
    }
    /// Layers for surfaces that the CPU fills. A video is below the content.
    pub fn cpu(window: &Window) -> Result<Self, AppError> {
        let content = Content::Cpu {
            stage: Stage::new(),
            surfaces: Surfaces::default(),
        };
        Self::new(window, content)
    }
    fn new(window: &Window, content: Content) -> Result<Self, AppError> {
        let main = MainThreadMarker::new().ok_or(AppError::Unsupported)?;
        let view = view(window)?;
        // Since macOS 14.
        if !view.respondsToSelector(sel!(displayLinkWithTarget:selector:)) {
            return Err(AppError::Unsupported);
        }
        let native = view.window().ok_or(AppError::Unsupported)?;
        // The layer is set first, so the view does not create one. AppKit keeps the frame of
        // the layer equal to the view.
        view.setLayer(Some(match &content {
            Content::Metal(metal) => &metal.layer,
            Content::Cpu { stage, .. } => &stage.root,
        }));
        view.setWantsLayer(true);
        let delegate = Delegate::alloc(main).set_ivars(Cell::default());
        // SAFETY: The `init` of NSObject has this signature.
        let delegate: Retained<Delegate> = unsafe { msg_send![super(delegate), init] };
        Ok(Self {
            content,
            needs_attach: false,
            view: view.retain(),
            native,
            link: None,
            delegate,
            running: false,
            background: [f32::NAN; 4],
        })
    }
    /// Keep the view, display link and text input intact. An unattached layer can already
    /// supply images once its drawable size is set.
    pub fn replace(
        &mut self,
        device: Option<&ProtocolObject<dyn MTLDevice>>,
        wake: impl Fn() + Send + Sync + 'static,
    ) {
        self.content = match device {
            Some(device) => Content::Metal(MetalContent::new(device, wake)),
            None => Content::Cpu {
                stage: Stage::new(),
                surfaces: Surfaces::default(),
            },
        };
        self.needs_attach = true;
    }
    /// Sets the size of the next images in pixels, and the pixels per point.
    pub fn resize(&self, size: [u32; 2], scale: f32) {
        match &self.content {
            Content::Metal(metal) => metal.resize(size, scale),
            // The layers get the size of the next surface together with it.
            Content::Cpu { .. } => {}
        }
    }
    pub fn window(&self) -> &NSWindow {
        &self.native
    }
    /// Makes the input method forget its unfinished text.
    pub fn discard_marked_text(&self) {
        if let Some(context) = self.view.inputContext() {
            context.discardMarkedText();
        }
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
    /// image is in use. Returns `None` later, because further images come from the other thread.
    pub fn first_image(&mut self, size: [u32; 2]) -> Result<Option<Image>, AppError> {
        match &self.content {
            Content::Metal(metal) if metal.supply.is_some() => Ok(None),
            Content::Metal(metal) => {
                let drawable = metal.layer.nextDrawable();
                Ok(drawable.map(|d| Image::Drawable(Drawable::new(d))))
            }
            Content::Cpu { .. } if size.contains(&0) => Ok(None),
            Content::Cpu { .. } => self.take_image(size),
        }
    }
    /// Uses a new device. All images of the old one are gone.
    pub fn set_device(&mut self, device: &ProtocolObject<dyn MTLDevice>) {
        let Content::Metal(metal) = &mut self.content else {
            return;
        };
        self.link = None;
        metal.supply = None;
        self.delegate.ivars().set(None);
        self.running = false;
        metal.layer.setDevice(Some(device));
    }
    /// Starts or pauses the images.
    pub fn set_running(&mut self, running: bool) {
        if self.running == running {
            return;
        }
        self.running = running;
        let (view, delegate) = (&self.view, &self.delegate);
        let link = self.link.get_or_insert_with(|| Link::new(view, delegate));
        link.0.setPaused(!running);
        if !running {
            self.delegate.ivars().set(None);
        }
    }
    /// The call of the display since the last time, if there was one.
    pub fn take_refresh(&self) -> Option<Refresh> {
        self.delegate.ivars().take()
    }
    /// An image of a size, if one is free. Otherwise, `wake` runs when Metal has one, and a
    /// surface can be free at the next refresh.
    pub fn take_image(&mut self, size: [u32; 2]) -> Result<Option<Image>, AppError> {
        match &mut self.content {
            Content::Metal(metal) => Ok(metal.supply().take(size).map(Image::Drawable)),
            Content::Cpu { surfaces, .. } => match surfaces.take(size, Surface::bgra) {
                Ok(at) => Ok(at.map(Image::Surface)),
                Err(NoSurface) => Err(AppError::NoSurface),
            },
        }
    }
    /// Lets `f` draw into an image, which it gets with its size in pixels.
    pub fn draw<R>(
        &mut self,
        image: &Image,
        f: impl FnOnce([u32; 2], Target<'_>) -> Result<Option<R>, GraphicsError>,
    ) -> Result<Option<R>, GraphicsError> {
        match (image, &mut self.content) {
            (Image::Drawable(drawable), _) => f(drawable.size(), drawable.target().into()),
            (Image::Surface(at), Content::Cpu { surfaces, .. }) => {
                let size = surfaces.size(*at);
                surfaces.draw(*at, |target| f(size, target.into()))
            }
            (Image::Surface(_), Content::Metal(_)) => unreachable!("only the CPU has surfaces"),
        }
    }
    /// Shows a surface that [`Self::draw`] has drawn, and a new picture of the video. `spot` says
    /// where the video is, if the window has one. Metal shows its images itself.
    pub fn show(
        &mut self,
        image: Option<&Image>,
        spot: Option<Spot>,
        video: Option<Picture>,
        scale: f32,
    ) {
        if let Content::Cpu { stage, surfaces } = &mut self.content {
            let content = match image {
                Some(Image::Surface(at)) => Some(surfaces.share(*at)),
                _ => None,
            };
            stage.show(content, spot, video, scale);
        }
        if self.needs_attach && image.is_some() {
            self.view.setLayer(Some(match &self.content {
                Content::Metal(metal) => &metal.layer,
                Content::Cpu { stage, .. } => &stage.root,
            }));
            self.needs_attach = false;
        }
    }
    /// Gets an image for the next frame in advance.
    pub fn prepare_image(&mut self) {
        if let Content::Metal(metal) = &mut self.content {
            metal.supply().prepare();
        }
    }
    /// Returns an image that was not used.
    pub fn give_back(&mut self, image: Image) {
        if let (Content::Metal(metal), Image::Drawable(image)) = (&mut self.content, image) {
            metal.supply().give_back(image);
        }
    }
    /// Frees the memory that a hidden window does not need. What it shows stays for the time
    /// when it comes back.
    pub fn free_unused(&mut self) {
        if let Content::Cpu { surfaces, .. } = &mut self.content {
            surfaces.free_unused();
        }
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
