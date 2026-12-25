//! The window below the pointer.
use super::{ContentId, Shown, State};
use crate::host::drag;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSEvent, NSWindow};

/// Where the pointer is in the content of a window, in logical pixels.
fn place(window: &NSWindow) -> Option<[f32; 2]> {
    let at = window.convertPointFromScreen(NSEvent::mouseLocation());
    let height = window.contentView()?.frame().size.height;
    Some([at.x as f32, (height - at.y) as f32])
}
impl Shown {
    /// Tells files of the system.
    pub fn turn_files(&mut self, window: &mut crate::Window) {
        let layer = &self.layer;
        self.input.files.turn(window, || place(layer.window()));
    }
}
impl State {
    /// The front window below the pointer, if it is one of ours.
    fn find_target(windows: &[Shown]) -> Option<(ContentId, [f32; 2])> {
        let main = MainThreadMarker::new()?;
        let at = NSEvent::mouseLocation();
        let front = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(at, 0, main);
        let shown = (windows.iter()).find(|w| w.layer.window().windowNumber() == front)?;
        Some((shown.content, place(shown.layer.window())?))
    }
    /// After an event of a window.
    pub(super) fn follow_drag(&mut self, source: ContentId) {
        let windows = &self.windows;
        drag::follow(&mut self.shell.contents, source, || {
            Self::find_target(windows)
        });
    }
}
