//! Ticks from the display showing a window, one per refresh.
//!
//! Only macOS needs them. On Wayland, winit already holds redraws until the
//! compositor's frame callback. X11 and Windows have no equivalent in winit.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod macos {
    use objc2::{
        DefinedClass, MainThreadOnly, define_class, msg_send, rc::Retained, runtime::NSObject, sel,
    };
    use objc2_app_kit::NSView;
    use objc2_foundation::{MainThreadMarker, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes};
    use objc2_quartz_core::CADisplayLink;
    use std::{cell::Cell, time::Duration};
    use winit::{
        raw_window_handle::{HasWindowHandle, RawWindowHandle},
        window::Window,
    };

    define_class!(
        // SAFETY: NSObject has no subclassing requirements and Target does not
        // implement Drop.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = Cell<Option<Duration>>]
        struct Target;

        impl Target {
            // SAFETY: a display link's selector takes the link and returns nothing.
            #[unsafe(method(tick:))]
            fn tick(&self, link: &CADisplayLink) {
                let interval = Duration::try_from_secs_f64(link.duration()).unwrap_or_default();
                self.ivars().set(Some(interval));
            }
        }

        // SAFETY: NSObjectProtocol adds no requirements to an NSObject subclass.
        unsafe impl NSObjectProtocol for Target {}
    );

    pub(crate) struct DisplayLink {
        link: Retained<CADisplayLink>,
        target: Retained<Target>,
    }
    impl DisplayLink {
        /// Creates a paused link, or `None` before macOS 14.
        pub(crate) fn new(window: &Window) -> Option<Self> {
            let main = MainThreadMarker::new()?;
            let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
                return None;
            };
            // SAFETY: winit's handle points to the window's live NSView, and this is
            // the main thread. The reference does not outlive `window`'s borrow.
            let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
            if !view.respondsToSelector(sel!(displayLinkWithTarget:selector:)) {
                return None;
            }
            let target = Target::alloc(main).set_ivars(Cell::new(None));
            // SAFETY: NSObject's init has this signature.
            let target: Retained<Target> = unsafe { msg_send![super(target), init] };
            // SAFETY: Target implements `tick:` with the signature a link calls.
            let link = unsafe { view.displayLinkWithTarget_selector(&target, sel!(tick:)) };
            link.setPaused(true);
            // Common modes keep ticks coming while a menu or a resize tracks events.
            // SAFETY: this is the main thread's own run loop.
            unsafe {
                link.addToRunLoop_forMode(&NSRunLoop::currentRunLoop(), NSRunLoopCommonModes);
            }
            Some(Self { link, target })
        }
        /// Refresh interval, if the display ticked since the last call. A tick also
        /// wakes the event loop.
        pub(crate) fn take_tick(&self) -> Option<Duration> {
            self.target.ivars().take()
        }
        pub(crate) fn set_running(&self, running: bool) {
            self.link.setPaused(!running);
        }
    }
    impl Drop for DisplayLink {
        fn drop(&mut self) {
            // The run loop retains the link until this call.
            self.link.invalidate();
        }
    }
}
#[cfg(target_os = "macos")]
pub(crate) use macos::DisplayLink;

#[cfg(not(target_os = "macos"))]
pub(crate) enum DisplayLink {}
#[cfg(not(target_os = "macos"))]
impl DisplayLink {
    pub(crate) fn new(_: &winit::window::Window) -> Option<Self> {
        None
    }
    pub(crate) fn take_tick(&self) -> Option<std::time::Duration> {
        match *self {}
    }
    pub(crate) fn set_running(&self, _: bool) {
        match *self {}
    }
}
