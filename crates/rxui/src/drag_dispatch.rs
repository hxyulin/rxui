//! One element drag per placement. While a drag is active it takes every pointer
//! event before ordinary routing, so its source may be removed or scrolled away.
//! Ordinary pointer moves only check that no gesture is held.
//! Scrolling near an edge is shared with dock header drags.
use super::{animation_dispatch::FrameRequest, *};
use crate::{
    DragEndEvent, DragLeaveEvent, DragStartEvent, KeyEvent, KeyboardKey, Listener, PointerButton,
    drag::{DRAG_THRESHOLD, DragPoint, Properties},
};
use std::{any::Any, cell::RefCell, rc::Rc, time::Duration};

/// Distance from a scroll area's edge where a held drag scrolls it.
const SCROLL_EDGE: f32 = 32.;
/// Scroll speed at the very edge, in units per second.
const SCROLL_SPEED: f32 = 900.;

#[derive(Default)]
pub(super) struct State {
    gesture: Option<Box<Gesture>>,
    /// Listeners of a cancelled drag, delivered by the next flush.
    ended: Vec<Ended>,
    /// Scrolling by the active element or dock header drag; only one can be active.
    scroll: Option<EdgeScroll>,
}
enum Gesture {
    /// A press on a source that has not moved far enough yet.
    Armed {
        source: ElementId,
        press: [f32; 2],
    },
    Active(Drag),
}
struct Drag {
    payload: Rc<dyn Any>,
    end: Option<Listener<DragEndEvent>>,
    /// Whether the pointer is in the window.
    inside: bool,
    target: Option<Target>,
    accepted: bool,
    /// Geometry the target was found in.
    revision: (u64, u64),
}
struct Target {
    id: ElementId,
    leave: Option<Listener<DragLeaveEvent>>,
}
struct EdgeScroll {
    id: ElementId,
    /// Units per second on each axis.
    velocity: [f32; 2],
    last: Option<Duration>,
    _frame: FrameRequest,
}
struct Ended {
    target: Option<Target>,
    end: Option<Listener<DragEndEvent>>,
    dropped: bool,
}
impl State {
    pub(super) fn pending(&self) -> bool {
        !self.ended.is_empty()
    }
    fn active(&self) -> Option<&Drag> {
        match self.gesture.as_deref() {
            Some(Gesture::Active(drag)) => Some(drag),
            _ => None,
        }
    }
    fn active_mut(&mut self) -> Option<&mut Drag> {
        match self.gesture.as_deref_mut() {
            Some(Gesture::Active(drag)) => Some(drag),
            _ => None,
        }
    }
    /// Ends the gesture and queues what an active drag still has to report.
    /// Returns whether a drag was active.
    fn finish(&mut self, dropped: bool) -> bool {
        let Some(Gesture::Active(drag)) = self.gesture.take().map(|g| *g) else {
            return false;
        };
        self.scroll = None;
        self.ended.push(Ended {
            target: drag.target,
            end: drag.end,
            dropped,
        });
        true
    }
}
impl Ui {
    fn drag_properties(&self, id: ElementId) -> Option<&Properties> {
        self.nodes.get(&id)?.element.input.as_ref()?.drag.as_deref()
    }
    pub(super) fn drag_active(&self) -> bool {
        self.input.drag.active().is_some()
    }
    pub(super) fn drag_scrolling(&self) -> bool {
        self.input.drag.scroll.is_some()
    }
    /// Where a drag preview belongs, while a drag is in the window.
    pub(super) fn drag_position(&self) -> Option<[f32; 2]> {
        self.input
            .drag
            .active()
            .is_some_and(|d| d.inside)
            .then_some(self.input.position)
    }
    pub(super) fn drag_cursor(&self) -> Option<crate::Cursor> {
        let drag = self.input.drag.active()?;
        Some(if drag.target.is_some() && !drag.accepted {
            crate::Cursor::NoDrop
        } else {
            crate::Cursor::Grabbing
        })
    }
    /// Remembers a primary press whose defaults have run, if it is on a source.
    pub(super) fn arm_drag(&mut self, target: Option<ElementId>) {
        self.input.drag.gesture = None;
        if self.input.capture.is_some() {
            return;
        }
        let mut current = target;
        while let Some(id) = current {
            let node = &self.nodes[&id];
            // These use the same gesture for themselves.
            if node.editor.is_some()
                || (node.element.input.as_ref())
                    .and_then(|p| p.text.as_ref())
                    .is_some_and(|t| t.enabled)
                || matches!(
                    node.element.kind,
                    ElementKind::TextInput { .. }
                        | ElementKind::Scrollbar(_)
                        | ElementKind::Splitter(_)
                )
            {
                return;
            }
            if self.drag_properties(id).is_some_and(|p| p.start.is_some()) {
                if self.input_available(id) {
                    self.input.drag.gesture = Some(Box::new(Gesture::Armed {
                        source: id,
                        press: self.input.position,
                    }));
                }
                return;
            }
            // Events bubble out of an overlay, but its content is elsewhere.
            if self.is_overlay(id) {
                return;
            }
            current = node.parent;
        }
    }
    /// Handles a pointer event for a held gesture. `None` leaves it to ordinary
    /// routing. The caller has stored the position, buttons and modifiers.
    pub(super) fn drag_pointer(
        &mut self,
        runtime: &mut Runtime,
        kind: usize,
        button: Option<PointerButton>,
        cancelled: bool,
    ) -> Result<Option<bool>, UiError> {
        let mut changed = false;
        match self.input.drag.gesture.as_deref() {
            None => return Ok(None),
            Some(&Gesture::Armed { source, press }) => {
                let [x, y] = self.input.position;
                if kind != 1 || self.input.capture.is_some() {
                    self.input.drag.gesture = None;
                    return Ok(None);
                }
                if (x - press[0]).hypot(y - press[1]) < DRAG_THRESHOLD {
                    return Ok(None);
                }
                self.input.drag.gesture = None;
                if !self.start_drag(runtime, source, press, &mut changed)? {
                    return Ok(None);
                }
            }
            Some(Gesture::Active(_)) => {}
        }
        self.input.prevented = true;
        self.input.drag.active_mut().unwrap().inside = true;
        let released = kind == 2 && button == Some(PointerButton::Primary);
        if kind == 1 || (released && !cancelled) {
            changed |= self.drag_over(runtime)?;
        }
        if released {
            changed = true;
            let dropped = !cancelled && self.drop_drag(runtime)?;
            self.input.drag.finish(dropped);
            changed |= self.flush_drag(runtime)?;
            // Hover was suspended during the drag.
            let hit = self.pointer_target(self.input.position);
            self.hovered = hit.filter(|id| self.input_available(*id));
            changed |= self.update_hover(runtime, hit)?;
            changed |= self.flush_input_cancellations(runtime)?;
        }
        Ok(Some(changed))
    }
    fn start_drag(
        &mut self,
        runtime: &mut Runtime,
        source: ElementId,
        press: [f32; 2],
        changed: &mut bool,
    ) -> Result<bool, UiError> {
        if !self.input_available(source) || !self.pointer_allowed(source) {
            return Ok(false);
        }
        let Some(properties) = self.drag_properties(source) else {
            return Ok(false);
        };
        let (Some(start), end) = (properties.start.clone(), properties.end.clone()) else {
            return Ok(false);
        };
        let event = DragStartEvent {
            target: source,
            position: press,
            bounds: self.nodes[&source].bounds,
            modifiers: self.input.modifiers,
            payload: RefCell::default(),
        };
        *changed |= runtime.update(|cx| start.dispatch(&event, cx))? == Dispatch::Handled;
        let Some(payload) = event.payload.into_inner() else {
            return Ok(false);
        };
        self.input.drag.gesture = Some(Box::new(Gesture::Active(Drag {
            payload,
            end,
            inside: true,
            target: None,
            accepted: false,
            revision: self.drag_revision(),
        })));
        *changed = true;
        // The press no longer clicks, and hover waits for the end of the drag.
        self.pressed = None;
        self.clear_link_pointer(true);
        self.hovered = None;
        self.update_hover(runtime, None)?;
        Ok(true)
    }
    fn drag_revision(&self) -> (u64, u64) {
        (self.geometry_revision, self.stats.layout_passes)
    }
    /// Finds the target under the pointer and tells it, and the one it replaces.
    pub(super) fn drag_over(&mut self, runtime: &mut Runtime) -> Result<bool, UiError> {
        let revision = self.drag_revision();
        let Some(drag) = self.input.drag.active() else {
            return Ok(false);
        };
        let kind = (*drag.payload).type_id();
        let mut current = drag
            .inside
            .then(|| self.pointer_target(self.input.position))
            .flatten();
        while let Some(id) = current {
            if self
                .drag_properties(id)
                .is_some_and(|p| p.over(kind).is_some() || p.drop(kind).is_some())
                && self.input_available(id)
            {
                break;
            }
            current = self.nodes[&id].parent;
        }
        let scroll = self
            .drag_position()
            .and_then(|point| self.edge_velocity(point, |_| true));
        self.set_edge_scroll(scroll);
        let properties = current.and_then(|id| self.drag_properties(id));
        let over = properties.and_then(|p| p.over(kind)).cloned();
        let droppable = properties.is_some_and(|p| p.drop(kind).is_some());
        let next = current.map(|id| Target {
            id,
            leave: properties.and_then(|p| p.leave.clone()),
        });
        let drag = self.input.drag.active_mut().unwrap();
        drag.revision = revision;
        let old = std::mem::replace(&mut drag.target, next);
        let before = (old.as_ref().map(|t| t.id), drag.accepted);
        drag.accepted = droppable;
        let payload = drag.payload.clone();
        let mut changed = false;
        if let Some(old) = old
            && Some(old.id) != current
        {
            changed |= leave(runtime, &old)?;
        }
        if let (Some(id), Some(over)) = (current, over) {
            let point = self.drag_point(id);
            let (dispatch, rejected) = runtime.update(|cx| (over.deliver)(&payload, point, cx))?;
            changed |= dispatch == Dispatch::Handled;
            if let Some(drag) = self.input.drag.active_mut() {
                drag.accepted &= !rejected;
            }
        }
        let accepted = self.input.drag.active().is_some_and(|d| d.accepted);
        changed |= before != (current, accepted);
        Ok(changed | self.place_drag_previews()?)
    }
    fn drag_point(&self, target: ElementId) -> DragPoint {
        DragPoint {
            target,
            position: self.input.position,
            bounds: self.nodes[&target].bounds,
            modifiers: self.input.modifiers,
        }
    }
    /// Delivers a release to the target found just before it.
    fn drop_drag(&mut self, runtime: &mut Runtime) -> Result<bool, UiError> {
        let Some(drag) = self.input.drag.active().filter(|d| d.accepted) else {
            return Ok(false);
        };
        let payload = drag.payload.clone();
        let Some(id) = drag.target.as_ref().map(|t| t.id) else {
            return Ok(false);
        };
        let Some(drop) = self
            .drag_properties(id)
            .and_then(|p| p.drop((*payload).type_id()))
            .cloned()
        else {
            return Ok(false);
        };
        let point = self.drag_point(id);
        let (_, rejected) = runtime.update(|cx| (drop.deliver)(&payload, point, cx))?;
        Ok(!rejected)
    }
    /// The pointer left the window; the drag goes on if it returns.
    pub(super) fn leave_drag(&mut self, runtime: &mut Runtime) -> Result<bool, UiError> {
        let Some(drag) = self.input.drag.active_mut() else {
            return Ok(false);
        };
        drag.inside = false;
        self.drag_over(runtime)?;
        Ok(true)
    }
    /// Ends the gesture without a drop. Listeners run at the next flush.
    pub(super) fn cancel_drag(&mut self) -> bool {
        self.input.drag.finish(false)
    }
    pub(super) fn flush_drag(&mut self, runtime: &mut Runtime) -> Result<bool, UiError> {
        let mut changed = false;
        for ended in std::mem::take(&mut self.input.drag.ended) {
            if let Some(target) = &ended.target {
                changed |= leave(runtime, target)?;
            }
            if let Some(end) = &ended.end {
                let event = DragEndEvent {
                    dropped: ended.dropped,
                };
                changed |= runtime.update(|cx| end.dispatch(&event, cx))? == Dispatch::Handled;
            }
        }
        Ok(changed)
    }
    /// Escape cancels an active drag, and a changed modifier asks the target again.
    /// Returns `None` for keys that keep their ordinary meaning.
    pub(super) fn drag_key(
        &mut self,
        runtime: &mut Runtime,
        event: &KeyEvent,
    ) -> Result<Option<bool>, UiError> {
        if event.key == KeyboardKey::Escape && event.pressed {
            if !self.cancel_drag() {
                return Ok(None);
            }
            self.flush_drag(runtime)?;
            self.place_drag_previews()?;
            return Ok(Some(true));
        }
        if !self.drag_active() {
            return Ok(None);
        }
        let mut modifiers = event.modifiers;
        // Hosts differ in whether the event's modifiers include its own key.
        match event.key {
            KeyboardKey::Alt => modifiers.alt = event.pressed,
            KeyboardKey::Control => modifiers.control = event.pressed,
            KeyboardKey::Shift => modifiers.shift = event.pressed,
            KeyboardKey::Super => modifiers.meta = event.pressed,
            _ => return Ok(None),
        }
        if modifiers == self.input.modifiers {
            return Ok(None);
        }
        self.input.modifiers = modifiers;
        Ok(Some(self.drag_over(runtime)?))
    }
    /// The innermost `eligible` scroll area under `point` that is near an edge with
    /// more content behind it, and how fast a drag held there scrolls it.
    pub(super) fn edge_velocity(
        &self,
        point: [f32; 2],
        eligible: impl Fn(ElementId) -> bool,
    ) -> Option<(ElementId, [f32; 2])> {
        let mut current = self.wheel_target(point);
        while let Some(id) = current {
            let node = &self.nodes[&id];
            if let Some(axes) = node.element.scroll.filter(|_| eligible(id)) {
                let allowed = axes.allowed();
                let area = node.bounds.intersection(node.clip_bounds);
                let start = [area.x, area.y];
                let size = [area.width, area.height];
                let mut velocity = [0.; 2];
                for axis in 0..2 {
                    let edge = SCROLL_EDGE.min(size[axis] * 0.25);
                    let near = point[axis] - start[axis];
                    let far = size[axis] - near;
                    let offset = node.scroll_offset[axis];
                    if !allowed[axis] || edge <= 0. {
                        continue;
                    }
                    if near < edge && offset > 0. {
                        velocity[axis] = -SCROLL_SPEED * (1. - near.max(0.) / edge);
                    } else if far < edge && offset < node.scroll_range[axis] {
                        velocity[axis] = SCROLL_SPEED * (1. - far.max(0.) / edge);
                    }
                }
                if velocity != [0.; 2] {
                    return Some((id, velocity));
                }
            }
            if self.is_overlay(id) {
                return None;
            }
            current = node.parent;
        }
        None
    }
    /// Starts, redirects or ends scrolling by the drag in progress.
    pub(super) fn set_edge_scroll(&mut self, scroll: Option<(ElementId, [f32; 2])>) {
        let request = &self.runtime;
        let state = &mut self.input.drag;
        state.scroll = scroll.map(|(id, velocity)| match state.scroll.take() {
            Some(old) if old.id == id => EdgeScroll { velocity, ..old },
            _ => EdgeScroll {
                id,
                velocity,
                last: None,
                _frame: FrameRequest::new(request),
            },
        });
    }
    /// Once per preparation: moves the area scrolled by a drag held near its edge.
    fn advance_edge_scroll(&mut self) -> Result<(), UiError> {
        let (now, in_frame) = self.frame_time();
        if in_frame
            && let Some(scroll) = &mut self.input.drag.scroll
            && let Some(last) = scroll.last.replace(now)
        {
            // A late frame must not jump over the content.
            let time = now.saturating_sub(last).as_secs_f32().min(0.1);
            let (id, delta) = (scroll.id, scroll.velocity.map(|v| v * time));
            if let Some(node) = self.nodes.get(&id) {
                let offset = node.scroll_offset;
                self.cancel_scroll_motion(id);
                self.set_scroll_offset(id, [offset[0] + delta[0], offset[1] + delta[1]])?;
            }
        }
        Ok(())
    }
    /// Once per preparation: scrolls near an edge and follows moved content. A dock
    /// header drag finds its destination again after layout.
    pub(super) fn advance_drag(&mut self, runtime: &mut Runtime) -> Result<(), UiError> {
        if !self.geometry_ready {
            return Ok(());
        }
        self.advance_edge_scroll()?;
        if !self.drag_active() {
            return Ok(());
        }
        // A smooth scroll may have set it.
        self.hovered = None;
        if self
            .input
            .drag
            .active()
            .is_some_and(|d| d.revision != self.drag_revision())
        {
            self.drag_over(runtime)?;
        }
        Ok(())
    }
}
fn leave(runtime: &mut Runtime, target: &Target) -> Result<bool, UiError> {
    let Some(listener) = &target.leave else {
        return Ok(false);
    };
    let event = DragLeaveEvent { target: target.id };
    Ok(runtime.update(|cx| listener.dispatch(&event, cx))? == Dispatch::Handled)
}
