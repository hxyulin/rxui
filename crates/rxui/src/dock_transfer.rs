//! Application-controlled proposals between explicitly bound dock surfaces.
use crate::{DockDropTarget, DockNodeId, DockSurfaceId, Key};

/// A proposal to move a panel to a dock with another surface, sent on release.
///
/// Nothing changes until the application applies it, for example with
/// [`DockWorkspace::transfer`](crate::DockWorkspace::transfer).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct DockTransferEvent {
    /// Surface containing the original header.
    pub source_surface: DockSurfaceId,
    /// Original group; applications must revalidate membership when accepting.
    pub source_group: DockNodeId,
    /// Application panel identity.
    pub panel: Key,
    /// Explicitly bound destination surface.
    pub target_surface: DockSurfaceId,
    /// Proposed insertion or split in the destination tree.
    pub target: DockDropTarget,
}

/// A panel released outside every dock.
///
/// The application decides whether to open a window for it.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct DockDetachEvent {
    /// Surface containing the original header.
    pub source_surface: DockSurfaceId,
    /// Original group; applications must revalidate membership when accepting.
    pub source_group: DockNodeId,
    /// Application panel identity.
    pub panel: Key,
    /// Release position in logical source-window coordinates, not desktop units.
    pub position: [f32; 2],
}
