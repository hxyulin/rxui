//! Which part of an element its ancestors and the viewport leave visible.
use super::*;

/// Cuts below this logical length are rounding, not clipping.
const TOLERANCE: f32 = 0.5;

/// An interactive element that clipping cuts, as listed by [`Ui::clipped_controls`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ClippedControl {
    /// Element identity, for `Ui::element` and `Ui::semantic_node`.
    pub id: ElementId,
    /// Explicit sibling key, if provided.
    pub key: Option<Key>,
    /// Accessible name, if any.
    pub label: Option<String>,
    /// Border box in logical window units.
    pub bounds: Bounds,
    /// Logical width and height that no scrolling can reveal. An element is out of
    /// reach entirely when one of them equals its size.
    pub hidden: [f32; 2],
}

impl ElementInfo<'_> {
    /// The part of the border box inside the viewport and every clipping ancestor,
    /// or None if nothing is left. Rounded corners, opacity and elements painted on
    /// top are not considered.
    pub fn visible_bounds(&self) -> Option<Bounds> {
        let b = self.bounds.intersection(self.clip_bounds);
        (b.width > 0. && b.height > 0.).then_some(b)
    }
}

impl Ui {
    /// Interactive elements that are partly or fully cut off by an ancestor or the
    /// viewport, in tree order. Content that a scroll area can bring into view is
    /// not listed, even while it is scrolled away.
    ///
    /// Interactive means buttons, inputs, scrollbars, split dividers, links, and
    /// elements that are focusable or have pointer listeners. Disabled controls
    /// count. Inert elements and elements behind a modal do not. Cuts up to half a
    /// logical unit are ignored. Empty before the first preparation.
    pub fn clipped_controls(&self) -> Vec<ClippedControl> {
        if !self.is_prepared() {
            return Vec::new();
        }
        self.order
            .iter()
            .filter(|id| self.interactive(**id))
            .filter_map(|&id| {
                let hidden = self.unreachable(id);
                let node = &self.nodes[&id];
                hidden
                    .iter()
                    .any(|h| *h > TOLERANCE)
                    .then(|| ClippedControl {
                        id,
                        key: node.element.key.clone(),
                        label: self
                            .semantic_node(id)
                            .and_then(|n| n.label.map(str::to_owned)),
                        bounds: node.bounds,
                        hidden,
                    })
            })
            .collect()
    }
    fn interactive(&self, id: ElementId) -> bool {
        let node = &self.nodes[&id];
        let input = node.element.input.as_ref();
        let control = match &node.element.kind {
            ElementKind::Button { .. }
            | ElementKind::TextInput { .. }
            | ElementKind::Scrollbar(_)
            | ElementKind::Splitter(_) => true,
            ElementKind::RichText(rich) => rich.has_links(),
            _ => false,
        };
        node.visible
            && !node.inert
            && self.modal_allows(id)
            && !self.range_unavailable(id)
            && (control
                || input.is_some_and(|p| {
                    p.focusable == Some(true) || p.pointer.iter().any(Option::is_some)
                }))
    }
    /// Scroll areas that cannot scroll and reach outside an ancestor or the
    /// viewport, usually because they grew to the size of their content. The clipped
    /// part of the content is out of reach.
    #[cfg(feature = "devtools")]
    pub(super) fn stuck_scroll_areas(&self) -> Vec<ElementId> {
        let stuck = |id: &ElementId| {
            let node = &self.nodes[id];
            let Some(axes) = node.element.scroll.filter(|_| node.visible) else {
                return false;
            };
            let scrolls = axes.allowed();
            let hidden = self.unreachable(*id);
            let outside = self.outside_ancestors(*id);
            (0..2).any(|axis| {
                scrolls[axis]
                    && node.scroll_range[axis] <= 0.
                    && hidden[axis].max(outside[axis]) > TOLERANCE
            })
        };
        self.order.iter().copied().filter(stuck).collect()
    }
    /// How far an element reaches past the right and bottom edges of the ancestors
    /// that hold it without clipping it.
    #[cfg(feature = "devtools")]
    fn outside_ancestors(&self, id: ElementId) -> [f32; 2] {
        let b = self.nodes[&id].bounds;
        let mut outside = [0_f32; 2];
        let mut current = id;
        while !self.is_overlay(current)
            && self.nodes[&current].element.style.position != taffy::Position::Absolute
            && let Some(parent) = self.nodes[&current].parent
            && !self.nodes[&parent].element.clip
        {
            let p = self.nodes[&parent].bounds;
            outside[0] = outside[0].max(b.x + b.width - p.x - p.width);
            outside[1] = outside[1].max(b.y + b.height - p.y - p.height);
            current = parent;
        }
        outside
    }
    /// Width and height of an element that stay clipped wherever its ancestors scroll.
    fn unreachable(&self, id: ElementId) -> [f32; 2] {
        let b = self.nodes[&id].bounds;
        let mut x = Span::new(b.x, b.width);
        let mut y = Span::new(b.y, b.height);
        let mut current = id;
        // An overlay is placed in the viewport, outside its owner's clips.
        while !self.is_overlay(current)
            && let Some(parent) = self.nodes[&current].parent
        {
            let node = &self.nodes[&parent];
            if node.element.clip {
                let clip = node.descendant_clip_box();
                let [offset, range] = [node.scroll_offset, node.scroll_range];
                x.clip(clip.x, clip.width, offset[0], range[0] - offset[0]);
                y.clip(clip.y, clip.height, offset[1], range[1] - offset[1]);
            }
            current = parent;
        }
        let [width, height] = self.viewport.unwrap_or_default();
        x.clip(0., width, 0., 0.);
        y.clip(0., height, 0., 0.);
        [x.hidden.min(b.width), y.hidden.min(b.height)]
    }
}

/// One axis of an element while its ancestors clip it, innermost first.
struct Span {
    start: f32,
    end: f32,
    hidden: f32,
}
impl Span {
    fn new(start: f32, length: f32) -> Self {
        Self {
            start,
            end: start + length,
            hidden: 0.,
        }
    }
    /// Clips to a box whose content can still move `back` toward its start and
    /// `forward` toward its end, then keeps the part shown after scrolling to it.
    fn clip(&mut self, start: f32, length: f32, back: f32, forward: f32) {
        let end = start + length;
        let before = self.end - self.start;
        self.hidden += (start - self.start - back).max(0.) + (self.end - forward - end).max(0.);
        let shift = if self.start < start {
            (start - self.start).min(back)
        } else {
            -(self.end - end).clamp(0., forward.max(0.))
        };
        self.start = (self.start + shift).clamp(start, end.max(start));
        self.end = (self.end + shift).clamp(start, end.max(start));
        // Nothing shows through an empty or missed box, however far it scrolls.
        if self.end <= self.start {
            self.hidden += before;
        }
    }
}
