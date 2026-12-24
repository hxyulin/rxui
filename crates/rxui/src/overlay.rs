//! Controlled viewport overlays with logical component ownership.
//!
//! ```
//! use rxui::prelude::*;
//! struct Page { anchor: AnchorHandle, open: bool }
//! impl View for Page {
//!     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
//!         let mut root = column().child(button("Open")
//!             .anchor_handle(self.anchor.clone())
//!             .on_click(cx.listener(|s, _, _| s.open = true)));
//!         if self.open {
//!             root = root.child(popover(self.anchor.clone(), label("Content"))
//!                 .key("popover").width(240.)
//!                 .on_dismiss(cx.listener(|s, _: &DismissEvent, _| s.open = false)));
//!         }
//!         root
//!     }
//! }
//! ```
use crate::*;
use std::{cell::Cell, rc::Rc};

/// Source of popover placement, in logical window coordinates.
#[derive(Clone, Debug)]
pub enum OverlayAnchor {
    /// Follow an element, including scrolling and resizing.
    Element(AnchorHandle),
    /// Follow a rectangle inside an element, in logical units from its border-box
    /// origin, such as a token in an editor or a point on a chart.
    Area(AnchorHandle, Bounds),
    /// Fixed logical pointer/context-menu position.
    Point([f32; 2]),
}
impl OverlayAnchor {
    /// The element this anchor follows.
    pub(crate) fn handle(&self) -> Option<&AnchorHandle> {
        match self {
            Self::Element(handle) | Self::Area(handle, _) => Some(handle),
            Self::Point(_) => None,
        }
    }
    pub(crate) fn finite(&self) -> bool {
        match self {
            Self::Element(_) => true,
            Self::Area(_, b) => [b.x, b.y, b.width, b.height].iter().all(|v| v.is_finite()),
            Self::Point(p) => p.iter().all(|v| v.is_finite()),
        }
    }
}
impl From<AnchorHandle> for OverlayAnchor {
    fn from(h: AnchorHandle) -> Self {
        Self::Element(h)
    }
}
impl From<[f32; 2]> for OverlayAnchor {
    fn from(p: [f32; 2]) -> Self {
        Self::Point(p)
    }
}
/// Preferred popover alignment.
///
/// Placement flips along its main axis when the opposite side fits better, then clamps
/// to the configured viewport margin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PopoverPlacement {
    /// Below, aligned to the anchor's left edge.
    #[default]
    BottomStart,
    /// Below, aligned to the anchor's right edge.
    BottomEnd,
    /// Above, aligned to the left edge.
    TopStart,
    /// Above, aligned to the right edge.
    TopEnd,
    /// Right, aligned to the top edge.
    RightStart,
    /// Left, aligned to the top edge.
    LeftStart,
}
/// Why an overlay asks to close.
///
/// The application owns the open state and may keep the overlay open. An outside press
/// that dismisses an overlay does not reach the content behind it. A passive popover
/// ([`Overlay::passive`]) is not dismissed by outside presses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DismissReason {
    /// Unprevented Escape.
    Escape,
    /// Pointer press outside the overlay surface.
    OutsidePointer,
    /// Element anchor disappeared, became hidden/inert, or was completely clipped.
    AnchorUnavailable,
    /// An item of a [`menu_popover`] was chosen. Its action runs after this proposal.
    Selected,
}
/// Controlled close proposal; no overlay is removed automatically.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DismissEvent {
    /// Cause of this proposal.
    pub reason: DismissReason,
}
#[derive(Clone)]
pub(crate) struct Properties {
    pub anchor: Option<OverlayAnchor>,
    pub placement: PopoverPlacement,
    pub gap: f32,
    pub margin: f32,
    pub modal: bool,
    pub autofocus: bool,
    pub dismiss: Option<Listener<DismissEvent>>,
    /// Only the surface receives input: what is beneath the rest of the viewport
    /// stays interactive and outside presses are left alone, as for a hover card.
    pub passive: bool,
    /// An element that stays interactive beneath a blocking overlay, such as the menu
    /// bar that opened it, and its current window bounds.
    pub through: Option<(AnchorHandle, Rc<Cell<Bounds>>)>,
    /// Receives the surface's window bounds whenever it is placed.
    pub placed: Option<Rc<Cell<Bounds>>>,
    /// A passive corner overlay, such as a toast: it stacks in its viewport
    /// corner, never takes focus, and leaves outside presses and Escape alone.
    pub corner: Option<crate::ToastPosition>,
    /// A passive drag preview, placed at the pointer.
    pub follow_drag: bool,
}
/// Builder for a popover or modal, from [`popover`] or [`modal`].
///
/// Include it in a view only while it is open, with a stable key. It paints above the
/// window's other content. Theme and event routing still follow the parent that it was
/// added to.
#[must_use]
pub struct Overlay {
    surface: Element,
    props: Properties,
    transition: Option<crate::Transition>,
}
/// Creates a popover beside an element or at a point.
///
/// Point anchors use logical window coordinates. By default the popover sits below the
/// anchor, aligned to its left edge, with a gap of 4 units and a distance of 8 units from
/// the window edges. It takes focus when it opens. The application stores whether it is
/// open:
///
/// ```
/// use rxui::prelude::*;
/// struct Page { anchor: AnchorHandle, open: bool }
/// impl View for Page {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         let mut root = column().child(button("Open")
///             .anchor_handle(self.anchor.clone())
///             .on_click(cx.listener(|s, _, _| s.open = true)));
///         if self.open {
///             root = root.child(popover(self.anchor.clone(), label("Content"))
///                 .key("popover").width(240.)
///                 .on_dismiss(cx.listener(|s, _: &DismissEvent, _| s.open = false)));
///         }
///         root
///     }
/// }
/// ```
pub fn popover(anchor: impl Into<OverlayAnchor>, content: impl IntoElement) -> Overlay {
    Overlay::new(Some(anchor.into()), content, false)
}
/// Creates a modal dialog in the center of the window.
///
/// While it is mounted, the content behind it receives no pointer, keyboard or assistive
/// input, and [`ThemeColor::Scrim`] dims it. Focus stays inside the dialog and returns to
/// the earlier element when the dialog is removed.
///
/// ```
/// use rxui::prelude::*;
/// struct Page { confirm: bool }
/// impl View for Page {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         let mut root = column().child(button("Delete")
///             .on_click(cx.listener(|s, _, _| s.confirm = true)));
///         if self.confirm {
///             root = root.child(modal(column().gap(8.)
///                 .child(label("Delete the file?"))
///                 .child(button("Cancel")
///                     .on_click(cx.listener(|s, _, _| s.confirm = false))))
///                 .key("confirm")
///                 .accessibility_label("Delete the file?")
///                 .on_dismiss(cx.listener(|s, _: &DismissEvent, _| s.confirm = false)));
///         }
///         root
///     }
/// }
/// ```
pub fn modal(content: impl IntoElement) -> Overlay {
    Overlay::new(None, content, true)
}
impl Overlay {
    fn new(anchor: Option<OverlayAnchor>, content: impl IntoElement, modal: bool) -> Self {
        Self {
            surface: column()
                .padding(8.)
                .raised(if modal {
                    Elevation::Modal
                } else {
                    Elevation::Popover
                })
                .clip()
                .scroll_y()
                // The surface only holds focus for its scope; its items show focus.
                .paint_style(PaintStyle::new().focus_width(0.))
                .focusable(true)
                .tab_stop(false)
                .focus_scope(FocusScope::Cycle)
                .accessibility_role(if modal {
                    SemanticRole::Dialog
                } else {
                    SemanticRole::Group
                })
                .child(content),
            props: Properties {
                anchor,
                placement: Default::default(),
                gap: 4.,
                margin: 8.,
                modal,
                autofocus: true,
                dismiss: None,
                passive: false,
                through: None,
                placed: None,
                corner: None,
                follow_drag: false,
            },
            transition: None,
        }
    }
    /// A passive overlay showing `surface` in a viewport corner. Corner overlays
    /// of one position stack in description order, the last nearest the corner.
    pub(crate) fn corner(position: crate::ToastPosition, surface: Element) -> Self {
        Self {
            surface,
            props: Properties {
                anchor: None,
                placement: Default::default(),
                gap: 8.,
                margin: 16.,
                modal: false,
                autofocus: false,
                dismiss: None,
                passive: true,
                through: None,
                placed: None,
                corner: Some(position),
                follow_drag: false,
            },
            transition: None,
        }
    }
    /// Leaves the window behind a popover interactive, as for a completion list or a
    /// hover card. Input outside the surface goes to what is there, and a press
    /// outside proposes no dismissal. Escape and an unavailable anchor still do.
    /// Add `.autofocus(false)` to keep the focus where it is.
    pub fn passive(mut self) -> Self {
        self.props.passive = true;
        self
    }
    /// Keeps `anchor`'s element interactive while this overlay is open.
    pub(crate) fn through(mut self, anchor: AnchorHandle) -> Self {
        self.props.through = Some((anchor, Default::default()));
        self
    }
    /// Publishes the surface's window bounds to `bounds`.
    pub(crate) fn placed(mut self, bounds: Rc<Cell<Bounds>>) -> Self {
        self.props.placed = Some(bounds);
        self
    }
    /// Changes the surface: the element that holds the content and has the padding,
    /// raised paint, focus scope and accessibility role. Use it for a builder that
    /// `Overlay` lacks, such as another role or a listener on the whole popover.
    ///
    /// ```
    /// use rxui::prelude::*;
    /// fn suggestions(anchor: AnchorHandle, words: &[&str]) -> Overlay {
    ///     popover(anchor, column().children(words.iter().copied().map(label)))
    ///         .key("suggestions")
    ///         .passive()
    ///         .autofocus(false)
    ///         .surface(|surface| surface
    ///             .accessibility_role(SemanticRole::ListBox)
    ///             .accessibility_label("Suggestions"))
    /// }
    /// ```
    ///
    /// The overlay owns the surface's position, so set the size with [`Self::width`]
    /// and [`Self::height`] or with minimum and maximum sizes.
    pub fn surface(mut self, configure: impl FnOnce(Element) -> Element) -> Self {
        self.surface = configure(self.surface);
        self
    }
    /// Makes this a drag preview: passive, invisible to pointers and assistive
    /// technology, and placed at the pointer during a drag.
    pub(crate) fn follow_drag(&mut self) {
        self.props.passive = true;
        self.props.follow_drag = true;
        let surface = std::mem::replace(&mut self.surface, column());
        self.surface = surface
            .focusable(false)
            .pointer_events(PointerEvents::None)
            .accessibility_hidden(true);
    }
    /// Receives controlled dismissal proposals. Without a listener outside presses
    /// and Escape still stay within the overlay but do not remove it.
    pub fn on_dismiss(mut self, listener: Listener<DismissEvent>) -> Self {
        Listener::append(&mut self.props.dismiss, listener);
        self
    }
    /// Preferred alignment relative to an anchor.
    pub fn placement(mut self, placement: PopoverPlacement) -> Self {
        self.props.placement = placement;
        self
    }
    /// Distance from the anchor along the placement axis; finite and nonnegative.
    pub fn gap(mut self, gap: f32) -> Self {
        self.props.gap = gap;
        self
    }
    /// Minimum viewport edge margin; finite and nonnegative.
    pub fn viewport_margin(mut self, margin: f32) -> Self {
        self.props.margin = margin;
        self
    }
    /// Whether opening moves focus into the surface (default true). Modal dialogs
    /// always acquire focus even when this is false.
    pub fn autofocus(mut self, value: bool) -> Self {
        self.props.autofocus = value;
        self
    }
    /// Stable overlay identity in its logical sibling scope.
    pub fn key(mut self, key: impl Into<Key>) -> Self {
        self.surface.0.key = Some(key.into());
        self
    }
    /// Requested surface width, constrained to the viewport during layout.
    pub fn width(mut self, width: f32) -> Self {
        self.surface = self.surface.width(width);
        self
    }
    /// Requested surface height, constrained to the viewport during layout.
    pub fn height(mut self, height: f32) -> Self {
        self.surface = self.surface.height(height);
        self
    }
    /// Surface padding.
    pub fn padding(mut self, value: f32) -> Self {
        self.surface = self.surface.padding(value);
        self
    }
    /// Enter/exit motion. The default, [`crate::Transition::Theme`], fades in over
    /// `ThemeMotion::overlay_enter` and out over `ThemeMotion::overlay_exit`, sliding
    /// popovers by `ThemeMotion::overlay_offset`; `Transition::None` snaps. A closing
    /// overlay releases focus, input and semantics immediately and only its visual
    /// lingers while it fades out.
    pub fn transition(mut self, transition: crate::Transition) -> Self {
        self.transition = Some(transition);
        self
    }
    /// Accessible surface name, required for meaningful dialogs.
    pub fn accessibility_label(mut self, label: impl Into<String>) -> Self {
        self.surface = self.surface.accessibility_label(label.into());
        self
    }
}
impl IntoElement for Overlay {
    fn into_element(mut self) -> Element {
        let key = self.surface.0.key.take();
        let mut root = stack().fill_width().fill_height();
        if !self.props.passive {
            root = root.pointer_events(PointerEvents::Block);
        }
        if self.props.modal {
            root = root.background(ThemeColor::Scrim);
        }
        root.0.key = key;
        if let Some(transition) = self.transition {
            root = root.transition(transition);
        }
        root.0.input.get_or_insert_with(Default::default).overlay = Some(Box::new(self.props));
        root.child(self.surface)
    }
}
impl Element {
    /// Binds geometry used by an anchored popover. Does not make the element
    /// focusable or change its input/paint behavior.
    pub fn anchor_handle(mut self, handle: AnchorHandle) -> Self {
        self.0.input.get_or_insert_with(Default::default).anchor = Some(handle);
        self
    }
}
