//! The window below the pointer.
//!
//! X11 tells it. A window on Wayland does not know where it is, so the compositor routes the drag,
//! which takes over the pointer until the release. The crate draglet does this.
use super::{ContentId, Shown, State, System};
use crate::host::drag;
use draglet::{
    Target,
    wayland::{Event, FileEvent, WaylandAdapter},
};
use std::sync::Arc;
use winit::{
    event::WindowEvent,
    event_loop::OwnedDisplayHandle,
    window::{Window, WindowId},
};

/// Seconds between two looks for news of a drag. winit does not wake for them, because they are in
/// a queue that it does not know.
const LOOK: f64 = 1. / 120.;

/// Drags between windows on Wayland.
pub(super) struct Router {
    adapter: WaylandAdapter,
    /// The window of a drag that the compositor routes.
    source: Option<WindowId>,
    reading_files: bool,
}
impl Router {
    pub fn new(display: OwnedDisplayHandle, wake: impl Fn() + Send + 'static) -> Option<Self> {
        let adapter = WaylandAdapter::new(display);
        let adapter = adapter.inspect_err(|error| log::warn!("no drags between windows: {error}"));
        let mut adapter = adapter.ok()?;
        if let Err(error) = adapter.enable_file_drops(wake) {
            log::warn!("Wayland file drops unavailable: {error}");
        }
        Some(Self {
            adapter,
            reading_files: false,
            source: None,
        })
    }
    pub fn add(&mut self, window: &Arc<Window>) {
        if let Err(error) = self.adapter.register(window) {
            log::warn!("a window takes no drags from others: {error}");
        }
    }
    pub fn remove(&mut self, window: WindowId) {
        self.adapter.unregister(window);
    }
    pub fn wakes_at(&self) -> Option<f64> {
        (self.source.is_some() || self.reading_files).then(|| super::now() + LOOK)
    }
}
impl Shown {
    /// Tells files of the system. winit has them on X11 only.
    pub fn turn_files(&mut self, window: &mut crate::Window) {
        let system = &self.system;
        let scale = self.scale;
        self.input.files.turn(window, || match system {
            System::X11(window) => Some(window.pointer()?.map(|v| v / scale)),
            System::Wayland(_) => None,
        });
    }
}
impl State {
    /// The top window below the pointer on X11, if it is one of ours.
    fn find_target(windows: &[Shown]) -> Option<(ContentId, [f32; 2])> {
        let x11 = |shown: &Shown| match &shown.system {
            System::X11(window) => window.number(),
            System::Wayland(_) => None,
        };
        let desktop = windows.iter().find_map(|shown| match &shown.system {
            System::X11(window) => window.desktop(),
            System::Wayland(_) => None,
        })?;
        let ours = |number| windows.iter().find(|w| x11(w) == Some(number));
        let found = desktop.window_at_pointer(|number| ours(number).is_some());
        let (number, at) = found
            .inspect_err(|error| log::warn!("the window below the pointer is unknown: {error}"))
            .ok()??;
        let shown = ours(number)?;
        Some((shown.content, at.map(|v| v / shown.scale)))
    }
    /// After an event of a window.
    pub(super) fn follow_drag(&mut self, source: ContentId, event: &WindowEvent) {
        let is_ours = self.shell.contents.get(source).is_drag_source();
        let Some(router) = &mut self.router else {
            if is_ours && matches!(event, WindowEvent::CursorMoved { .. }) {
                let windows = &self.windows;
                drag::follow(&mut self.shell.contents, source, || {
                    Self::find_target(windows)
                });
            }
            return;
        };
        // A single window gets everything from the compositor anyway.
        if is_ours && router.source.is_none() && self.windows.len() > 1 {
            let shown = self.windows.iter().find(|w| w.content == source);
            let id = shown.expect("it got the event").native.id();
            match router.adapter.begin_capture(id) {
                Ok(()) => router.source = Some(id),
                Err(error) => log::warn!("the drag stays in its window: {error}"),
            }
        }
    }
    /// Takes what the compositor told about a drag.
    pub(super) fn take_drag(&mut self) {
        let Some(router) = &mut self.router else {
            return;
        };
        if let Err(error) = router.adapter.pump() {
            log::warn!("a drag ended: {error}");
        }
        router.reading_files = router.adapter.dispatch_files(|event| {
            let id = match &event {
                FileEvent::Entered { window, .. }
                | FileEvent::Moved(window, _)
                | FileEvent::Left(window)
                | FileEvent::Dropped(window) => *window,
            };
            let Some(shown) = self.windows.iter_mut().find(|w| w.native.id() == id) else {
                return false;
            };
            let window = self.shell.contents.get(shown.content);
            window.set_time(super::time());
            shown.input.since.get_or_insert_with(super::now);
            // The compositor already sends logical coordinates relative to this surface.
            let taken = match event {
                FileEvent::Entered {
                    position, paths, ..
                } => {
                    window.files_over(paths, Some(position.map(|v| v as f32)));
                    window.drop_target().is_some()
                }
                FileEvent::Moved(_, position) => {
                    window.drag_to(Some(position.map(|v| v as f32)));
                    window.drop_target().is_some()
                }
                FileEvent::Left(_) => window.cancel_drag(),
                FileEvent::Dropped(_) => window.drop_drag(),
            };
            shown.fulfill(window);
            taken
        });
        let events = router.adapter.take_events();
        let Some(source) = router.source else {
            return;
        };
        let find = |id| {
            let shown = self.windows.iter().find(|w| w.native.id() == id);
            shown.map(|shown| shown.content)
        };
        let place = |target| match target {
            Target::Window { window, position } => {
                Some((find(window)?, position.map(|v| v as f32)))
            }
            _ => None,
        };
        let content = find(source);
        let contents = &mut self.shell.contents;
        let mut has_ended = false;
        for event in events {
            match event {
                Event::TargetChanged { target, .. } => contents.0.move_drag(place(target)),
                Event::Dropped { target, .. } => {
                    contents.0.move_drag(place(target));
                    contents.0.drop_drag();
                    has_ended = true;
                }
                // The compositor says this for Escape and for a release above none of our windows.
                Event::Cancelled { .. } => {
                    if contents.0.has_drag_above()
                        && let Some(id) = content
                    {
                        contents.get(id).cancel_drag();
                    }
                    contents.0.move_drag(None);
                    contents.0.drop_drag();
                    has_ended = true;
                }
            }
        }
        // The application can end it too, for example with Escape.
        has_ended |= content.is_none_or(|id| !contents.get(id).is_drag_source());
        if has_ended {
            router.source = None;
            router.adapter.end_capture(source);
            // winit does not get this release.
            if let Some(shown) = self.windows.iter_mut().find(|w| w.native.id() == source) {
                let window = contents.get(shown.content);
                let button = crate::PointerButton::Primary;
                shown.input.button(window, button, false);
            }
        }
    }
}
