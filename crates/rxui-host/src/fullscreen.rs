//! Fullscreen requests, held while macOS animates a window into or out of fullscreen.
//!
//! winit holds them too, but repeats them from inside AppKit's notification that the
//! animation ended. AppKit ignores them there, and winit then reports the wrong state.
use winit::window::{Fullscreen, Window};

pub(crate) struct Requests {
    #[cfg(target_os = "macos")]
    animation: Option<macos::Animation>,
    held: Option<bool>,
}
impl Requests {
    pub(crate) fn new(window: &Window) -> Self {
        #[cfg(not(target_os = "macos"))]
        let _ = window;
        Self {
            #[cfg(target_os = "macos")]
            animation: macos::Animation::new(window),
            held: None,
        }
    }
    fn animating(&self, window: &Window) -> bool {
        #[cfg(target_os = "macos")]
        return self
            .animation
            .as_ref()
            .is_some_and(|animation| animation.runs(window.fullscreen().is_some()));
        #[cfg(not(target_os = "macos"))]
        {
            let _ = window;
            false
        }
    }
    pub(crate) fn set(&mut self, window: &Window, fullscreen: bool) {
        self.held = Some(fullscreen);
        self.apply(window);
    }
    /// Makes the last held request once no animation runs. Call it outside of AppKit's
    /// notifications.
    pub(crate) fn apply(&mut self, window: &Window) {
        if self.held.is_some()
            && !self.animating(window)
            && let Some(fullscreen) = self.held.take()
        {
            window.set_fullscreen(fullscreen.then_some(Fullscreen::Borderless(None)));
        }
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod macos {
    use objc2::{
        DefinedClass, MainThreadOnly, define_class, msg_send, rc::Retained, runtime::NSObject, sel,
    };
    use objc2_app_kit::{
        NSView, NSWindowDidEnterFullScreenNotification, NSWindowDidExitFullScreenNotification,
        NSWindowWillEnterFullScreenNotification, NSWindowWillExitFullScreenNotification,
    };
    use objc2_foundation::{
        MainThreadMarker, NSNotification, NSNotificationCenter, NSObjectProtocol,
    };
    use std::cell::Cell;
    use winit::{
        raw_window_handle::{HasWindowHandle, RawWindowHandle},
        window::Window,
    };

    #[derive(Clone, Copy, PartialEq)]
    enum Phase {
        Still,
        Entering,
        Leaving,
    }

    define_class!(
        // SAFETY: NSObject has no subclassing requirements and Observer does not
        // implement Drop.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = Cell<Phase>]
        struct Observer;

        // SAFETY: the selector of an observer takes the notification and returns nothing.
        impl Observer {
            #[unsafe(method(entering:))]
            fn entering(&self, _: &NSNotification) {
                self.ivars().set(Phase::Entering);
            }
            #[unsafe(method(leaving:))]
            fn leaving(&self, _: &NSNotification) {
                self.ivars().set(Phase::Leaving);
            }
            #[unsafe(method(ended:))]
            fn ended(&self, _: &NSNotification) {
                self.ivars().set(Phase::Still);
            }
        }

        // SAFETY: NSObjectProtocol adds no requirements to an NSObject subclass.
        unsafe impl NSObjectProtocol for Observer {}
    );

    pub(super) struct Animation(Retained<Observer>);
    impl Animation {
        pub(super) fn new(window: &Window) -> Option<Self> {
            let main = MainThreadMarker::new()?;
            let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
                return None;
            };
            // SAFETY: winit's handle points to the window's live NSView, and this is
            // the main thread. The reference does not outlive `window`'s borrow.
            let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
            let native = view.window()?;
            let observer = Observer::alloc(main).set_ivars(Cell::new(Phase::Still));
            // SAFETY: NSObject's init has this signature.
            let observer: Retained<Observer> = unsafe { msg_send![super(observer), init] };
            let center = NSNotificationCenter::defaultCenter();
            // SAFETY: the names are AppKit's constants, and Observer implements each
            // selector with the signature that the center calls. `drop` removes it.
            unsafe {
                for (selector, name) in [
                    (sel!(entering:), NSWindowWillEnterFullScreenNotification),
                    (sel!(leaving:), NSWindowWillExitFullScreenNotification),
                    (sel!(ended:), NSWindowDidEnterFullScreenNotification),
                    (sel!(ended:), NSWindowDidExitFullScreenNotification),
                ] {
                    center.addObserver_selector_name_object(
                        &observer,
                        selector,
                        Some(name),
                        Some(&native),
                    );
                }
            }
            Some(Self(observer))
        }
        /// `fullscreen` is what winit reports. AppKit sends no notification when it fails
        /// to enter fullscreen, but winit then goes back to reporting none.
        pub(super) fn runs(&self, fullscreen: bool) -> bool {
            match self.0.ivars().get() {
                Phase::Still => false,
                Phase::Entering => fullscreen,
                Phase::Leaving => true,
            }
        }
    }
    impl Drop for Animation {
        fn drop(&mut self) {
            // SAFETY: the observer was added in `new`.
            unsafe { NSNotificationCenter::defaultCenter().removeObserver(&self.0) };
        }
    }
}
