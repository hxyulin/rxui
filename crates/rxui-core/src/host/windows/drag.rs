//! The window below the pointer.
//!
//! winit keeps the pointer in the window with the press, so its moves come from outside too. The
//! crate draglet finds the window that is on top there.
use super::{ContentId, Shown, State};
use crate::host::drag;
use draglet::{Adapter, Target};
use winit::event::WindowEvent;

/// Hears the windows. `None` if the system does not allow it.
pub(super) fn adapter() -> Option<Adapter> {
    let adapter = Adapter::new();
    adapter
        .inspect_err(|error| log::warn!("no drags between windows: {error}"))
        .ok()
}
impl Shown {
    /// Tells files of the system.
    pub fn turn_files(&mut self, window: &mut crate::Window) {
        let (handle, scale) = (self.system.hook.handle(), self.scale);
        self.input
            .files
            .turn(window, || handle.pointer().map(|at| at.map(|v| v / scale)));
    }
}
impl State {
    /// The front window below the pointer, if it is one of ours.
    fn find_target(
        adapter: Option<&mut Adapter>,
        windows: &[Shown],
    ) -> Option<(ContentId, [f32; 2])> {
        let Target::Window { window, position } = adapter?.target_at_pointer() else {
            return None;
        };
        let shown = windows.iter().find(|w| w.native.id() == window)?;
        Some((shown.content, position.map(|v| v as f32)))
    }
    /// After an event of a window.
    pub(super) fn follow_drag(&mut self, source: ContentId, event: &WindowEvent) {
        if matches!(event, WindowEvent::CursorMoved { .. }) {
            let (adapter, windows) = (self.drags.as_mut(), &self.windows);
            drag::follow(&mut self.shell.contents, source, || {
                Self::find_target(adapter, windows)
            });
        }
    }
}
