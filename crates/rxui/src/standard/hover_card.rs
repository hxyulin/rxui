//! Delayed popups that follow hover and keyboard focus: hover cards, and the
//! tooltips built on them.
use super::{callback, local};
use crate::{
    AccessibilityHandle, AnchorHandle, AppContext, Bounds, DismissEvent, Dispatch, Element, Entity,
    FocusEvent, FocusScope, HoverEvent, IntoElement, Key, KeyInput, KeyboardKey, Overlay,
    OverlayAnchor, PointerButton, PointerInput, PopoverPlacement, ViewContext, WheelInput, popover,
    stack,
};
use std::{cell::RefCell, time::Duration};
use taffy::prelude::{AlignItems, Dimension};

/// Time the pointer or keyboard focus rests on a target before its [`tooltip`] or
/// [`hover_card`] appears.
///
/// [`tooltip`]: crate::tooltip
pub const HOVER_OPEN_DELAY: Duration = Duration::from_millis(600);
/// Time a [`hover_card`] stays after the pointer leaves its target, so the pointer can
/// cross the gap into the card.
///
/// Tooltips close at once.
pub const HOVER_CLOSE_DELAY: Duration = Duration::from_millis(300);

/// A part of an element with its own [`hover_card_at`]: an identity and its
/// rectangle in logical units from the element's border-box origin.
#[derive(Clone, Debug, PartialEq)]
pub struct HoverArea {
    /// Identity within the element. The card stays open while it is unchanged.
    pub key: Key,
    /// Rectangle the card is placed against.
    pub bounds: Bounds,
}

/// What a card describes.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Target {
    Element,
    Area(HoverArea),
}
impl Target {
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Element, Self::Element) => true,
            (Self::Area(a), Self::Area(b)) => a.key == b.key,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// Closes at once and on any key, and never holds the pointer or focus.
    Tooltip,
    /// Stays open while the pointer or focus is inside it.
    Card,
    /// A card for one area of the target at a time.
    AreaCard,
}

/// Placement-local hover state of one tooltip or card.
#[derive(Default)]
pub(crate) struct HoverState {
    /// The pointer is over the target or its card.
    hovered: bool,
    area: Option<HoverArea>,
    in_card: bool,
    focused: bool,
    keyboard_focused: bool,
    card_focused: bool,
    /// Hidden by a press, key or Escape until a fresh hover or focus entry.
    suppressed: bool,
    timing: RefCell<Timing>,
}
/// Progress toward the wanted target, advanced while the owner is evaluated.
#[derive(Default)]
struct Timing {
    shown: Option<Target>,
    wanted: Option<Target>,
    /// First fresh frame time that wanted something other than what is shown.
    since: Option<Duration>,
}
impl HoverState {
    fn active(&self) -> bool {
        self.hovered || self.keyboard_focused
    }
    fn reset(&mut self) {
        *self.timing.get_mut() = Timing::default();
    }
    /// Hides the popup until a fresh entry. Returns whether that changes anything.
    fn suppress(&mut self) -> bool {
        self.reset();
        !std::mem::replace(&mut self.suppressed, true)
    }
    fn wanted(&self, kind: Kind) -> Option<Target> {
        if self.suppressed {
            return None;
        }
        if self.in_card || self.card_focused {
            let shown = &self.timing.borrow().shown;
            if shown.is_some() {
                return shown.clone();
            }
        }
        if kind == Kind::AreaCard {
            self.area.clone().map(Target::Area)
        } else {
            self.active().then_some(Target::Element)
        }
    }
    /// The target to show now. While a delay runs this requests one evaluation at
    /// its deadline; otherwise it requests nothing.
    fn advance<T>(&self, kind: Kind, cx: &ViewContext<'_, T>) -> Option<Target> {
        let wanted = self.wanted(kind);
        let mut timing = self.timing.borrow_mut();
        let t = &mut *timing;
        let same = |a: &Option<Target>, b: &Option<Target>| match (a, b) {
            (Some(a), Some(b)) => a.same(b),
            (None, None) => true,
            _ => false,
        };
        if !same(&t.wanted, &wanted) {
            t.since = None;
        }
        t.wanted = wanted;
        if same(&t.shown, &t.wanted) || (kind == Kind::Tooltip && t.wanted.is_none()) {
            t.shown = t.wanted.clone();
            t.since = None;
            return t.shown.clone();
        }
        let delay = if t.shown.is_some() {
            HOVER_CLOSE_DELAY
        } else {
            HOVER_OPEN_DELAY
        };
        let now = cx.frame_time();
        let since = match t.since {
            Some(since) => since,
            // The event arrived after the last frame, whose time is stale by now.
            None if !cx.frame_fresh() => {
                cx.request_animation_frame();
                return t.shown.clone();
            }
            None => *t.since.insert(now),
        };
        if now.saturating_sub(since) >= delay {
            t.shown = t.wanted.clone();
            t.since = None;
        } else {
            cx.request_wakeup_at(since.saturating_add(delay));
        }
        t.shown.clone()
    }
}

fn update(
    state: &Entity<HoverState>,
    cx: &mut AppContext<'_>,
    f: impl FnOnce(&mut HoverState) -> bool,
) -> Result<Dispatch, crate::AccessError> {
    state.try_update(cx, |s, cx| {
        if f(s) {
            Dispatch::Handled
        } else {
            cx.unchanged();
            Dispatch::Unchanged
        }
    })
}

/// A target with the listeners that drive its popup, and what to show now.
pub(super) struct Hover {
    pub root: Element,
    pub anchor: AnchorHandle,
    pub shown: Option<Target>,
    pub state: Entity<HoverState>,
}
/// Wraps `target`, giving the wrapper its place in the parent layout.
#[track_caller]
pub(super) fn hover<T>(cx: &ViewContext<'_, T>, mut target: Element, kind: Kind) -> Hover {
    let state: Entity<HoverState> = local(cx, target.0.key.clone());
    let shown = state.read(cx).advance(kind, cx);
    let anchor = AnchorHandle::new();
    let mut root = wrap(&mut target).anchor_handle(anchor.clone());
    let hover = state.clone();
    root = root.on_hover(callback(move |event: &HoverEvent, cx| {
        update(&hover, cx, |s| {
            let active = s.active();
            let rearm = event.hovered && s.suppressed;
            let changed = s.hovered != event.hovered || rearm;
            s.hovered = event.hovered;
            if !s.hovered {
                s.area = None;
            }
            if active != s.active() || rearm {
                s.suppressed = false;
            }
            changed
        })
    }));
    let focus = state.clone();
    root = root.on_focus_change(callback(move |event: &FocusEvent, cx| {
        update(&focus, cx, |s| {
            let active = s.active();
            let fresh = event.focused && !s.focused;
            // A key on a pointer-focused control dismisses its hover popup;
            // changing modality alone must not turn that into keyboard entry.
            let focused = event.focused && event.keyboard && (fresh || s.keyboard_focused);
            let changed = s.focused != event.focused || s.keyboard_focused != focused;
            s.focused = event.focused;
            s.keyboard_focused = focused;
            if changed && (!s.active() || (!active || event.keyboard) && fresh) {
                s.suppressed = false;
            }
            changed
        })
    }));
    let press = state.clone();
    root = root.on_pointer_down_capture(callback(move |_: &PointerInput, cx| {
        update(&press, cx, |s| {
            if s.in_card || !s.active() {
                return false;
            }
            s.suppress()
        })
    }));
    let key = state.clone();
    root = root.on_key_down_capture(callback(move |input: &KeyInput, cx| {
        update(&key, cx, |s| {
            // Tab reaches a card's content, and modifiers alone type nothing.
            let ignored = kind != Kind::Tooltip
                && (s.card_focused
                    || matches!(
                        input.event.key,
                        KeyboardKey::Tab
                            | KeyboardKey::Shift
                            | KeyboardKey::Control
                            | KeyboardKey::Alt
                            | KeyboardKey::Super
                            | KeyboardKey::Meta
                    ));
            !ignored && s.suppress()
        })
    }));
    Hover {
        root: root.child(target),
        anchor,
        shown,
        state,
    }
}

/// The popup itself, dismissed by Escape or when its anchor becomes unavailable.
pub(super) fn popup(
    state: &Entity<HoverState>,
    anchor: impl Into<OverlayAnchor>,
    content: Element,
) -> Overlay {
    let dismiss = state.clone();
    popover(anchor, content)
        .passive()
        .autofocus(false)
        .on_dismiss(callback(move |_: &DismissEvent, cx| {
            update(&dismiss, cx, HoverState::suppress)
        }))
}

/// The open card passed to a [`hover_card`]'s content, for links and buttons that
/// close it.
#[derive(Clone)]
pub struct OpenCard(Entity<HoverState>);
impl OpenCard {
    /// Closes the card until the pointer or keyboard focus enters its target again.
    pub fn close(&self, cx: &mut AppContext<'_>) {
        self.0.update(cx, |s, _| {
            s.suppress();
        });
    }
}

/// A target with a card; see [`hover_card`] and [`hover_card_at`].
#[must_use = "attach the target to a parent or return it from View::view"]
pub struct HoverCard {
    root: Element,
    card: Option<Overlay>,
    label: Option<String>,
    /// The target, which names a card without a label.
    target: Option<AccessibilityHandle>,
}
impl HoverCard {
    /// Stable identity within the parent's sibling scope.
    pub fn key(mut self, key: impl Into<Key>) -> Self {
        self.root.0.key = Some(key.into());
        self
    }
    /// Preferred alignment, below the target by default. It flips and clamps like a
    /// popover's.
    pub fn placement(mut self, placement: PopoverPlacement) -> Self {
        self.card = self.card.map(|c| c.placement(placement));
        self
    }
    /// Accessible name of the card's Group. The target names a [`hover_card`] by
    /// default; a [`hover_card_at`] needs one.
    pub fn accessibility_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}
impl IntoElement for HoverCard {
    fn into_element(self) -> Element {
        let Some(card) = self.card else {
            return self.root;
        };
        let card = card.surface(|surface| match (self.label, self.target) {
            (Some(label), _) => surface.accessibility_label(label),
            (None, Some(target)) => surface.accessibility_labelled_by(target),
            (None, None) => surface,
        });
        self.root.child(card)
    }
}

/// Wraps `target` with a card of arbitrary content that the pointer can enter, such
/// as type information, diagnostics or signal details.
///
/// The card appears once the pointer, or keyboard focus, has rested on the target
/// for [`HOVER_OPEN_DELAY`], and closes [`HOVER_CLOSE_DELAY`] after both have left
/// the target and the card. It stays open while the pointer or focus is inside it,
/// so its content can scroll, hold [selectable](Element::selectable) text and
/// contain links and controls. Tab moves from the target into the card. A press or
/// key on the target closes it, as do Escape and scrolling the target out of view;
/// Escape inside the card returns focus to the target. Presses outside the card
/// reach what they hit.
///
/// `content` runs only while the card is open. It receives the [`OpenCard`], so a
/// link can close the card it is in. Content that loads can be a component that
/// starts its work in [`ViewContext::on_mount`].
///
/// The target publishes the open card as the element it controls. Hover alone does
/// not reach every user, so give the target an `accessibility_description` when the
/// card holds something it does not say. Like [`tooltip`](crate::tooltip), the
/// wrapper takes over the target's flex-item properties, and targets built in a
/// loop need keys.
///
/// ```
/// use rxui::prelude::*;
/// struct Signal { rpm: f32 }
/// impl View for Signal {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         hover_card(cx, button("motor.speed"), |_| {
///             column().width(240.).gap(4.)
///                 .child(label("motor.speed").text_role(TextRole::Subheading))
///                 .child(label(format!("{} rpm", self.rpm)).selectable(true))
///         })
///     }
/// }
/// ```
#[track_caller]
pub fn hover_card<T, E: IntoElement>(
    cx: &ViewContext<'_, T>,
    target: impl IntoElement,
    content: impl FnOnce(&OpenCard) -> E,
) -> HoverCard {
    let mut target = target.into_element();
    let handle = target
        .0
        .semantics
        .get_or_insert_with(Default::default)
        .handle
        .get_or_insert_with(Default::default)
        .clone();
    let controls = AccessibilityHandle::new();
    let semantics = target.0.semantics.get_or_insert_with(Default::default);
    if semantics.controls.is_none() {
        semantics.controls = Some(controls.clone());
    }
    let hover = hover(cx, target, Kind::Card);
    let card = hover
        .shown
        .map(|_| card(&hover.state, hover.anchor, controls, content));
    HoverCard {
        root: hover.root,
        card,
        label: None,
        target: Some(handle),
    }
}

/// Like [`hover_card`], for parts of one element, such as the tokens of an editor or
/// the points of a chart.
///
/// `hit` finds the [`HoverArea`] under a pointer position in logical units from the
/// target's border-box origin. It runs on pointer motion over the target, not while
/// a button is held, and must be cheap. `content` receives the key of the area to
/// describe. The card is placed against that area. Moving to another area keeps the
/// card for [`HOVER_CLOSE_DELAY`], so the pointer can cross neighboring areas on
/// its way in, then shows the new area's. Scrolling the target closes it.
///
/// Areas have no keyboard focus. For keyboard access, let a command open a
/// [`popover`] with the same content at
/// [`OverlayAnchor::Area`], for example for the token at the caret.
///
/// ```
/// use rxui::{Bounds, HoverArea, prelude::*};
/// struct Chart { points: Vec<[f32; 2]> }
/// impl View for Chart {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         let plot = column().key("plot").size(400., 200.);
///         hover_card_at(cx, plot, |chart, [x, y]| {
///             let near = |p: &[f32; 2]| (p[0] - x).hypot(p[1] - y) < 6.;
///             let index = chart.points.iter().position(near)?;
///             let [x, y] = chart.points[index];
///             Some(HoverArea {
///                 key: index.into(),
///                 bounds: Bounds { x: x - 3., y: y - 3., width: 6., height: 6. },
///             })
///         }, |key, _| label(format!("Point {key:?}")))
///         .accessibility_label("Point")
///     }
/// }
/// ```
#[track_caller]
pub fn hover_card_at<T: 'static, E: IntoElement>(
    cx: &ViewContext<'_, T>,
    target: impl IntoElement,
    hit: impl Fn(&T, [f32; 2]) -> Option<HoverArea> + 'static,
    content: impl FnOnce(&Key, &OpenCard) -> E,
) -> HoverCard {
    let hover = hover(cx, target.into_element(), Kind::AreaCard);
    let motion = hover.state.clone();
    let wheel = hover.state.clone();
    let root = hover
        .root
        .on_pointer_move_capture(cx.listener(move |view: &mut T, e: &PointerInput, cx| {
            // Hit testing leaves the view as it was; the state invalidates it.
            cx.unchanged();
            let held = [
                PointerButton::Primary,
                PointerButton::Secondary,
                PointerButton::Middle,
            ]
            .iter()
            .any(|b| e.buttons.contains(*b));
            if held || motion.read(cx).in_card {
                return;
            }
            let area = hit(view, e.local_position);
            if motion.read(cx).area == area {
                return;
            }
            motion.update(cx, |s, _| {
                if s.area.as_ref().map(|a| &a.key) != area.as_ref().map(|a| &a.key) {
                    s.suppressed = false;
                }
                s.area = area;
            });
        }))
        .on_wheel(callback(move |_: &WheelInput, cx| {
            update(&wheel, cx, |s| {
                if s.in_card || s.area.is_none() {
                    return false;
                }
                // The content moved under the pointer; the next motion finds it.
                s.area = None;
                s.reset();
                true
            })
        }));
    let card = hover.shown.and_then(|shown| match shown {
        Target::Area(area) => {
            let anchor = OverlayAnchor::Area(hover.anchor, area.bounds);
            let handle = AccessibilityHandle::new();
            Some(card(&hover.state, anchor, handle, |open| {
                content(&area.key, open)
            }))
        }
        Target::Element => None,
    });
    HoverCard {
        root,
        card,
        label: None,
        target: None,
    }
}

fn card<E: IntoElement>(
    state: &Entity<HoverState>,
    anchor: impl Into<OverlayAnchor>,
    handle: AccessibilityHandle,
    content: impl FnOnce(&OpenCard) -> E,
) -> Overlay {
    let (hover, focus) = (state.clone(), state.clone());
    let content = content(&OpenCard(state.clone())).into_element();
    popup(state, anchor, content)
        .key("hover-card")
        .surface(|surface| {
            surface
                .focus_scope(FocusScope::Group)
                .accessibility_handle(handle)
                .on_hover(callback(move |event: &HoverEvent, cx| {
                    update(&hover, cx, |s| {
                        std::mem::replace(&mut s.in_card, event.hovered) != event.hovered
                    })
                }))
                .on_focus_change(callback(move |event: &FocusEvent, cx| {
                    update(&focus, cx, |s| {
                        std::mem::replace(&mut s.card_focused, event.focused) != event.focused
                    })
                }))
        })
}

/// A wrapper that takes over `target`'s flex/grid item properties, leaving the
/// target to fill it.
pub(super) fn wrap(target: &mut Element) -> Element {
    let mut wrapper = stack()
        .align_items(AlignItems::STRETCH)
        .justify_items(AlignItems::STRETCH);
    let (w, t) = (&mut wrapper.0.style, &mut target.0.style);
    w.flex_grow = t.flex_grow;
    w.flex_shrink = t.flex_shrink;
    w.flex_basis = std::mem::replace(&mut t.flex_basis, Dimension::auto());
    w.align_self = t.align_self.take();
    w.justify_self = t.justify_self.take();
    w.margin = std::mem::replace(&mut t.margin, taffy::Rect::zero());
    w.position = std::mem::replace(&mut t.position, taffy::Position::Relative);
    w.inset = std::mem::replace(&mut t.inset, taffy::Rect::auto());
    w.grid_row = std::mem::take(&mut t.grid_row);
    w.grid_column = std::mem::take(&mut t.grid_column);
    for (outer, inner) in [
        (&mut w.size.width, &mut t.size.width),
        (&mut w.size.height, &mut t.size.height),
    ] {
        if inner.into_raw().tag() == taffy::CompactLength::PERCENT_TAG {
            *outer = *inner;
            *inner = Dimension::percent(1.);
        }
    }
    wrapper
}
