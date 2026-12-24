//! Element geometry for views, through [`AnchorHandle`].
use crate::{Bounds, MountId, ReadContext, Runtime, Ui};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    fmt,
    rc::Rc,
};

/// Gives overlays the position of an element.
///
/// Bind it with [`Element::anchor_handle`](crate::Element::anchor_handle), once per UI.
/// Windows can share a handle: each has its own position.
#[derive(Clone, Default)]
pub struct AnchorHandle(Rc<RefCell<Data>>);
#[derive(Default)]
struct Data {
    /// Per UI tree.
    bindings: HashMap<u64, Binding>,
    /// Views that read the bounds, with what they saw.
    readers: HashMap<MountId, Option<AnchorBounds>>,
}
struct Binding {
    scopes: Rc<HashSet<MountId>>,
    bounds: Option<AnchorBounds>,
}
/// Where an anchor is, in logical window coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct AnchorBounds {
    /// The whole border box.
    pub full: Bounds,
    /// The part that no scroll area or other clip hides. It is never empty.
    pub visible: Bounds,
}
pub(crate) type AnchorDependencies = Vec<(AnchorHandle, Option<AnchorBounds>)>;

impl fmt::Debug for AnchorHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnchorHandle").finish_non_exhaustive()
    }
}
impl AnchorHandle {
    /// Creates an unbound anchor.
    pub fn new() -> Self {
        Self::default()
    }
    pub(crate) fn id(&self) -> usize {
        Rc::as_ptr(&self.0) as usize
    }
    /// Where the element with this handle is in the window of the reading view or
    /// listener, as of the last layout. `None` before its first layout, after its
    /// removal, and while it is hidden, inert or scrolled out of view.
    ///
    /// A view that reads it is evaluated again when the bounds change, before the frame
    /// is drawn. That includes every step of a scroll, so read it in a small view. What
    /// the view returns must not move the element, or preparation fails with
    /// [`crate::UiError::UnstableControlLayout`]. To place a popup, use [`crate::popover`],
    /// which follows its anchor without an evaluation.
    pub fn bounds(&self, cx: &impl ReadContext) -> Option<AnchorBounds> {
        let scope = cx.placement_scope()?;
        let bounds = {
            let data = self.0.borrow();
            let mut bindings = data.bindings.values();
            bindings
                .find(|b| b.scopes.contains(&scope))
                .and_then(|b| b.bounds)
        };
        cx.track_anchor(self, bounds);
        bounds
    }
}
/// The anchors that a mounted view read during its last evaluation.
pub(crate) struct AnchorReads {
    mount: MountId,
    handles: AnchorDependencies,
}
impl AnchorReads {
    pub(crate) fn new(mount: MountId, handles: AnchorDependencies) -> Self {
        for (handle, seen) in &handles {
            handle.0.borrow_mut().readers.insert(mount, *seen);
        }
        Self { mount, handles }
    }
}
impl Drop for AnchorReads {
    fn drop(&mut self) {
        for (handle, _) in &self.handles {
            handle.0.borrow_mut().readers.remove(&self.mount);
        }
    }
}
#[cfg(test)]
#[path = "anchor_tests.rs"]
mod tests;

/// The handles bound in one [`Ui`].
#[derive(Default)]
pub(crate) struct Anchors {
    tree: u64,
    bound: HashMap<usize, AnchorHandle>,
    scopes: Rc<HashSet<MountId>>,
    mounts: Option<u64>,
}
impl Drop for Anchors {
    fn drop(&mut self) {
        for handle in self.bound.values() {
            handle.0.borrow_mut().bindings.remove(&self.tree);
        }
    }
}
impl Ui {
    /// Passes the current bounds to the handles, and marks the views that saw others.
    pub(crate) fn publish_anchors(&mut self, runtime: &Runtime) {
        let current: HashMap<_, _> = self.anchor_nodes().collect();
        if current.is_empty() && self.anchors.is_none() {
            return;
        }
        let mut anchors = self.anchors.take().unwrap_or_default();
        anchors.tree = self.tree_id();
        if anchors.mounts != Some(self.mount_revision()) {
            anchors.scopes = Rc::new(self.mount_ids().collect());
            anchors.mounts = Some(self.mount_revision());
        }
        let publish = |handle: &AnchorHandle, bounds| {
            let mut data = handle.0.borrow_mut();
            let binding = Binding {
                scopes: anchors.scopes.clone(),
                bounds,
            };
            data.bindings.insert(anchors.tree, binding);
            for (&reader, seen) in &data.readers {
                if *seen != bounds && anchors.scopes.contains(&reader) {
                    runtime.inner.invalidate_mount(reader);
                }
            }
        };
        for (id, handle) in &anchors.bound {
            if !current.contains_key(id) {
                publish(handle, None);
                handle.0.borrow_mut().bindings.remove(&anchors.tree);
            }
        }
        anchors.bound.clear();
        for (id, (handle, bounds)) in current {
            publish(&handle, bounds);
            anchors.bound.insert(id, handle);
        }
        self.anchors = Some(anchors);
    }
}
