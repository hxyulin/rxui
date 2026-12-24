use super::*;
use crate::{
    AnchorBounds, AnchorHandle, DismissEvent, DismissReason, OverlayAnchor, PopoverPlacement,
    overlay::Properties,
};
#[derive(Default)]
pub(super) struct State {
    nodes: IdSet<ElementId>,
    pub roots: Vec<ElementId>,
    opened: Vec<Opened>,
    unavailable: IdSet<ElementId>,
    pub before_focus: Option<ElementId>,
}
struct Opened {
    id: ElementId,
    previous: Option<ElementId>,
    had_focus: bool,
}
impl State {
    /// Drops a removed node, so a preparation that fails before overlays are collected
    /// again leaves no root pointing at a missing node.
    pub(super) fn forget(&mut self, id: ElementId) {
        if self.nodes.remove(&id) {
            self.roots.retain(|root| *root != id);
            self.unavailable.remove(&id);
        }
    }
}
impl Ui {
    pub(super) fn snapshot_overlay_focus(&mut self) {
        let Some(state) = &mut self.overlays else {
            return;
        };
        for open in &mut state.opened {
            open.had_focus = self.focused.is_some_and(|focus| {
                let mut current = Some(focus);
                while let Some(id) = current {
                    if id == open.id {
                        return true;
                    }
                    current = self.nodes.get(&id).and_then(|n| n.parent);
                }
                false
            });
        }
    }
    pub(super) fn register_overlay_node(&mut self, id: ElementId) {
        if self.nodes[&id]
            .element
            .input
            .as_ref()
            .is_some_and(|p| p.overlay.is_some() || p.anchor.is_some())
        {
            self.overlays
                .get_or_insert_with(Default::default)
                .nodes
                .insert(id);
        }
    }
    pub(super) fn overlay_pending(&self) -> bool {
        self.overlays.as_ref().is_some_and(|s| {
            s.roots.iter().any(|id| {
                self.nodes.get(id).is_some_and(|n| !n.visible)
                    && !s.unavailable.contains(id)
                    && self
                        .overlay_properties(*id)
                        .and_then(|p| p.anchor.as_ref()?.handle())
                        .is_some()
            })
        })
    }
    fn overlay_properties(&self, id: ElementId) -> Option<&Properties> {
        self.nodes
            .get(&id)?
            .element
            .input
            .as_ref()?
            .overlay
            .as_deref()
    }
    pub(crate) fn is_overlay(&self, id: ElementId) -> bool {
        self.overlay_properties(id).is_some()
    }
    pub(super) fn in_modal_layer(&self, mut id: ElementId) -> bool {
        loop {
            if self.overlay_properties(id).is_some_and(|p| p.modal) {
                return true;
            }
            let Some(parent) = self.nodes[&id].parent else {
                return false;
            };
            id = parent;
        }
    }
    pub(super) fn active_modal(&self) -> Option<ElementId> {
        self.overlays
            .as_ref()?
            .roots
            .iter()
            .rev()
            .copied()
            .find(|id| {
                self.nodes.get(id).is_some_and(|n| n.visible && !n.inert)
                    && self.overlay_properties(*id).is_some_and(|p| p.modal)
            })
    }
    pub(super) fn modal_allows(&self, id: ElementId) -> bool {
        self.active_modal()
            .is_none_or(|modal| self.within(id, modal))
    }
    pub(super) fn overlay_semantic_allows(&self, id: ElementId) -> bool {
        self.active_modal()
            .is_none_or(|modal| self.within(id, modal) || self.within(modal, id))
    }
    fn anchor_node(&self, handle: &crate::AnchorHandle) -> Option<ElementId> {
        self.order.iter().copied().find(|id| {
            self.nodes[id]
                .element
                .input
                .as_ref()
                .and_then(|p| p.anchor.as_ref())
                .is_some_and(|h| h.id() == handle.id())
        })
    }
    pub(crate) fn anchor_nodes(
        &self,
    ) -> impl Iterator<Item = (usize, (AnchorHandle, Option<AnchorBounds>))> {
        let nodes = self.overlays.iter().flat_map(|s| &s.nodes);
        nodes.filter_map(|id| {
            let node = self.nodes.get(id)?;
            let handle = node.element.input.as_ref()?.anchor.clone()?;
            let bounds = Self::unclipped(node).map(|visible| AnchorBounds {
                full: node.bounds,
                visible,
            });
            Some((handle.id(), (handle, bounds)))
        })
    }
    /// The part of a node that shows, if any.
    fn unclipped(node: &super::Node) -> Option<Bounds> {
        let clipped = node.bounds.intersection(node.clip_bounds);
        (node.visible && !node.inert && clipped.width > 0. && clipped.height > 0.)
            .then_some(clipped)
    }
    /// Visible anchor border bounds in this prepared Ui only. A completely clipped,
    /// hidden, inert, missing or foreign-window anchor has no current geometry.
    pub fn anchor_bounds(&self, handle: &crate::AnchorHandle) -> Option<Bounds> {
        self.is_prepared()
            .then(|| self.anchor_geometry(handle))
            .flatten()
    }
    fn anchor_geometry(&self, handle: &crate::AnchorHandle) -> Option<Bounds> {
        let node = &self.nodes[&self.anchor_node(handle)?];
        Self::unclipped(node).map(|_| node.bounds)
    }
    /// Window bounds an overlay is placed against, unless they are unavailable.
    pub(super) fn anchor_rect(&self, anchor: &OverlayAnchor) -> Option<Bounds> {
        match anchor {
            OverlayAnchor::Point(p) => Some(Bounds {
                x: p[0],
                y: p[1],
                width: 0.,
                height: 0.,
            }),
            OverlayAnchor::Element(handle) => self.anchor_geometry(handle),
            OverlayAnchor::Area(handle, area) => {
                let element = self.anchor_geometry(handle)?;
                let clip = self.nodes[&self.anchor_node(handle)?].clip_bounds;
                let area = Bounds {
                    x: element.x + area.x,
                    y: element.y + area.y,
                    ..*area
                };
                // An empty area, such as a caret or a chart point, can still be visible.
                let visible = area.x <= clip.x + clip.width
                    && area.x + area.width >= clip.x
                    && area.y <= clip.y + clip.height
                    && area.y + area.height >= clip.y;
                visible.then_some(area)
            }
        }
    }
    pub(super) fn collect_overlays(
        &mut self,
        before_focus: Option<ElementId>,
        viewport: [f32; 2],
    ) -> Result<(), UiError> {
        let Some(state) = &mut self.overlays else {
            return Ok(());
        };
        state.nodes.retain(|id| {
            self.nodes.get(id).is_some_and(|n| {
                n.element
                    .input
                    .as_ref()
                    .is_some_and(|p| p.overlay.is_some() || p.anchor.is_some())
            })
        });
        let mut anchors = IdSet::default();
        let mut roots = Vec::new();
        for id in &self.order {
            if !self.overlays.as_ref().unwrap().nodes.contains(id) {
                continue;
            }
            if let Some(handle) = self.nodes[id]
                .element
                .input
                .as_ref()
                .and_then(|p| p.anchor.as_ref())
                && !anchors.insert(handle.id())
            {
                return Err(UiError::DuplicateAnchorHandle);
            }
            if self.is_overlay(*id) {
                roots.push(*id);
            }
        }
        if roots.is_empty() && self.overlays.is_none() {
            return Ok(());
        }
        let state = self.overlays.get_or_insert_with(Default::default);
        state.before_focus = before_focus;
        state.roots = roots;
        for root in state.roots.clone() {
            let margin = self.overlay_properties(root).unwrap().margin;
            let surface = self.nodes[&root].children[0];
            let mut style = self.nodes[&surface].element.style.clone();
            style.max_size = Size {
                width: length((viewport[0] - 2. * margin).max(0.)),
                height: length((viewport[1] - 2. * margin).max(0.)),
            };
            style.align_self = Some(AlignSelf::START);
            style.justify_self = Some(AlignSelf::START);
            if self.taffy.style(self.nodes[&surface].layout) != &style {
                self.taffy.set_style(self.nodes[&surface].layout, style);
            }
        }
        Ok(())
    }
    pub(super) fn refresh_overlay_bounds(&mut self, viewport: [f32; 2]) -> Result<(), UiError> {
        let roots = self
            .overlays
            .as_ref()
            .map(|s| s.roots.clone())
            .unwrap_or_default();
        // Distance already taken from each corner by later corner overlays.
        let mut stacked = [0f32; 4];
        let mut offsets = IdMap::default();
        for &root in roots.iter().rev() {
            let Some(corner) = self.overlay_properties(root).unwrap().corner else {
                continue;
            };
            offsets.insert(root, stacked[corner as usize]);
            let surface = self.nodes[&root].children[0];
            let height = self.taffy.layout(self.nodes[&surface].layout).size.height;
            let gap = self.overlay_properties(root).unwrap().gap;
            stacked[corner as usize] += height + gap;
        }
        for root in roots {
            let offset = offsets.get(&root).copied().unwrap_or_default();
            self.place_overlay(root, viewport, offset)?;
        }
        Ok(())
    }
    /// Moves drag previews to the pointer. Returns whether there are any.
    pub(super) fn place_drag_previews(&mut self) -> Result<bool, UiError> {
        let Some(viewport) = self.viewport else {
            return Ok(false);
        };
        let mut placed = false;
        for index in 0..self.overlays.as_ref().map_or(0, |s| s.roots.len()) {
            let root = self.overlays.as_ref().unwrap().roots[index];
            if self.overlay_properties(root).is_some_and(|p| p.follow_drag) {
                self.place_overlay(root, viewport, 0.)?;
                placed = true;
            }
        }
        Ok(placed)
    }
    fn place_overlay(
        &mut self,
        root: ElementId,
        viewport: [f32; 2],
        corner_offset: f32,
    ) -> Result<(), UiError> {
        let clip = Bounds {
            x: 0.,
            y: 0.,
            width: viewport[0],
            height: viewport[1],
        };
        let props = self.overlay_properties(root).unwrap().clone();
        let mut visible = self.nodes[&root]
            .parent
            .is_none_or(|p| self.nodes[&p].visible && !self.nodes[&p].inert);
        let anchor = match &props.anchor {
            _ if props.follow_drag => {
                let pointer = self.drag_position();
                visible &= pointer.is_some();
                pointer.map(|[x, y]| Bounds {
                    x: x + 12.,
                    y,
                    width: 0.,
                    height: 0.,
                })
            }
            None => None,
            Some(anchor) => {
                if anchor
                    .handle()
                    .and_then(|h| self.anchor_node(h))
                    .is_some_and(|id| self.within(id, root))
                {
                    return Err(UiError::InvalidOverlay);
                }
                let bounds = self.anchor_rect(anchor);
                visible &= bounds.is_some();
                bounds
            }
        };
        self.update_bounds(root, [0., 0.], visible, clip)?;
        let surface = self.nodes[&root].children[0];
        let size = self.nodes[&surface].bounds;
        let position = match props.corner {
            Some(corner) => corner_place(
                corner,
                corner_offset,
                [size.width, size.height],
                viewport,
                props.margin,
            ),
            None => place(anchor, [size.width, size.height], viewport, &props),
        };
        let layout = self.taffy.layout(self.nodes[&surface].layout);
        self.update_bounds(
            surface,
            [
                position[0] - layout.location.x,
                position[1] - layout.location.y,
            ],
            visible,
            clip,
        )?;
        // Moving the surface marked the root again, although both are placed now.
        self.taffy.set_placed(self.nodes[&root].layout);
        if let Some(placed) = &props.placed {
            placed.set(self.nodes[&surface].bounds);
        }
        if let Some((anchor, bounds)) = &props.through {
            bounds.set(self.anchor_geometry(anchor).unwrap_or_default());
        }
        Ok(())
    }
    pub(super) fn dismiss_unavailable_overlays(
        &mut self,
        runtime: &mut Runtime,
    ) -> Result<(), UiError> {
        let Some(state) = &mut self.overlays else {
            return Ok(());
        };
        state
            .unavailable
            .retain(|id| state.roots.contains(id) && !self.nodes[id].visible);
        let mut notify = Vec::new();
        for id in &state.roots {
            let node = &self.nodes[id];
            if !node.visible
                && node
                    .element
                    .input
                    .as_ref()
                    .and_then(|p| p.overlay.as_ref()?.anchor.as_ref()?.handle())
                    .is_some()
                && state.unavailable.insert(*id)
            {
                notify.push(*id);
            }
        }
        for id in notify {
            self.dismiss_overlay(runtime, id, DismissReason::AnchorUnavailable)?;
        }
        Ok(())
    }
    /// The focus the overlay containing `id` took over when it opened.
    pub(super) fn overlay_opener(&self, mut id: ElementId) -> Option<ElementId> {
        while !self.is_overlay(id) {
            id = self.nodes[&id].parent?;
        }
        let opened = &self.overlays.as_ref()?.opened;
        opened.iter().find(|o| o.id == id)?.previous
    }
    pub(super) fn sync_overlay_focus(&mut self) {
        let Some(mut state) = self.overlays.take() else {
            return;
        };
        let active: Vec<_> = state
            .roots
            .iter()
            .copied()
            .filter(|id| self.nodes[id].visible && !self.nodes[id].inert)
            .collect();
        // Put state back while resolving eligibility, so active modal confinement applies.
        let mut opened = std::mem::take(&mut state.opened);
        let mut fallback = state.before_focus;
        self.overlays = Some(state);
        for i in (0..opened.len()).rev() {
            if !active.contains(&opened[i].id) {
                let old = opened.remove(i);
                if old.had_focus || self.focused.is_none() {
                    fallback = (old.previous)
                        .map(|id| self.toolbar_stand_in(id).unwrap_or(id))
                        .filter(|id| self.enabled_unconfined(*id));
                    self.change_focus(fallback.filter(|id| self.enabled(*id)));
                }
            }
        }
        for id in active {
            if opened.iter().any(|o| o.id == id) {
                continue;
            }
            let previous = self
                .focused
                .or(fallback)
                .filter(|focus| self.enabled_unconfined(*focus) && !self.within(*focus, id))
                .or_else(|| {
                    self.overlay_properties(id)
                        .and_then(|p| p.anchor.as_ref()?.handle())
                        .and_then(|handle| self.anchor_node(handle))
                        .filter(|anchor| self.enabled_unconfined(*anchor))
                });
            opened.push(Opened {
                id,
                previous,
                had_focus: false,
            });
            let props = self.overlay_properties(id).unwrap();
            if self.modal_allows(id) && (props.autofocus || props.modal) {
                self.change_focus(self.group_target(self.nodes[&id].children[0], false, false));
            }
        }
        if let Some(modal) = self.active_modal()
            && self.focused.is_none_or(|id| !self.within(id, modal))
        {
            self.change_focus(self.group_target(self.nodes[&modal].children[0], false, false));
        }
        self.overlays.as_mut().unwrap().opened = opened;
    }
    fn top_overlay(&self, pointer: bool) -> Option<ElementId> {
        self.overlays
            .as_ref()?
            .roots
            .iter()
            .rev()
            .copied()
            .find(|id| {
                self.nodes[id].visible
                    && !self.nodes[id].inert
                    && self.overlay_properties(*id).is_some_and(|p| {
                        p.corner.is_none() && !p.follow_drag && !(pointer && p.passive)
                    })
                    && self.modal_allows(*id)
                    && (!pointer || self.pointer_allowed(*id))
            })
    }
    fn dismiss_overlay(
        &self,
        runtime: &mut Runtime,
        id: ElementId,
        reason: DismissReason,
    ) -> Result<bool, UiError> {
        let Some(listener) = self.overlay_properties(id).and_then(|p| p.dismiss.as_ref()) else {
            return Ok(false);
        };
        Ok(
            runtime.update(|cx| listener.dispatch(&DismissEvent { reason }, cx))?
                == Dispatch::Handled,
        )
    }
    pub(super) fn overlay_pointer(
        &mut self,
        runtime: &mut Runtime,
        kind: usize,
        prevented: bool,
    ) -> Result<crate::InputResult, UiError> {
        if kind != 0 || prevented {
            return Ok(Default::default());
        }
        let Some(root) = self.top_overlay(true) else {
            return Ok(Default::default());
        };
        let surface = self.nodes[&root].children[0];
        // A card or submenu opened from this overlay may extend past its surface.
        let nested = self
            .pointer_target(self.input.position)
            .is_some_and(|hit| hit != root && self.within(hit, root));
        if !nested && !self.nodes[&surface].bounds.contains(self.input.position) {
            self.cancel_capture(crate::PointerCancelReason::Host);
            self.pressed = None;
            return Ok(crate::InputResult {
                changed: self.dismiss_overlay(runtime, root, DismissReason::OutsidePointer)?,
                default_prevented: true,
            });
        }
        Ok(Default::default())
    }
    pub(super) fn overlay_key(
        &mut self,
        runtime: &mut Runtime,
        event: &crate::KeyEvent,
    ) -> Result<crate::InputResult, UiError> {
        if event.key == crate::KeyboardKey::Escape
            && self.captured_pointer().is_none()
            && let Some(root) = self.top_overlay(false)
        {
            return Ok(crate::InputResult {
                changed: self.dismiss_overlay(runtime, root, DismissReason::Escape)?,
                default_prevented: true,
            });
        }
        Ok(Default::default())
    }
}
/// Position of a corner overlay `offset` units from its corner, kept inside the
/// viewport margin.
fn corner_place(
    corner: crate::ToastPosition,
    offset: f32,
    size: [f32; 2],
    viewport: [f32; 2],
    margin: f32,
) -> [f32; 2] {
    use crate::ToastPosition::*;
    let margin = [margin.min(viewport[0] * 0.5), margin.min(viewport[1] * 0.5)];
    let x = match corner {
        TopStart | BottomStart => margin[0],
        TopEnd | BottomEnd => viewport[0] - margin[0] - size[0],
    };
    let y = match corner {
        TopStart | TopEnd => margin[1] + offset,
        BottomStart | BottomEnd => viewport[1] - margin[1] - size[1] - offset,
    };
    [x.max(margin[0]), y]
}
fn place(anchor: Option<Bounds>, size: [f32; 2], viewport: [f32; 2], p: &Properties) -> [f32; 2] {
    let margin = [
        p.margin.min(viewport[0] * 0.5),
        p.margin.min(viewport[1] * 0.5),
    ];
    let mut point = [(viewport[0] - size[0]) * 0.5, (viewport[1] - size[1]) * 0.5];
    if let Some(a) = anchor {
        let (axis, forward) = match p.placement {
            PopoverPlacement::BottomStart | PopoverPlacement::BottomEnd => (1, true),
            PopoverPlacement::TopStart | PopoverPlacement::TopEnd => (1, false),
            PopoverPlacement::RightStart => (0, true),
            PopoverPlacement::LeftStart => (0, false),
        };
        point = [a.x, a.y];
        if matches!(
            p.placement,
            PopoverPlacement::BottomEnd | PopoverPlacement::TopEnd
        ) {
            point[0] = a.x + a.width - size[0];
        }
        let start = [a.x, a.y][axis];
        let end = start + [a.width, a.height][axis];
        let ahead = end + p.gap;
        let behind = start - p.gap - size[axis];
        let fits = |x: f32| x >= margin[axis] && x + size[axis] <= viewport[axis] - margin[axis];
        let preferred = if forward { ahead } else { behind };
        let opposite = if forward { behind } else { ahead };
        point[axis] = if !fits(preferred) && fits(opposite) {
            opposite
        } else {
            preferred
        };
    }
    for axis in 0..2 {
        point[axis] = point[axis].clamp(
            margin[axis],
            (viewport[axis] - margin[axis] - size[axis]).max(margin[axis]),
        );
    }
    point
}
