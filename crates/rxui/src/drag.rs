//! Typed drag and drop between the elements of one window.
use crate::{
    AccessError, AppContext, Bounds, Dispatch, Element, ElementId, IntoElement, Listener,
    Modifiers, Overlay, popover,
};
use std::{
    any::{Any, TypeId},
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
};

/// Movement in logical units that turns a press into a drag.
pub(crate) const DRAG_THRESHOLD: f32 = 6.;

/// Asks an element's [`Element::on_drag_start`] listener for the dragged value.
///
/// Nothing is dragged unless the listener calls [`Self::start`].
#[non_exhaustive]
pub struct DragStartEvent {
    /// The element whose listener runs.
    pub target: ElementId,
    /// Where the pointer was pressed, in window coordinates.
    pub position: [f32; 2],
    /// The element's border box, in window coordinates.
    pub bounds: Bounds,
    /// Modifiers held now.
    pub modifiers: Modifiers,
    pub(crate) payload: RefCell<Option<Rc<dyn Any>>>,
}
impl DragStartEvent {
    /// Starts dragging `payload`. Drop targets receive it by its type. If several
    /// listeners of one element call this, the last call wins.
    pub fn start<P: 'static>(&self, payload: P) {
        *self.payload.borrow_mut() = Some(Rc::new(payload));
    }
}
/// A dragged value over, or dropped on, a target for its type.
#[non_exhaustive]
pub struct DragEvent<P> {
    /// The value given to [`DragStartEvent::start`].
    pub payload: Rc<P>,
    /// The target whose listener runs.
    pub target: ElementId,
    /// Pointer position in window coordinates.
    pub position: [f32; 2],
    /// Pointer position relative to the target's border box.
    pub local_position: [f32; 2],
    /// The target's border box, in window coordinates.
    pub bounds: Bounds,
    /// Modifiers held now, for example to copy instead of move.
    pub modifiers: Modifiers,
    rejected: Cell<bool>,
}
impl<P> DragEvent<P> {
    /// Refuses the value at this position. The cursor shows that it cannot be
    /// dropped, and a release here drops nothing. The next event starts accepted.
    pub fn reject(&self) {
        self.rejected.set(true);
    }
}
impl<P> fmt::Debug for DragEvent<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DragEvent")
            .field("target", &self.target)
            .field("position", &self.position)
            .field("local_position", &self.local_position)
            .field("bounds", &self.bounds)
            .field("modifiers", &self.modifiers)
            .field("rejected", &self.rejected.get())
            .finish_non_exhaustive()
    }
}
/// A target stopped being the one under the drag: the pointer left it, or the drag
/// ended with or without a drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DragLeaveEvent {
    /// The target that was left.
    pub target: ElementId,
}
/// A drag that started on this element ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DragEndEvent {
    /// Whether a target took the value. False after a cancellation, a rejection or
    /// a release outside every target.
    pub dropped: bool,
}

/// The pointer facts of one [`DragEvent`], before its payload type is known.
#[derive(Clone, Copy)]
pub(crate) struct DragPoint {
    pub target: ElementId,
    pub position: [f32; 2],
    pub bounds: Bounds,
    pub modifiers: Modifiers,
}
/// Runs a typed listener; also returns whether it rejected the payload.
type Deliver =
    dyn Fn(&Rc<dyn Any>, DragPoint, &mut AppContext<'_>) -> Result<(Dispatch, bool), AccessError>;
#[derive(Clone)]
pub(crate) struct Typed {
    pub payload: TypeId,
    pub deliver: Rc<Deliver>,
}
impl Typed {
    fn new<P: 'static>(listener: Listener<DragEvent<P>>) -> Self {
        Self {
            payload: TypeId::of::<P>(),
            deliver: Rc::new(move |payload, point, cx| {
                let Ok(payload) = payload.clone().downcast::<P>() else {
                    return Ok((Dispatch::TargetGone, true));
                };
                let event = DragEvent {
                    payload,
                    target: point.target,
                    position: point.position,
                    local_position: [
                        point.position[0] - point.bounds.x,
                        point.position[1] - point.bounds.y,
                    ],
                    bounds: point.bounds,
                    modifiers: point.modifiers,
                    rejected: Cell::new(false),
                };
                let dispatch = listener.dispatch(&event, cx)?;
                Ok((
                    dispatch,
                    event.rejected.get() || dispatch == Dispatch::TargetGone,
                ))
            }),
        }
    }
    /// Adds the listener, after an earlier one for the same type. A listener whose
    /// target is gone does not reject for the other.
    fn insert(self, into: &mut Vec<Self>) {
        let Some(slot) = into.iter_mut().find(|t| t.payload == self.payload) else {
            into.push(self);
            return;
        };
        let (first, next) = (slot.deliver.clone(), self.deliver);
        slot.deliver = Rc::new(move |payload, point, cx| {
            let (a, a_rejected) = first(payload, point, cx)?;
            let (b, b_rejected) = next(payload, point, cx)?;
            let dispatch = a.merge(b);
            let rejected = dispatch == Dispatch::TargetGone
                || (a_rejected && a != Dispatch::TargetGone)
                || (b_rejected && b != Dispatch::TargetGone);
            Ok((dispatch, rejected))
        });
    }
}
/// Drag listeners, allocated only on elements that use them.
#[derive(Clone, Default)]
pub(crate) struct Properties {
    pub start: Option<Listener<DragStartEvent>>,
    pub end: Option<Listener<DragEndEvent>>,
    pub over: Vec<Typed>,
    pub drop: Vec<Typed>,
    pub leave: Option<Listener<DragLeaveEvent>>,
}
impl Properties {
    pub fn over(&self, payload: TypeId) -> Option<&Typed> {
        self.over.iter().find(|t| t.payload == payload)
    }
    pub fn drop(&self, payload: TypeId) -> Option<&Typed> {
        self.drop.iter().find(|t| t.payload == payload)
    }
}

/// Content that follows the pointer during a drag in this window.
///
/// Attach it while a drag runs, from state set in [`Element::on_drag_start`] and
/// cleared in [`Element::on_drag_end`].
///
/// The preview sits below the pointer and moves without evaluating the view. It
/// takes no input or focus, is hidden from accessibility, and does not cover drop
/// targets. It is not shown while no drag runs or the pointer is outside the window.
///
/// See [`Element::on_drag_start`] for an example.
pub fn drag_preview(content: impl IntoElement) -> Overlay {
    let mut overlay = popover([0., 0.], content)
        .autofocus(false)
        .gap(16.)
        .transition(crate::Transition::None);
    overlay.follow_drag();
    overlay
}

impl Element {
    fn drag_mut(&mut self) -> &mut Properties {
        self.0
            .input
            .get_or_insert_with(Default::default)
            .drag
            .get_or_insert_with(Default::default)
    }
    /// Makes this element a drag source. The listener runs when a primary press
    /// here moves 6 units, and starts the drag with [`DragStartEvent::start`]. A
    /// press that moves less still clicks.
    ///
    /// ```
    /// use rxui::prelude::*;
    /// struct FileId(usize);
    /// #[derive(Default)]
    /// struct Files { dragging: Option<usize>, moved: Option<(usize, String)> }
    /// impl View for Files {
    ///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
    ///         let file = button("notes.txt")
    ///             .on_drag_start(cx.listener(|s, e: &DragStartEvent, _| {
    ///                 s.dragging = Some(7);
    ///                 e.start(FileId(7));
    ///             }))
    ///             .on_drag_end(cx.listener(|s, _: &DragEndEvent, _| s.dragging = None));
    ///         let folder = label("Documents").on_drop(cx.listener(
    ///             |s, e: &DragEvent<FileId>, _| s.moved = Some((e.payload.0, "Documents".into())),
    ///         ));
    ///         column().child(file).child(folder).children(
    ///             self.dragging.map(|_| drag_preview(label("notes.txt")).key("preview")),
    ///         )
    ///     }
    /// }
    /// ```
    ///
    /// A press on a text input, selectable text, scrollbar or splitter inside this
    /// element does not start a drag, nor does a press whose default is prevented
    /// or whose pointer is captured. The innermost source wins.
    pub fn on_drag_start(mut self, listener: Listener<DragStartEvent>) -> Self {
        Listener::append(&mut self.drag_mut().start, listener);
        self
    }
    /// Runs once when a drag that started here ends, after the target's listeners.
    /// It runs even if this element has been removed, for example because its row
    /// scrolled out of a virtual list, as long as its component is mounted.
    pub fn on_drag_end(mut self, listener: Listener<DragEndEvent>) -> Self {
        Listener::append(&mut self.drag_mut().end, listener);
        self
    }
    /// Observes drags of a `P` over this element: when one enters, moves, changes
    /// modifiers, or when the content under it moves. Call [`DragEvent::reject`] to
    /// refuse a value or position, and [`crate::Context::unchanged`] when nothing
    /// visible changed.
    ///
    /// The innermost element under the pointer that has an `on_drag_over` or
    /// [`Self::on_drop`] listener for the payload's type is the target. Outer
    /// targets do not see the drag, even if the inner one rejects it. One element
    /// can have listeners for several types. Of several for one type, any can reject.
    pub fn on_drag_over<P: 'static>(mut self, listener: Listener<DragEvent<P>>) -> Self {
        Typed::new(listener).insert(&mut self.drag_mut().over);
        self
    }
    /// Runs when the drag leaves this target, is cancelled over it, or has dropped
    /// on it. Clear any highlight here.
    pub fn on_drag_leave(mut self, listener: Listener<DragLeaveEvent>) -> Self {
        Listener::append(&mut self.drag_mut().leave, listener);
        self
    }
    /// Accepts a dragged `P` released over this element. An [`Self::on_drag_over`]
    /// listener for the same type runs first at the release position and can reject
    /// it. Rejecting in this listener reports the drag as not dropped.
    pub fn on_drop<P: 'static>(mut self, listener: Listener<DragEvent<P>>) -> Self {
        Typed::new(listener).insert(&mut self.drag_mut().drop);
        self
    }
}
