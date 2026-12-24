//! Hover tooltips: hover cards that hold one line of text and no input.
use super::hover_card::{Kind, hover, popup};
use crate::{Element, IntoElement, PointerEvents, ThemeColor, ViewContext, label};

/// Wraps `target` with a hover and keyboard-focus tooltip showing `text`.
///
/// The tooltip appears after the pointer rests on the target for
/// [`HOVER_OPEN_DELAY`](crate::HOVER_OPEN_DELAY) (also after keyboard focus enters its subtree). It hides
/// when neither hover nor keyboard focus remains, on any press or key
/// press inside the target, on Escape, and when the target is hidden or scrolled
/// away. It never takes focus, is transparent to pointer input and does not
/// consume outside presses, so it cannot block the control it describes. The text
/// is also published as the target's accessible description (unless it already
/// has one), which is how keyboard and assistive users receive it; the popover
/// itself is hidden from assistive technology.
///
/// The wrapper takes over the target's flex-item properties (grow, shrink,
/// basis, alignment, margins, insets, grid placement and percentage sizes), so the
/// target keeps its place in the parent layout. While the delay runs the owning
/// view requests one deadline after a fresh entry frame. Hover and focus state is
/// placement-local and keyed by call site and the target's key, so tooltips built
/// in a loop should have keyed targets. Updating text preserves the current delay
/// and visibility.
///
/// ```
/// use rxui::prelude::*;
/// struct Toolbar;
/// impl View for Toolbar {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         row().gap(4.)
///             .child(tooltip(cx, button("Save").key("save"), "Save the document (Ctrl+S)"))
///             .child(tooltip(cx, button("Open").key("open"), "Open a document"))
///     }
/// }
/// ```
#[track_caller]
pub fn tooltip<T>(
    cx: &ViewContext<'_, T>,
    target: impl IntoElement,
    text: impl Into<String>,
) -> Element {
    let mut target = target.into_element();
    let text = text.into();
    let semantics = target.0.semantics.get_or_insert_with(Default::default);
    if semantics.description.is_none() {
        semantics.description = Some(text.as_str().into());
    }
    let hover = hover(cx, target, Kind::Tooltip);
    if hover.shown.is_none() {
        return hover.root;
    }
    let content = label(text)
        .color(ThemeColor::Text)
        .text_role(crate::TextRole::Caption);
    hover.root.child(
        popup(&hover.state, hover.anchor, content)
            .key("tooltip")
            .padding(6.)
            .surface(|surface| surface.focusable(false))
            .into_element()
            .pointer_events(PointerEvents::None)
            .accessibility_hidden(true),
    )
}
