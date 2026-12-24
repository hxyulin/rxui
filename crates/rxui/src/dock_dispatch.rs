//! Header drag defaults, opt-in surface transfers and geometric docking previews.
use super::*;
use crate::{
    DockDetachEvent, DockDropQuery, DockDropTarget, DockEvent, DockNodeId, DockSide, DockSurfaceId,
    DockTransferEvent, Listener, SplitPosition,
    dock_view::{Metadata, Properties},
    input::{Cursor, InputResult, PointerButton, PointerCancelReason},
};

/// Current proposed drop in logical window coordinates. Preview rectangles describe
/// the current destination pane; final allocation can change after source collapse.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct DockDropPreview {
    /// Checked model operation proposed on release.
    pub target: DockDropTarget,
    /// Visible destination area, or a narrow header insertion marker.
    pub bounds: Bounds,
    /// True for an insertion marker, false for a center/edge pane highlight.
    pub insertion: bool,
}
/// Borrowed snapshot of an active, placement-local drag. No snapshot exists until
/// the movement threshold is crossed. Custom painters can use it for feedback.
#[derive(Debug)]
#[non_exhaustive]
pub struct DockDragInfo<'a> {
    /// Original tab group.
    pub source: DockNodeId,
    /// Panel being dragged.
    pub panel: &'a Key,
    /// Current logical pointer position.
    pub position: [f32; 2],
    /// Current destination, absent outside eligible groups/over blocked content.
    pub preview: Option<DockDropPreview>,
}
#[derive(Clone)]
pub(super) struct Drag {
    root: ElementId,
    header: ElementId,
    group: DockNodeId,
    panel: Key,
    surface: Option<DockSurfaceId>,
    scope: Option<Key>,
    press: [f32; 2],
    active: bool,
    external_release: bool,
    pub(super) inside: bool,
    pub(super) preview: Option<DockDropPreview>,
}
/// A header that can begin a drag, with the settings of its dock.
struct Source<'a> {
    root: ElementId,
    group: DockNodeId,
    panel: Key,
    config: &'a Properties,
}
/// Where a drop would go now, with the root of the dock that takes it.
struct Destination<'a> {
    root: ElementId,
    preview: DockDropPreview,
    route: Route<'a>,
}
/// Who learns of a drop. Building one checks that the drop is allowed to go there.
#[derive(Clone, Copy)]
enum Route<'a> {
    /// The dock that the panel comes from also takes it.
    Same(&'a Listener<DockEvent>),
    /// Another dock takes it.
    Transfer {
        listener: &'a Listener<DockTransferEvent>,
        source: DockSurfaceId,
        target: DockSurfaceId,
    },
}
impl<'a> Route<'a> {
    fn transfer(source: &'a Properties, target: &Properties) -> Option<Self> {
        let route = Self::Transfer {
            listener: source.transfer.as_ref()?,
            source: source.surface?,
            target: target.surface?,
        };
        let scope = source.transfer_scope.as_ref()?;
        (source.surface != target.surface && target.transfer_scope.as_ref() == Some(scope))
            .then_some(route)
    }
}
impl Destination<'_> {
    /// Proposes the drop to the application.
    fn dispatch(&self, runtime: &mut Runtime, drag: &Drag) -> Result<Dispatch, UiError> {
        let panel = drag.panel.clone();
        let target = self.preview.target;
        Ok(match self.route {
            Route::Same(listener) => {
                let event = DockEvent::Drop {
                    source: drag.group,
                    panel,
                    target,
                };
                runtime.update(|cx| listener.dispatch(&event, cx))?
            }
            Route::Transfer {
                listener,
                source: source_surface,
                target: target_surface,
            } => {
                let event = DockTransferEvent {
                    source_surface,
                    source_group: drag.group,
                    panel,
                    target_surface,
                    target,
                };
                runtime.update(|cx| listener.dispatch(&event, cx))?
            }
        })
    }
}
/// Owned source description for a custom host coordinating separate `Ui`s.
/// Obtain a preview snapshot with [`Ui::dock_drag_session`], then take the
/// release token with [`Ui::take_dock_drag_session`]. The host chooses the actual
/// native destination and converts its pointer position into destination logical
/// coordinates. This type does not infer desktop positions or window stacking.
pub struct DockDragSession {
    drag: Drag,
    source: Properties,
    surface: DockSurfaceId,
    scope: Key,
    released: bool,
}
impl DockDragSession {
    /// None unless the source dock is bound to a surface and a transfer scope.
    fn new(drag: Drag, source: &Properties, released: bool) -> Option<Self> {
        Some(Self {
            surface: source.surface?,
            scope: source.transfer_scope.clone()?,
            source: source.clone(),
            drag,
            released,
        })
    }
    /// Explicit source workspace surface.
    pub fn source_surface(&self) -> DockSurfaceId {
        self.surface
    }
    /// Original source group, revalidated by application transfer acceptance.
    pub fn source_group(&self) -> DockNodeId {
        self.drag.group
    }
    /// Application panel identity.
    pub fn panel(&self) -> &Key {
        &self.drag.panel
    }
    /// Explicit transfer scope shared by participating surfaces.
    pub fn transfer_scope(&self) -> &Key {
        &self.scope
    }
}
impl Ui {
    fn dock_metadata(&self, id: ElementId) -> Option<&Metadata> {
        self.nodes.get(&id)?.element.input.as_ref()?.dock.as_deref()
    }
    fn dock_location(&self, mut id: ElementId) -> Option<(ElementId, ElementId, DockNodeId)> {
        let mut group = None;
        loop {
            if self.is_overlay(id) {
                return None;
            }
            match self.dock_metadata(id) {
                Some(Metadata::Group(key)) if group.is_none() => group = Some((id, *key)),
                Some(Metadata::Root(_)) => {
                    let (element, key) = group?;
                    return Some((id, element, key));
                }
                _ => {}
            }
            id = self.nodes.get(&id)?.parent?;
        }
    }
    fn dock_config(&self, root: ElementId) -> Option<&Properties> {
        match self.dock_metadata(root)? {
            Metadata::Root(p) => Some(p),
            _ => None,
        }
    }
    fn dock_header(&self, header: ElementId) -> Option<(ElementId, DockNodeId, Key)> {
        let Some(crate::tabs::Properties::Header { key, .. }) = self.tab_properties(header) else {
            return None;
        };
        let (root, element, group) = self.dock_location(header)?;
        // Nested ordinary tabs remain independent controls. Only headers of the
        // directly composed dock tab group can begin a docking gesture.
        let mut current = self.nodes[&header].parent;
        while let Some(id) = current {
            if matches!(
                self.tab_properties(id),
                Some(crate::tabs::Properties::Root { .. })
            ) {
                if id != element {
                    return None;
                }
                break;
            }
            current = self.nodes[&id].parent;
        }
        Some((root, group, key.clone()))
    }
    fn dock_source(&self, header: ElementId) -> Option<Source<'_>> {
        let (root, group, panel) = self.dock_header(header)?;
        let config = self.dock_config(root)?;
        (config.draggable
            && (config.listener.is_some()
                || (config.surface.is_some()
                    && (config.detach.is_some()
                        || (config.transfer_scope.is_some() && config.transfer.is_some()))))
            && self.input_available(header)
            && self.input_available(root))
        .then_some(Source {
            root,
            group,
            panel,
            config,
        })
    }
    fn dock_context(
        &mut self,
        runtime: &mut Runtime,
        header: ElementId,
        position: [f32; 2],
    ) -> Result<InputResult, UiError> {
        let Some((root, group, panel)) = self.dock_header(header) else {
            return Ok(Default::default());
        };
        if !self.input_available(header) {
            return Ok(Default::default());
        }
        let Some(listener) = self.dock_config(root).and_then(|p| p.context_menu.clone()) else {
            return Ok(Default::default());
        };
        self.change_focus(Some(header));
        let event = crate::DockContextEvent {
            group,
            panel,
            position,
        };
        let changed = runtime.update(|cx| listener.dispatch(&event, cx))? == Dispatch::Handled;
        Ok(InputResult {
            changed,
            default_prevented: true,
        })
    }
    pub(super) fn dock_context_pointer(
        &mut self,
        runtime: &mut Runtime,
        target: Option<ElementId>,
        kind: usize,
        button: Option<PointerButton>,
    ) -> Result<InputResult, UiError> {
        if kind == 0
            && button == Some(PointerButton::Secondary)
            && let Some(header) = target
        {
            return self.dock_context(runtime, header, self.input.position);
        }
        Ok(Default::default())
    }
    pub(super) fn dock_context_key(
        &mut self,
        runtime: &mut Runtime,
        target: ElementId,
        event: &crate::KeyEvent,
    ) -> Result<InputResult, UiError> {
        if menu_dispatch::is_context_menu_key(event) {
            let b = self.nodes[&target].bounds;
            return self.dock_context(runtime, target, [b.x, b.y + b.height]);
        }
        Ok(Default::default())
    }
    /// Active header drag in this Ui only. It neither mutates nor retains the model.
    pub fn dock_drag(&self) -> Option<DockDragInfo<'_>> {
        let drag = self
            .dock_drag
            .as_ref()
            .filter(|d| d.active && self.is_prepared())?;
        Some(DockDragInfo {
            source: drag.group,
            panel: &drag.panel,
            position: self.input.position,
            preview: drag.preview,
        })
    }
    #[cfg(all(feature = "native-docking", not(target_arch = "wasm32")))]
    pub(crate) fn native_dock_source(&self) -> bool {
        self.dock_drag
            .as_ref()
            .and_then(|drag| self.dock_config(drag.root))
            .is_some_and(|config| {
                config.surface.is_some()
                    && config.transfer_scope.is_some()
                    && config.transfer.is_some()
            })
    }
    #[cfg(all(feature = "native-docking", not(target_arch = "wasm32")))]
    pub(crate) fn native_dock_preview(
        &mut self,
        session: Option<(DockDragSession, [f32; 2])>,
        outside: bool,
    ) -> bool {
        let before = self.dock_preview_paint();
        self.dock_external_preview = session.map(Box::new);
        self.dock_native_outside = outside;
        before != self.dock_preview_paint()
    }
    #[cfg(all(feature = "native-docking", not(target_arch = "wasm32")))]
    pub(crate) fn native_dock_feedback(&mut self, allowed: bool) {
        self.dock_native_allowed = allowed;
    }
    /// Snapshots an active explicitly bound transfer source for external preview.
    /// A snapshot cannot commit a drop; take a release token to commit it.
    pub fn dock_drag_session(&self) -> Option<DockDragSession> {
        let drag = self
            .dock_drag
            .as_ref()
            .filter(|d| d.active && self.is_prepared())?;
        let source = self.dock_config(drag.root)?;
        source.transfer.as_ref()?;
        DockDragSession::new((**drag).clone(), source, false)
    }
    /// Arms an active gesture for a host-selected external destination. Call just
    /// before routing the native primary release through normal source input.
    /// Release listeners retain capture routing and may prevent the transfer.
    /// After successful routing, take the release token before the next input.
    pub fn prepare_external_dock_release(&mut self) -> bool {
        self.refresh_dock_drag();
        if self.dock_drag_session().is_none() {
            return false;
        }
        self.active_dock_drag().external_release = true;
        true
    }
    /// Takes the token produced by a normally routed, unprevented primary release
    /// after `prepare_external_dock_release`. Capture has already ended before a
    /// destination can dispatch. Request a source redraw to erase its preview.
    /// Dropping the token cancels. Cancellation, prevented release, or another
    /// source pointer/key/wheel input yields no token. This never consumes an
    /// in-progress gesture.
    pub fn take_dock_drag_session(&mut self) -> Option<DockDragSession> {
        self.dock_release.take().map(|session| *session)
    }
    /// Queries a custom host's actual destination in this prepared `Ui`.
    /// Both source snapshot and current destination policies must accept.
    /// The host owns native hit testing, overlap/occlusion and DPI conversion.
    pub fn external_dock_preview(
        &self,
        session: &DockDragSession,
        position: [f32; 2],
    ) -> Option<DockDropPreview> {
        Some(self.external_dock_destination(session, position)?.preview)
    }
    fn external_dock_destination<'a>(
        &'a self,
        session: &'a DockDragSession,
        position: [f32; 2],
    ) -> Option<Destination<'a>> {
        if !self.is_prepared() || position.iter().any(|v| !v.is_finite()) {
            return None;
        }
        self.dock_destination_at(&session.drag, &session.source, None, position)
    }
    /// Consumes a release token and rechecks the destination before dispatching
    /// its transfer to the original source listener. No model changes happen
    /// automatically; applications must validate source membership on acceptance.
    /// Preview snapshots cannot commit, and tokens cannot be cloned or reused.
    pub fn drop_external_dock(
        &mut self,
        runtime: &mut Runtime,
        session: DockDragSession,
        position: [f32; 2],
    ) -> Result<InputResult, UiError> {
        if !session.released {
            return Ok(InputResult::default());
        }
        let Some(destination) = self.external_dock_destination(&session, position) else {
            return Ok(InputResult::default());
        };
        let root = destination.root;
        if destination.dispatch(runtime, &session.drag)? != Dispatch::TargetGone {
            self.focus_dropped_panel(root, session.drag.panel);
        }
        Ok(InputResult {
            changed: true,
            default_prevented: true,
        })
    }
    pub(super) fn dock_cursor(&self) -> Option<Cursor> {
        if let Some(drag) = &self.dock_drag {
            #[cfg(all(feature = "native-docking", not(target_arch = "wasm32")))]
            if drag.active && self.dock_native_outside {
                return Some(if self.dock_native_allowed {
                    Cursor::Grabbing
                } else {
                    Cursor::NotAllowed
                });
            }
            return Some(if !drag.active {
                Cursor::Grab
            } else if drag.preview.is_some() {
                Cursor::Grabbing
            } else {
                Cursor::NotAllowed
            });
        }
        self.hovered
            .and_then(|id| self.dock_source(id))
            .map(|_| Cursor::Grab)
    }
    fn dock_destination(&self, drag: &Drag) -> Option<Destination<'_>> {
        self.dock_destination_at(
            drag,
            self.dock_config(drag.root)?,
            Some(drag.root),
            self.input.position,
        )
    }
    /// The pointer target of a dragged header, which passes through the scrollbars of
    /// docks to the panes they cover.
    fn dock_pointer_target(&self, point: [f32; 2]) -> Option<ElementId> {
        let hit = self.pointer_target(point)?;
        let ElementKind::Scrollbar(bar) = &self.nodes[&hit].element.kind else {
            return Some(hit);
        };
        if bar.overflow.is_none() {
            return Some(hit);
        }
        let viewport = bar.handle.element_in(self.tree)?;
        self.painting_order().iter().rev().copied().find(|id| {
            matches!(self.dock_metadata(*id), Some(Metadata::Group(_)))
                && Self::node_contains(&self.nodes[id], point)
                && self.within(*id, viewport)
        })
    }
    fn dock_target_location(
        &self,
        mut hit: ElementId,
    ) -> Option<(ElementId, ElementId, DockNodeId)> {
        loop {
            // Dock groups intentionally block pointer fallthrough. Only their
            // descendants can shield the group from becoming a drop target.
            if matches!(self.dock_metadata(hit), Some(Metadata::Group(_))) {
                return self.dock_location(hit);
            }
            let node = self.nodes.get(&hit)?;
            if node.element.pointer_events == crate::PointerEvents::Block
                || !self.input_available(hit)
                || self.is_overlay(hit)
            {
                return None;
            }
            hit = node.parent?;
        }
    }
    fn dock_destination_at<'a>(
        &'a self,
        drag: &Drag,
        source: &'a Properties,
        source_root: Option<ElementId>,
        point: [f32; 2],
    ) -> Option<Destination<'a>> {
        if source_root.is_some() && !drag.inside {
            return None;
        }
        let hit = self.dock_pointer_target(point)?;
        let (root, group, id) = self.dock_target_location(hit)?;
        let config = self.dock_config(root)?;
        let cross = Some(root) != source_root;
        if !self.input_available(root) || !self.input_available(group) {
            return None;
        }
        let route = if cross {
            Route::transfer(source, config)?
        } else {
            Route::Same(source.listener.as_ref()?)
        };
        let n = &self.nodes[&group];
        let pane = n.bounds;
        let visible = pane
            .intersection(n.clip_bounds)
            .intersection(self.nodes[&root].bounds)
            .intersection(self.nodes[&root].clip_bounds);
        if !visible.contains(point) {
            return None;
        }
        let headers = *n.children.first()?;
        let list = &self.nodes[&headers];
        let entries = &list.children;
        let source_index = entries
            .iter()
            .position(|child| self.nodes[child].element.key.as_ref() == Some(&drag.panel));
        let make = |target, bounds: Bounds, insertion| {
            let query = DockDropQuery {
                source: drag.group,
                panel: drag.panel.clone(),
                source_surface: source.surface,
                target_surface: config.surface,
                target,
            };
            if source.drop_policy.as_ref().is_some_and(|p| !p(&query))
                || (cross && config.drop_policy.as_ref().is_some_and(|p| !p(&query)))
            {
                return None;
            }
            let bounds = bounds.intersection(visible);
            (bounds.width > 0. && bounds.height > 0.).then_some(Destination {
                root,
                preview: DockDropPreview {
                    target,
                    bounds,
                    insertion,
                },
                route,
            })
        };
        if list.bounds.contains(point) && list.clip_bounds.contains(point) {
            let slot = entries
                .iter()
                .position(|child| {
                    let b = self.nodes[child].bounds;
                    point[0] < b.x + b.width * 0.5
                })
                .unwrap_or(entries.len());
            let index = slot
                - usize::from(!cross && id == drag.group && source_index.is_some_and(|i| i < slot));
            if !cross && id == drag.group && source_index == Some(index) {
                return None;
            }
            let x = entries
                .get(slot)
                .map(|child| self.nodes[child].bounds.x)
                .or_else(|| {
                    entries.last().map(|child| {
                        let b = self.nodes[child].bounds;
                        b.x + b.width
                    })
                })
                .unwrap_or(list.content_bounds.x);
            return make(
                DockDropTarget::Tab { group: id, index },
                Bounds {
                    x: x - 1.5,
                    y: list.content_bounds.y,
                    width: 3.,
                    height: list.content_bounds.height,
                }
                .intersection(list.clip_bounds),
                true,
            );
        }
        let body = self.nodes[n.children.get(1)?].bounds.intersection(visible);
        if !body.contains(point) || body.width <= 0. || body.height <= 0. {
            return None;
        }
        let distances = [
            (point[0] - body.x) / body.width,
            (body.x + body.width - point[0]) / body.width,
            (point[1] - body.y) / body.height,
            (body.y + body.height - point[1]) / body.height,
        ];
        let side = distances
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(b.1))
            .and_then(|(index, d)| {
                (*d <= 0.25).then_some(
                    [
                        DockSide::Left,
                        DockSide::Right,
                        DockSide::Top,
                        DockSide::Bottom,
                    ][index],
                )
            });
        if let Some(side) = side {
            if !cross && id == drag.group && entries.len() < 2 {
                return None;
            }
            let horizontal = matches!(side, DockSide::Left | DockSide::Right);
            let axis = usize::from(!horizontal);
            let extent = if horizontal { pane.width } else { pane.height };
            let half = (extent - config.divider_size) * 0.5;
            if half < config.min_pane_size[axis] {
                return None;
            }
            let mut preview = pane;
            if horizontal {
                preview.width = half;
                if side == DockSide::Right {
                    preview.x = pane.x + pane.width - half;
                }
            } else {
                preview.height = half;
                if side == DockSide::Bottom {
                    preview.y = pane.y + pane.height - half;
                }
            }
            return make(
                DockDropTarget::Split {
                    group: id,
                    side,
                    position: SplitPosition::Fraction(0.5),
                },
                preview,
                false,
            );
        }
        if !cross && id == drag.group {
            return None;
        }
        make(
            DockDropTarget::Tab {
                group: id,
                index: entries.len(),
            },
            body,
            false,
        )
    }
    // A rejected drop is never a request to create a window. Require a release
    // outside every visible dock root, with no overlay or blocking hit ancestor.
    fn dock_detach_allowed(&self, point: [f32; 2]) -> bool {
        if self.order.iter().any(|id| {
            self.dock_config(*id).is_some()
                && self.nodes[id].visible
                && self.nodes[id]
                    .bounds
                    .intersection(self.nodes[id].clip_bounds)
                    .contains(point)
        }) {
            return false;
        }
        let mut current = self.pointer_target(point);
        while let Some(id) = current {
            let node = &self.nodes[&id];
            if self.is_overlay(id)
                || node.element.pointer_events == crate::PointerEvents::Block
                || !self.input_available(id)
            {
                return false;
            }
            current = node.parent;
        }
        true
    }
    pub(super) fn refresh_dock_drag(&mut self) {
        let Some(drag) = self.dock_drag.as_ref() else {
            return;
        };
        let valid = self.captured_pointer() == Some(drag.header)
            && self.dock_source(drag.header).is_some_and(|source| {
                source.root == drag.root
                    && source.group == drag.group
                    && source.panel == drag.panel
                    && source.config.surface == drag.surface
                    && source.config.transfer_scope == drag.scope
            });
        if !valid {
            self.cancel_capture(PointerCancelReason::TargetUnavailable);
            self.end_dock_drag();
            return;
        }
        let preview = drag
            .active
            .then(|| self.dock_destination(drag))
            .flatten()
            .map(|d| d.preview);
        let scroll = (drag.active && drag.inside)
            .then(|| self.edge_velocity(self.input.position, |id| self.dock_scrolls(drag, id)))
            .flatten();
        self.active_dock_drag().preview = preview;
        self.set_edge_scroll(scroll);
    }
    /// The drag in progress, for callers that have just checked that there is one.
    fn active_dock_drag(&mut self) -> &mut Drag {
        self.dock_drag
            .as_deref_mut()
            .expect("a dock drag is in progress")
    }
    /// Ends the gesture and the scrolling it caused.
    pub(super) fn end_dock_drag(&mut self) -> Option<Box<Drag>> {
        let drag = self.dock_drag.take()?;
        self.set_edge_scroll(None);
        Some(drag)
    }
    /// Whether `drag` scrolls `id` near its edge: the viewport or a header strip of a
    /// dock it can drop into. Panel content stays still.
    fn dock_scrolls(&self, drag: &Drag, id: ElementId) -> bool {
        let strip = matches!(
            self.tab_properties(id),
            Some(crate::tabs::Properties::List { .. })
        );
        let Some(parent) = self.nodes[&id].parent else {
            return false;
        };
        let root = match self.dock_metadata(parent) {
            Some(Metadata::Root(_)) => parent,
            Some(Metadata::Group(_)) if strip => match self.dock_location(parent) {
                Some((root, ..)) => root,
                None => return false,
            },
            _ => return false,
        };
        root == drag.root
            || drag.scope.is_some()
                && self
                    .dock_config(root)
                    .is_some_and(|p| p.transfer_scope == drag.scope)
    }
    pub(super) fn dock_pointer(
        &mut self,
        runtime: &mut Runtime,
        target: Option<ElementId>,
        kind: usize,
        button: Option<PointerButton>,
        prevented: bool,
    ) -> Result<InputResult, UiError> {
        if prevented {
            let changed = self.dock_drag.is_some();
            if changed {
                self.cancel_capture(PointerCancelReason::TargetUnavailable);
            }
            return Ok(InputResult {
                changed,
                default_prevented: false,
            });
        }
        if kind == 0
            && button == Some(PointerButton::Primary)
            && self.dock_drag.is_none()
            && self.input.capture.is_none()
            && let Some(header) = target
            && self.begin_dock_drag(header)
        {
            return Ok(InputResult {
                changed: true,
                default_prevented: false,
            });
        }
        let Some(drag) = self.dock_drag.as_mut() else {
            return Ok(InputResult::default());
        };
        if kind == 2 {
            drag.inside = true;
        }
        self.refresh_dock_drag();
        let Some(drag) = self.dock_drag.as_ref() else {
            return Ok(InputResult {
                changed: true,
                default_prevented: false,
            });
        };
        let active = drag.active;
        if kind == 1 {
            let active = self.move_dock_drag();
            return Ok(InputResult {
                changed: active,
                default_prevented: active,
            });
        }
        if kind == 2 && button == Some(PointerButton::Primary) {
            self.release_dock_drag(runtime)?;
            return Ok(InputResult {
                changed: true,
                default_prevented: active,
            });
        }
        Ok(InputResult {
            changed: false,
            default_prevented: active,
        })
    }
    /// Captures the pointer for a header that can be dragged. Returns whether it can.
    fn begin_dock_drag(&mut self, header: ElementId) -> bool {
        let Some(source) = self.dock_source(header) else {
            return false;
        };
        let drag = Drag {
            root: source.root,
            header,
            group: source.group,
            panel: source.panel,
            surface: source.config.surface,
            scope: source.config.transfer_scope.clone(),
            press: self.input.position,
            active: false,
            external_release: false,
            inside: true,
            preview: None,
        };
        let node = &self.nodes[&header];
        self.input.capture = Some(input_dispatch::Capture {
            id: header,
            button: PointerButton::Primary,
            position: self.input.position,
            bounds: node.bounds,
            parent: node.parent.map(|id| self.nodes[&id].content_bounds),
            range: None,
            restore: None,
            axis: None,
        });
        self.dock_drag = Some(Box::new(drag));
        true
    }
    /// Follows the pointer with a refreshed drag. Returns whether it has crossed the
    /// movement threshold.
    fn move_dock_drag(&mut self) -> bool {
        let position = self.input.position;
        let drag = self.active_dock_drag();
        let (root, press) = (drag.root, drag.press);
        let mut active = drag.active;
        drag.inside = true;
        if !active {
            let threshold = self.dragged_dock(root).drag_threshold;
            active = (position[0] - press[0]).hypot(position[1] - press[1]) >= threshold;
            self.active_dock_drag().active = active;
        }
        if active {
            self.pressed = None;
        }
        self.refresh_dock_drag();
        active
    }
    /// Settings of the dock that a drag comes from. Refreshing the drag ends it when
    /// that dock is gone.
    fn dragged_dock(&self, root: ElementId) -> &Properties {
        self.dock_config(root)
            .expect("a refreshed drag has its source dock")
    }
    /// Ends a refreshed drag and proposes what the release means: a drop here, a drop
    /// that the host completes elsewhere, or a detached panel.
    fn release_dock_drag(&mut self, runtime: &mut Runtime) -> Result<(), UiError> {
        let drag = self.end_dock_drag().expect("a dock drag is in progress");
        // Normal release ends our capture before any application callback,
        // including callbacks that return an access error.
        self.input.capture = None;
        if !drag.active {
            return Ok(());
        }
        self.pressed = None;
        let config = self.dragged_dock(drag.root);
        if drag.external_release {
            let session = DockDragSession::new(*drag, config, true)
                .expect("a changed surface or transfer scope ends the drag");
            self.dock_release = Some(Box::new(session));
            return Ok(());
        }
        // Hit-test again at release; motion can be coalesced by the platform.
        if let Some(destination) = self.dock_destination(&drag) {
            let root = destination.root;
            if destination.dispatch(runtime, &drag)? != Dispatch::TargetGone {
                self.focus_dropped_panel(root, drag.panel);
            }
        } else if self.dock_detach_allowed(self.input.position)
            && let (Some(surface), Some(listener)) = (config.surface, &config.detach)
        {
            let event = DockDetachEvent {
                source_surface: surface,
                source_group: drag.group,
                panel: drag.panel,
                position: self.input.position,
            };
            runtime.update(|cx| listener.dispatch(&event, cx))?;
        }
        Ok(())
    }
    /// Moves focus to a dropped panel's header once the view shows it in `root`.
    fn focus_dropped_panel(&mut self, root: ElementId, panel: Key) {
        self.focus_state
            .get_or_insert_with(Default::default)
            .drop_focus = Some(Box::new((root, panel)));
    }
    pub(crate) fn dock_preview_paint(&self) -> Option<(DockDropPreview, Bounds, Color)> {
        #[cfg(all(feature = "native-docking", not(target_arch = "wasm32")))]
        let external = self.dock_external_preview.as_deref();
        #[cfg(all(feature = "native-docking", not(target_arch = "wasm32")))]
        if self.dock_native_outside && external.is_none() {
            return None;
        }
        #[cfg(not(all(feature = "native-docking", not(target_arch = "wasm32"))))]
        let external: Option<&(DockDragSession, [f32; 2])> = None;
        let (preview, point, source) = if let Some((session, point)) = external {
            (
                self.external_dock_preview(session, *point)?,
                *point,
                &session.source,
            )
        } else {
            (
                self.dock_drag()?.preview?,
                self.input.position,
                self.dock_config(self.dock_drag.as_ref()?.root)?,
            )
        };
        if !source.show_preview {
            return None;
        }
        let root = self
            .dock_pointer_target(point)
            .and_then(|hit| self.dock_target_location(hit))?
            .0;
        if !self.dock_config(root)?.show_preview {
            return None;
        }
        let n = &self.nodes[&root];
        let mut color = n.resolved_theme.color(ThemeColor::Focus);
        let mut current = Some(root);
        while let Some(id) = current {
            let n = &self.nodes[&id];
            color[3] *= n.element.opacity;
            current = n.parent;
        }
        Some((preview, n.bounds.intersection(n.clip_bounds), color))
    }
    pub(super) fn restore_dock_drop_focus(&mut self) {
        let Some(pending) = self.focus_state.as_mut().and_then(|s| s.drop_focus.take()) else {
            return;
        };
        let (root, panel) = *pending;
        let header = self.order.iter().copied().find(|id| {
            let is_panel = matches!(
                self.tab_properties(*id),
                Some(crate::tabs::Properties::Header { key, .. }) if key == &panel
            );
            if !is_panel || !self.enabled(*id) {
                return false;
            }
            self.dock_location(*id).is_some_and(|(current, group, _)| {
                current == root
                    && matches!(
                        self.tab_properties(group),
                        Some(crate::tabs::Properties::Root { selected, .. })
                            if selected.as_ref() == Some(&panel)
                    )
            })
        });
        if let Some(header) = header {
            self.change_focus(Some(header));
            self.reveal(header);
        }
    }
}
