//! Connects a window with the assistive technology of the system.
#[cfg(target_os = "macos")]
use super::system::notices::first_tree;
use super::{Message, Renderer, WindowCanvas};
use crate::Window as Content;
use accesskit_winit::{Adapter, Event, WindowEvent};
use winit::{
    event_loop::{ActiveEventLoop, EventLoopProxy},
    window::Window,
};

/// Runs `replace`, which gives the adapter the first real tree.
#[cfg(not(target_os = "macos"))]
fn first_tree(_: &Window, replace: impl FnOnce()) {
    replace();
}

impl From<Event> for Message {
    fn from(event: Event) -> Self {
        Self::Accessibility(event)
    }
}

/// The adapter of one window. It has no tree until something on the system asks for one.
pub(super) struct Accessibility {
    adapter: Adapter,
}
impl Accessibility {
    /// Connects a window that was never visible.
    pub fn new(
        event_loop: &ActiveEventLoop,
        native: &Window,
        proxy: EventLoopProxy<Message>,
    ) -> Self {
        Self {
            adapter: Adapter::with_event_loop_proxy(event_loop, native, proxy),
        }
    }
    /// Tells the system about the focus and the place of the window.
    pub fn event(&mut self, native: &Window, event: &winit::event::WindowEvent) {
        self.adapter.process_event(native, event);
    }
    /// Does what the system asks for.
    pub fn request(&mut self, window: &mut Content, native: &Window, request: &WindowEvent) {
        match request {
            WindowEvent::InitialTreeRequested => {
                let title = native.title();
                let adapter = &mut self.adapter;
                first_tree(native, || {
                    adapter.update_if_active(|| window.start_accessibility(&title));
                });
            }
            WindowEvent::ActionRequested(request) => {
                window.accessibility_action(request);
            }
            WindowEvent::AccessibilityDeactivated => window.stop_accessibility(),
        }
    }
    /// Gives the system what changed. A window that nobody can see draws no frames, but a screen
    /// reader can still read it, so it gets one here that is not drawn.
    pub fn update(
        &mut self,
        canvas: &mut WindowCanvas,
        window: &mut Content,
        renderer: &mut Renderer,
        is_visible: bool,
    ) {
        if !window.has_accessibility() {
            return;
        }
        if !is_visible && window.needs_frame() {
            renderer.frame_without_drawing(canvas, window);
        }
        // Otherwise the next frame comes first.
        if !window.needs_frame()
            && let Some(update) = window.accessibility_update()
        {
            self.adapter.update_if_active(|| update);
        }
    }
}
