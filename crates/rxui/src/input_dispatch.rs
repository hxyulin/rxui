use super::*;
use crate::input::{
    Cursor, EventPhase, HoverEvent, InputResult, KeyEvent, KeyInput, KeyboardKey, Modifiers,
    PinchInput, PinchPhase, PointerButton, PointerButtons, PointerCancelReason, PointerInput,
    Requests, WheelInput, WheelSource,
};
use std::cell::Cell;

#[derive(Clone, Copy)]
pub(super) struct Capture {
    pub id: ElementId,
    pub button: PointerButton,
    pub position: [f32; 2],
    pub bounds: Bounds,
    pub parent: Option<Bounds>,
    pub range: Option<[f32; 2]>,
    pub restore: Option<crate::SplitPosition>,
    pub axis: Option<crate::Axis>,
}
#[derive(Default)]
pub(super) struct State {
    pub capture: Option<Capture>,
    pub position: [f32; 2],
    pub buttons: PointerButtons,
    pub modifiers: Modifiers,
    pub prevented: bool,
    pub click_count: u8,
    /// Element under the last primary press, which a click sequence stays on.
    click_target: Option<ElementId>,
    /// Element that took the last primary press, until the update that follows it. If
    /// that makes it the active descendant, it stays where it was pressed.
    pub pressed_target: Option<ElementId>,
    /// Alt is held and nothing else happened since, so its release is a tap.
    pub alt_tap: bool,
    /// Elements with hover listeners whose subtree holds the hit target, outermost first.
    hover: Vec<(ElementId, crate::Listener<HoverEvent>)>,
    pending_hover: Vec<(crate::Listener<HoverEvent>, HoverEvent)>,
    route: Vec<ElementId>,
    pending: Vec<(crate::Listener<PointerInput>, PointerInput)>,
    pending_scroll: Option<(ElementId, [f32; 2])>,
    pending_resize: Vec<(crate::Listener<crate::ResizeEvent>, crate::ResizeEvent)>,
    /// The drag of a dock divider; its capture is `capture`.
    pub resize: Option<Box<super::dock_resize::Resize>>,
    pub drag: super::drag_dispatch::State,
    pub keys: super::command_dispatch::KeyState,
}
impl State {
    pub(super) fn pending(&self) -> bool {
        !self.pending.is_empty()
            || !self.pending_hover.is_empty()
            || self.pending_scroll.is_some()
            || !self.pending_resize.is_empty()
            || self.drag.pending()
            || self.keys.pending()
    }
}
impl PointerEvent {
    pub(super) fn parts(self) -> (usize, Option<[f32; 2]>, Option<PointerButton>, Modifiers) {
        match self {
            Self::Moved(p) => (1, Some(p), None, Modifiers::default()),
            Self::Pressed(p) => (
                0,
                Some(p),
                Some(PointerButton::Primary),
                Modifiers::default(),
            ),
            Self::Released(p) => (
                2,
                Some(p),
                Some(PointerButton::Primary),
                Modifiers::default(),
            ),
            Self::Motion {
                position,
                modifiers,
            } => (1, Some(position), None, modifiers),
            Self::Down {
                position,
                button,
                modifiers,
            } => (0, Some(position), Some(button), modifiers),
            Self::Up {
                position,
                button,
                modifiers,
            }
            | Self::CancelledUp {
                position,
                button,
                modifiers,
            } => (2, Some(position), Some(button), modifiers),
            Self::Cancelled => (3, None, None, Modifiers::default()),
            Self::Left => (4, None, None, Modifiers::default()),
        }
    }
}
impl Ui {
    /// The element a host counts clicks on: whatever takes the press, focusable or not.
    #[cfg(any(feature = "native", all(feature = "web", target_arch = "wasm32")))]
    pub(crate) fn click_target(&self, point: [f32; 2]) -> Option<ElementId> {
        self.geometry_ready
            .then(|| self.pointer_target(point))
            .flatten()
    }
    pub(super) fn input_available(&self, id: ElementId) -> bool {
        if !self.modal_allows(id) {
            return false;
        }
        self.input_available_unconfined(id)
    }
    pub(super) fn input_available_unconfined(&self, id: ElementId) -> bool {
        let Some(node) = self.nodes.get(&id) else {
            return false;
        };
        if !node.visible
            || node.inert
            || self.range_unavailable(id)
            || matches!(
                node.element.kind,
                ElementKind::Button { disabled: true, .. }
                    | ElementKind::TextInput { disabled: true, .. }
            )
        {
            return false;
        }
        let mut current = Some(id);
        while let Some(id) = current {
            let n = &self.nodes[&id];
            if n.undisplayed() {
                return false;
            }
            current = n.parent;
        }
        true
    }
    fn input_parent_bounds(&self, id: ElementId) -> Option<Bounds> {
        self.nodes
            .get(&id)
            .and_then(|n| n.parent)
            .and_then(|p| self.nodes.get(&p))
            .map(|n| n.content_bounds)
    }
    fn input_payload(
        &self,
        target: ElementId,
        current: ElementId,
        hit: Option<ElementId>,
        phase: EventPhase,
        button: Option<PointerButton>,
        cancel: Option<PointerCancelReason>,
    ) -> PointerInput {
        let bounds = self.nodes[&current].bounds;
        let capture = self.input.capture;
        PointerInput {
            target,
            current_target: current,
            hit_target: hit,
            phase,
            position: self.input.position,
            local_position: [
                self.input.position[0] - bounds.x,
                self.input.position[1] - bounds.y,
            ],
            bounds,
            parent_bounds: self.input_parent_bounds(current),
            button,
            buttons: self.input.buttons,
            modifiers: self.input.modifiers,
            press_position: capture.map(|c| c.position),
            press_bounds: capture.map(|c| c.bounds),
            press_parent_bounds: capture.and_then(|c| c.parent),
            cancel_reason: cancel,
            click_count: self.input.click_count.max(1),
            requests: Cell::new(Requests::default()),
        }
    }
    fn input_path(&self, target: ElementId, path: &mut Vec<ElementId>) {
        path.clear();
        let mut current = Some(target);
        while let Some(id) = current {
            path.push(id);
            current = self.nodes.get(&id).and_then(|n| n.parent);
        }
    }
    pub(super) fn cancel_capture(&mut self, reason: PointerCancelReason) {
        self.cancel_drag();
        self.end_dock_drag();
        self.dock_release = None;
        let Some(capture) = self.input.capture else {
            return;
        };
        let mut path = std::mem::take(&mut self.input.route);
        self.input_path(capture.id, &mut path);
        for (current, capturing) in path
            .iter()
            .rev()
            .map(|id| (*id, true))
            .chain(path.iter().map(|id| (*id, false)))
        {
            if let Some(listener) = self
                .nodes
                .get(&current)
                .and_then(|n| n.element.input.as_ref())
                .and_then(|p| p.pointer[3 + 4 * usize::from(capturing)].clone())
            {
                let event = self.input_payload(
                    capture.id,
                    current,
                    None,
                    if current == capture.id {
                        EventPhase::Target
                    } else if capturing {
                        EventPhase::Capture
                    } else {
                        EventPhase::Bubble
                    },
                    None,
                    Some(reason),
                );
                self.input.pending.push((listener, event));
            }
        }
        if let Some(events) = self.cancel_dock_resize(reason == PointerCancelReason::Escape) {
            self.input.pending_resize = events;
        } else if let Some(values) = capture.range {
            if let Some((listener, mut event)) =
                self.resize_event(capture.id, values[0], crate::ResizePhase::Cancel)
            {
                if reason != PointerCancelReason::Escape {
                    event.first_size = self.range_info(capture.id).map_or(values[0], |r| r.value);
                    event.position =
                        if let ElementKind::Splitter(p) = &self.nodes[&capture.id].element.kind {
                            p.position
                        } else {
                            event.position
                        };
                } else if let Some(restore) = capture.restore {
                    event.position = restore;
                    let desired = match restore {
                        crate::SplitPosition::Fraction(v) => v * event.available,
                        crate::SplitPosition::Pixels(v) => v,
                    };
                    if let Some(info) = self.range_info(capture.id) {
                        event.first_size = desired.clamp(info.min, info.max);
                    }
                }
                self.input.pending_resize = vec![(listener, event)];
            } else if reason == PointerCancelReason::Escape
                && let Some(info) = self.range_info(capture.id)
                && let ElementKind::Scrollbar(p) = &self.nodes[&capture.id].element.kind
                && let Some(target) = p.handle.element_in(self.tree)
            {
                let mut offset = self.nodes[&target].scroll_offset;
                offset[info.axis.index()] = values[0];
                self.input.pending_scroll = Some((target, offset));
            }
        }
        self.input.capture = None;
        self.input.route = path;
        self.pressed = None;
    }
    /// Moves the hovered chain to the ancestors of `hit` that have hover listeners,
    /// delivering leaves innermost first, then enters outermost first.
    pub(super) fn update_hover(
        &mut self,
        runtime: &mut Runtime,
        hit: Option<ElementId>,
    ) -> Result<bool, UiError> {
        let mut next = Vec::new();
        let mut current = hit;
        while let Some(id) = current {
            let node = &self.nodes[&id];
            if let Some(listener) = node.element.input.as_ref().and_then(|p| p.hover.clone())
                && self.input_available(id)
            {
                next.push((id, listener));
            }
            current = node.parent;
        }
        next.reverse();
        let old = std::mem::take(&mut self.input.hover);
        let mut changed = false;
        for (id, listener) in old.iter().rev() {
            if !next.iter().any(|(n, _)| n == id) {
                let event = HoverEvent {
                    target: *id,
                    hovered: false,
                };
                changed |= runtime.update(|cx| listener.dispatch(&event, cx))? == Dispatch::Handled;
            }
        }
        for (id, listener) in &next {
            if !old.iter().any(|(n, _)| n == id) {
                let event = HoverEvent {
                    target: *id,
                    hovered: true,
                };
                changed |= runtime.update(|cx| listener.dispatch(&event, cx))? == Dispatch::Handled;
            }
        }
        self.input.hover = next;
        Ok(changed)
    }
    /// Queues leaves for hovered elements that were removed or stopped taking input,
    /// or for every hovered element when `all` is set.
    pub(super) fn prune_hover(&mut self, all: bool) {
        let hover = std::mem::take(&mut self.input.hover);
        for (id, listener) in hover {
            if !all && self.input_available(id) {
                self.input.hover.push((id, listener));
            } else {
                self.input.pending_hover.push((
                    listener,
                    HoverEvent {
                        target: id,
                        hovered: false,
                    },
                ));
            }
        }
    }
    /// Routes a wheel event from the element under the pointer to the root, then
    /// scrolls containers unless a listener prevented the default. The delta is
    /// precise motion, applied directly; see [`Self::wheel_with_source`].
    pub fn wheel(
        &mut self,
        runtime: &mut Runtime,
        position: [f32; 2],
        delta: [f32; 2],
        modifiers: Modifiers,
    ) -> Result<InputResult, UiError> {
        self.wheel_with_source(runtime, position, delta, modifiers, WheelSource::Precise)
    }
    /// Routes a wheel event as [`Self::wheel`] does. With [`WheelSource::Lines`],
    /// default scrolling animates containers whose behavior is
    /// [`crate::ScrollBehavior::Smooth`] toward their target plus the delta; the
    /// result reports a change so the host draws the frames that move them.
    pub fn wheel_with_source(
        &mut self,
        runtime: &mut Runtime,
        position: [f32; 2],
        delta: [f32; 2],
        modifiers: Modifiers,
        source: WheelSource,
    ) -> Result<InputResult, UiError> {
        #[cfg(feature = "devtools")]
        if let Some(result) = self.inspector_wheel(position, delta, source) {
            return result;
        }
        self.dock_release = None;
        if position.iter().chain(delta.iter()).any(|v| !v.is_finite()) {
            return Err(UiError::InvalidGeometry);
        }
        self.owner.dirty(runtime)?;
        let mut result = InputResult::default();
        if !self.geometry_ready {
            return Ok(result);
        }
        if let Some(target) = self.topmost_at(position) {
            let mut path = std::mem::take(&mut self.input.route);
            self.input_path(target, &mut path);
            let routed = (|| {
                for &id in &path {
                    if !self.input_available(id) {
                        continue;
                    }
                    let Some(listener) = self.nodes[&id]
                        .element
                        .input
                        .as_ref()
                        .and_then(|p| p.wheel.clone())
                    else {
                        continue;
                    };
                    let event = WheelInput {
                        target,
                        current_target: id,
                        phase: if id == target {
                            EventPhase::Target
                        } else {
                            EventPhase::Bubble
                        },
                        position,
                        delta,
                        source,
                        modifiers,
                        requests: Cell::new(Requests::default()),
                    };
                    result.changed |=
                        runtime.update(|cx| listener.dispatch(&event, cx))? == Dispatch::Handled;
                    let requests = event.requests.get();
                    result.default_prevented |= requests.prevent;
                    if requests.stop {
                        break;
                    }
                }
                Ok::<_, UiError>(())
            })();
            self.input.route = path;
            routed?;
        }
        let scrolled = !result.default_prevented
            && match source {
                WheelSource::Precise => self.scroll(position, delta)?,
                WheelSource::Lines => self.scroll_lines(position, delta)?,
            };
        if scrolled {
            result.changed = true;
            if self.drag_active() {
                self.hovered = None;
                result.changed |= self.drag_over(runtime)?;
            } else if self.active {
                let hit = self.pointer_target(position);
                result.changed |= self.update_hover(runtime, hit)?;
            }
        }
        Ok(result)
    }
    /// Routes a trackpad pinch from the element under the pointer to the root. `delta` is
    /// the relative change since the last event. Returns whether a listener ran; nothing
    /// happens otherwise.
    pub fn pinch(
        &mut self,
        runtime: &mut Runtime,
        position: [f32; 2],
        delta: f32,
        gesture: PinchPhase,
        modifiers: Modifiers,
    ) -> Result<bool, UiError> {
        #[cfg(feature = "devtools")]
        if self.inspector_covers(position) {
            return Ok(false);
        }
        if !position.iter().chain([&delta]).all(|v| v.is_finite()) {
            return Err(UiError::InvalidGeometry);
        }
        self.owner.dirty(runtime)?;
        if !self.geometry_ready {
            return Ok(false);
        }
        let Some(target) = self.topmost_at(position) else {
            return Ok(false);
        };
        let mut path = std::mem::take(&mut self.input.route);
        self.input_path(target, &mut path);
        let mut ran = false;
        let routed = (|| {
            for &id in &path {
                if !self.input_available(id) {
                    continue;
                }
                let node = &self.nodes[&id];
                let Some(listener) = node.element.input.as_ref().and_then(|p| p.pinch.clone())
                else {
                    continue;
                };
                let event = PinchInput {
                    target,
                    current_target: id,
                    phase: if id == target {
                        EventPhase::Target
                    } else {
                        EventPhase::Bubble
                    },
                    gesture,
                    delta,
                    position,
                    local_position: [position[0] - node.bounds.x, position[1] - node.bounds.y],
                    modifiers,
                    requests: Cell::new(Requests::default()),
                };
                ran |= runtime.update(|cx| listener.dispatch(&event, cx))? != Dispatch::TargetGone;
                if event.requests.get().stop {
                    break;
                }
            }
            Ok::<_, UiError>(())
        })();
        self.input.route = path;
        routed?;
        Ok(ran)
    }
    /// The topmost element at a point that pointer policies allow.
    pub(super) fn topmost_at(&self, point: [f32; 2]) -> Option<ElementId> {
        self.painting_order()
            .iter()
            .rev()
            .copied()
            .find(|id| Self::node_contains(&self.nodes[id], point) && self.pointer_allowed(*id))
    }
    pub(super) fn flush_input_cancellations(
        &mut self,
        runtime: &mut Runtime,
    ) -> Result<bool, UiError> {
        let mut changed = self.flush_text_client(runtime)?;
        changed |= self.flush_focus_notifications(runtime)?;
        changed |= self.flush_key_sequence(runtime)?;
        changed |= self.flush_drag(runtime)?;
        for (listener, event) in std::mem::take(&mut self.input.pending_hover) {
            changed |= runtime.update(|cx| listener.dispatch(&event, cx))? == Dispatch::Handled;
        }
        let pending = std::mem::take(&mut self.input.pending);
        let mut prevented = false;
        for (listener, event) in pending {
            changed |= runtime.update(|cx| listener.dispatch(&event, cx))? == Dispatch::Handled;
            prevented |= event.requests.get().prevent;
            if event.requests.get().stop {
                break;
            }
        }
        let resize = std::mem::take(&mut self.input.pending_resize);
        let scroll = self.input.pending_scroll.take();
        if !prevented {
            for (listener, event) in resize {
                changed |= runtime.update(|cx| listener.dispatch(&event, cx))? == Dispatch::Handled;
            }
            if let Some((target, offset)) = scroll {
                changed |= self.set_scroll_offset(target, offset)?;
            }
        }
        Ok(changed)
    }
    pub(super) fn cancel_invalid_capture(&mut self) {
        if self.input.capture.is_some_and(|c| {
            !self.input_available(c.id)
                || !self.pointer_allowed(c.id)
                || self
                    .range_info(c.id)
                    .is_some_and(|r| r.read_only || c.axis.is_some_and(|a| a != r.axis))
        }) {
            self.cancel_capture(PointerCancelReason::TargetUnavailable);
        }
    }
    /// Explicit mouse capture owner, separate from built-in control press capture.
    pub fn captured_pointer(&self) -> Option<ElementId> {
        self.input.capture.map(|c| c.id)
    }
    /// Cursor from the capture owner or current pointer target, then its ancestors.
    pub fn cursor(&self) -> Cursor {
        #[cfg(feature = "devtools")]
        if let Some(cursor) = self.inspector_cursor() {
            return cursor;
        }
        if let Some(cursor) = self.drag_cursor().or_else(|| self.dock_cursor()) {
            return cursor;
        }
        if self.link_cursor() {
            return Cursor::Pointer;
        }
        let mut current = self.captured_pointer().or(self.hovered);
        while let Some(id) = current {
            let Some(n) = self.nodes.get(&id) else {
                break;
            };
            if let Some(cursor) = n.element.input.as_ref().and_then(|p| p.cursor) {
                return cursor;
            }
            if n.editor.is_some() {
                return Cursor::Text;
            }
            match &n.element.kind {
                ElementKind::Scrollbar(_) => return Cursor::Default,
                ElementKind::Splitter(p) => {
                    return if p.axis == crate::Axis::Horizontal {
                        Cursor::ResizeHorizontal
                    } else {
                        Cursor::ResizeVertical
                    };
                }
                _ => {}
            }
            current = n.parent;
        }
        Cursor::Default
    }
    pub(super) fn dispatch_pointer(
        &mut self,
        runtime: &mut Runtime,
        target: ElementId,
        hit: Option<ElementId>,
        kind: usize,
        button: Option<PointerButton>,
    ) -> Result<InputResult, UiError> {
        profiling::scope!("rxui::dispatch_pointer");
        let mut path = std::mem::take(&mut self.input.route);
        self.input_path(target, &mut path);
        let result = (|| {
            let mut result = InputResult::default();
            for (id, capturing) in path
                .iter()
                .rev()
                .map(|id| (*id, true))
                .chain(path.iter().map(|id| (*id, false)))
            {
                if !self.input_available(id) {
                    continue;
                }
                let Some(listener) = self.nodes[&id]
                    .element
                    .input
                    .as_ref()
                    .and_then(|p| p.pointer[kind + 4 * usize::from(capturing)].clone())
                else {
                    continue;
                };
                let event = self.input_payload(
                    target,
                    id,
                    hit,
                    if id == target {
                        EventPhase::Target
                    } else if capturing {
                        EventPhase::Capture
                    } else {
                        EventPhase::Bubble
                    },
                    button,
                    None,
                );
                result.changed |=
                    runtime.update(|cx| listener.dispatch(&event, cx))? == Dispatch::Handled;
                let requests = event.requests.get();
                result.default_prevented |= requests.prevent;
                if requests.focus && self.enabled(id) {
                    self.change_focus(Some(id));
                    result.changed = true;
                }
                match requests.capture {
                    Some(true) if self.input.buttons.any() => {
                        if self.captured_pointer() != Some(id) {
                            self.cancel_capture(PointerCancelReason::TargetUnavailable);
                            self.input.capture = Some(Capture {
                                id,
                                button: button.unwrap_or_else(|| {
                                    PointerButton::ALL
                                        .into_iter()
                                        .find(|b| self.input.buttons.contains(*b))
                                        .expect("held button")
                                }),
                                position: self.input.position,
                                bounds: self.nodes[&id].bounds,
                                parent: self.input_parent_bounds(id),
                                range: None,
                                restore: None,
                                axis: None,
                            });
                        }
                    }
                    Some(false) if self.captured_pointer() == Some(id) => {
                        self.input.capture = None;
                        self.input.resize = None;
                    }
                    _ => {}
                }
                if requests.stop {
                    break;
                }
            }
            Ok(result)
        })();
        self.input.route = path;
        result
    }
    /// General mouse routing plus existing control defaults. Coordinates are logical;
    /// capture is local to this UI placement. Custom hosts forward cancellation on
    /// deactivation/device cancellation and keep geometry prepared before input.
    pub(super) fn pointer_general(
        &mut self,
        runtime: &mut Runtime,
        event: PointerEvent,
        click_count: u8,
    ) -> Result<bool, UiError> {
        let release = event.parts().0 == 2;
        self.input.alt_tap = false;
        let result = self
            .pointer_general_inner(runtime, event, click_count)
            .and_then(|changed| Ok(self.run_menu_command(runtime)? | changed));
        if release && result.is_err() {
            // A native release still ends the gesture when a routed callback
            // fails. Never let a later release commit an armed stale drag.
            self.cancel_capture(PointerCancelReason::Host);
            self.pressed = None;
            self.clear_link_pointer(false);
            // Preserve the original routing error if cancellation also fails.
            let _ = self.flush_input_cancellations(runtime);
        }
        result
    }
    fn pointer_general_inner(
        &mut self,
        runtime: &mut Runtime,
        event: PointerEvent,
        click_count: u8,
    ) -> Result<bool, UiError> {
        self.owner.dirty(runtime)?;
        self.begin_focus_input();
        // External release tokens are available only until the next source input.
        self.dock_release = None;
        self.input.prevented = false;
        let (kind, position, button, modifiers) = event.parts();
        self.input.click_count = if kind == 0 && button == Some(PointerButton::Primary) {
            click_count.max(1)
        } else {
            1
        };
        if position.is_some_and(|p| p.iter().any(|v| !v.is_finite())) {
            return Err(UiError::InvalidGeometry);
        }
        let before = (
            self.hovered,
            self.pressed,
            self.focused,
            self.captured_pointer(),
            self.cursor(),
        );
        let links_before = self.link_snapshot();
        if kind == 3 {
            self.cancel_capture(PointerCancelReason::Host);
            self.input.buttons = PointerButtons::default();
            self.hovered = None;
            self.pressed = None;
            self.clear_link_pointer(true);
            let changed =
                self.update_hover(runtime, None)? | self.flush_input_cancellations(runtime)?;
            return Ok(changed
                || before.0.is_some()
                || before.1.is_some()
                || before.3.is_some()
                || links_before != self.link_snapshot());
        }
        if !self.geometry_ready || !self.active {
            return Ok(false);
        }
        if kind == 4 {
            let cleared = self.dock_drag.as_mut().is_some_and(|drag| {
                drag.inside = false;
                drag.preview.take().is_some()
            });
            self.set_edge_scroll(None);
            self.hovered = None;
            self.leave_links();
            let left = self.update_hover(runtime, None)? | self.leave_drag(runtime)?;
            return Ok(cleared
                || left
                || before.0.is_some()
                || links_before != self.link_snapshot());
        }
        self.input.position = position.unwrap();
        self.input.modifiers = modifiers;
        let ring_changed = kind == 0 && self.set_keyboard_modality(false);
        if kind == 0 {
            self.cancel_key_sequence();
        }
        if let Some(button) = button {
            self.input.buttons.set(button, kind == 0);
        }
        let cancelled = matches!(event, PointerEvent::CancelledUp { .. });
        if let Some(changed) = self.drag_pointer(runtime, kind, button, cancelled)? {
            return Ok(changed || ring_changed || before.4 != self.cursor());
        }
        let hit = self.pointer_target(self.input.position);
        if kind == 0 && button == Some(PointerButton::Primary) {
            // The first click can move another element under the pointer.
            if self.input.click_target != hit {
                self.input.click_count = 1;
            }
            self.input.click_target = hit;
            self.input.pressed_target = hit;
        }
        self.hovered = hit.filter(|id| self.input_available(*id));
        self.update_link_hover(hit, self.input.position);
        let hover_changed = self.update_hover(runtime, hit)?;
        let target = self
            .captured_pointer()
            .or({
                if kind == 1 || kind == 2 {
                    self.pressed
                } else {
                    None
                }
            })
            .or(hit)
            .or(if matches!(event, PointerEvent::CancelledUp { .. }) {
                self.root
            } else {
                None
            });
        // A press on a composing client ends composition before its listeners run,
        // even when they prevent the default to place their own caret.
        let ime_cancelled = kind == 0
            && button == Some(PointerButton::Primary)
            && self.cancel_client_composition_for_press(runtime, target)?;
        let mut result = if let Some(target) = target {
            self.dispatch_pointer(runtime, target, hit, kind, button)?
        } else {
            InputResult::default()
        };
        result.default_prevented |= matches!(event, PointerEvent::CancelledUp { .. });
        result.changed |= hover_changed | ime_cancelled;
        self.input.prevented = result.default_prevented;
        let overlay = self.overlay_pointer(runtime, kind, result.default_prevented)?;
        result.changed |= overlay.changed;
        result.default_prevented |= overlay.default_prevented;
        if !result.default_prevented {
            let context = self.dock_context_pointer(runtime, target, kind, button)?;
            result.changed |= context.changed;
            result.default_prevented |= context.default_prevented;
        }
        let dock = self.dock_pointer(runtime, target, kind, button, result.default_prevented)?;
        result.changed |= dock.changed;
        result.default_prevented |= dock.default_prevented;
        self.input.prevented = result.default_prevented;
        if !result.default_prevented
            && let Some(target) = target
            && let Some(changed) = self.range_pointer(runtime, target, kind, button)?
        {
            result.changed |= changed;
            result.default_prevented = true;
            self.input.prevented = true;
        }
        if !result.default_prevented {
            if kind == 0 && button == Some(PointerButton::Primary) {
                let link = self.press_link(target, self.input.position);
                self.change_focus(target.filter(|id| self.enabled(*id)));
                self.focus_pressed_link(target, link);
                self.pressed = target.filter(|id| {
                    self.input_available(*id)
                        && (matches!(
                            self.nodes[id].element.kind,
                            ElementKind::Button { .. } | ElementKind::TextInput { .. }
                        ) || self.nodes[id].editor.is_some()
                            || link.is_some())
                });
                self.arm_drag(target);
            } else if kind == 2 && button == Some(PointerButton::Primary) {
                let pressed = self.pressed.take();
                if let Some(id) = pressed
                    && hit == Some(id)
                    && target == Some(id)
                {
                    result.changed |= self.activate(runtime, id)?;
                }
                result.changed |= self.release_link(runtime)?;
            }
        } else if kind == 2 && button == Some(PointerButton::Primary) {
            self.pressed = None;
            self.clear_link_pointer(false);
        }
        if kind == 2
            && !matches!(event, PointerEvent::CancelledUp { .. })
            && self.input.capture.is_some_and(|c| button == Some(c.button))
        {
            self.input.capture = None;
            self.input.resize = None;
        }
        result.changed |= self.flush_input_cancellations(runtime)?;
        Ok(result.changed
            || ring_changed
            || links_before != self.link_snapshot()
            || before
                != (
                    self.hovered,
                    self.pressed,
                    self.focused,
                    self.captured_pointer(),
                    self.cursor(),
                ))
    }
    /// Routes keyboard listeners through focus/root. Custom hosts must honor
    /// default_prevented before their own text/control defaults. Escape cancels
    /// explicit capture unless prevented, and always cancels an element drag. Key-up
    /// has no control default here.
    pub fn key(&mut self, runtime: &mut Runtime, event: KeyEvent) -> Result<InputResult, UiError> {
        #[cfg(feature = "devtools")]
        if self.inspector_key(&event)? {
            return Ok(InputResult {
                changed: true,
                default_prevented: true,
            });
        }
        self.dock_release = None;
        profiling::scope!("rxui::dispatch_key");
        self.owner.dirty(runtime)?;
        self.begin_focus_input();
        if !self.is_prepared() || (!self.active && event.pressed) {
            return Ok(InputResult::default());
        }
        let Some(target) = self.focused.or(self.root) else {
            return Ok(InputResult::default());
        };
        if let Some(changed) = self.drag_key(runtime, &event)? {
            return Ok(InputResult {
                changed,
                default_prevented: true,
            });
        }
        // Typing or navigating shows the focus ring; shortcuts and bare modifiers do not.
        let ring_changed = event.pressed
            && !(event.modifiers.control || event.modifiers.alt || event.modifiers.meta)
            && !matches!(
                event.key,
                KeyboardKey::Other(_)
                    | KeyboardKey::Shift
                    | KeyboardKey::Control
                    | KeyboardKey::Alt
                    | KeyboardKey::Super
                    | KeyboardKey::AltGraph
                    | KeyboardKey::Fn
                    | KeyboardKey::FnLock
                    | KeyboardKey::Meta
                    | KeyboardKey::Hyper
                    | KeyboardKey::Symbol
                    | KeyboardKey::SymbolLock
            )
            && self.set_keyboard_modality(true);
        let mut path = std::mem::take(&mut self.input.route);
        self.input_path(target, &mut path);
        let result: Result<InputResult, UiError> = (|| {
            let mut result = InputResult {
                changed: ring_changed,
                default_prevented: self.raw_keyboard(),
            };
            for (id, capturing) in path
                .iter()
                .rev()
                .map(|id| (*id, true))
                .chain(path.iter().map(|id| (*id, false)))
            {
                if !self.input_available(id) {
                    continue;
                }
                let Some(listener) = self.nodes[&id].element.input.as_ref().and_then(|p| {
                    p.key[usize::from(!event.pressed) + 2 * usize::from(capturing)].clone()
                }) else {
                    continue;
                };
                let input = KeyInput {
                    target,
                    current_target: id,
                    phase: if id == target {
                        EventPhase::Target
                    } else if capturing {
                        EventPhase::Capture
                    } else {
                        EventPhase::Bubble
                    },
                    event: event.clone(),
                    requests: Cell::new(Requests::default()),
                };
                result.changed |=
                    runtime.update(|cx| listener.dispatch(&input, cx))? == Dispatch::Handled;
                let requests = input.requests.get();
                result.default_prevented |= requests.prevent;
                if requests.stop {
                    break;
                }
            }
            if event.pressed && !result.default_prevented {
                let command = self.command_key(runtime, &event)?;
                result.changed |= command.changed;
                result.default_prevented |= command.default_prevented;
            } else if event.pressed && !crate::keymap::is_modifier(&event.key) {
                self.cancel_key_sequence();
            }
            if event.pressed && !result.default_prevented {
                let menu = self.open_menu_key(runtime, target, &event)?;
                result.changed |= menu.changed;
                result.default_prevented |= menu.default_prevented;
            }
            if event.pressed && !result.default_prevented {
                let context = self.dock_context_key(runtime, target, &event)?;
                result.changed |= context.changed;
                result.default_prevented |= context.default_prevented;
            }
            if event.pressed && !result.default_prevented {
                let overlay = self.overlay_key(runtime, &event)?;
                result.changed |= overlay.changed;
                result.default_prevented |= overlay.default_prevented;
            }
            if event.pressed
                && !result.default_prevented
                && let Some(changed) = self.tab_key(runtime, target, &event)?
            {
                result.changed |= changed;
                result.default_prevented = true;
            }
            if event.pressed
                && !result.default_prevented
                && let Some(changed) = self.roving_key(target, &event)
            {
                result.changed |= changed;
                result.default_prevented = true;
            }
            if event.pressed
                && !result.default_prevented
                && let Some(changed) = self.range_key(runtime, target, &event.key)?
            {
                result.changed |= changed;
                result.default_prevented = true;
            }
            if event.pressed
                && !result.default_prevented
                && let Some(changed) = self.link_key(runtime, &event)?
            {
                result.changed |= changed;
                result.default_prevented = true;
            }
            let bar = self.menu_bar_key(runtime, &event, result.default_prevented)?;
            result.changed |= bar.changed;
            result.default_prevented |= bar.default_prevented;
            if event.pressed
                && event.key == KeyboardKey::Escape
                && !result.default_prevented
                && self.captured_pointer().is_some()
            {
                self.cancel_capture(PointerCancelReason::Escape);
                result.changed = true;
                result.changed |= self.flush_input_cancellations(runtime)?;
            }
            #[cfg(feature = "devtools")]
            if !result.default_prevented && self.inspector_default_key(runtime, &event) {
                result.changed = true;
                result.default_prevented = true;
            }
            Ok(result)
        })();
        self.input.route = path;
        let mut result = result?;
        result.changed |= self.run_menu_command(runtime)?;
        result.changed |= self.flush_focus_notifications(runtime)?;
        result.changed |= self.flush_key_sequence(runtime)?;
        Ok(result)
    }
}
