//! The boxes that layout computes. Taffy's algorithms run over them, except where
//! [`simple`] places the children itself.
use crate::ElementId;
use taffy::{prelude::*, *};

/// Measures a box without children.
pub(crate) type MeasureLeaf<'a> = dyn FnMut(LayoutInput, ElementId, &Style) -> LayoutOutput + 'a;

struct Item {
    style: Style,
    element: ElementId,
    cache: Cache,
    layout: Layout,
    /// Whether something that positions depend on changed in this box or in one inside it
    /// since [`LayoutTree::set_placed`]. The boxes around a moved box are moved too.
    moved: bool,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    /// Descendants out of flow that Taffy places in this box.
    hoisted: Vec<NodeId>,
    /// Whether one side of this leaf follows from the other, as in an image.
    proportional: bool,
    /// The answer of [`View::steady`], kept as long as `cache`.
    steady: Option<bool>,
}

/// Boxes with their styles, parents and results. An id is valid until [`Self::remove`];
/// using it later panics or names a newer box.
#[derive(Default)]
pub(crate) struct LayoutTree {
    items: Vec<Option<Item>>,
    free: Vec<usize>,
}

impl LayoutTree {
    fn item(&self, id: NodeId) -> &Item {
        self.items[usize::from(id)]
            .as_ref()
            .expect("live layout box")
    }
    fn item_mut(&mut self, id: NodeId) -> &mut Item {
        self.items[usize::from(id)]
            .as_mut()
            .expect("live layout box")
    }
    /// Adds a box. `proportional` says that, without children, one side of it can follow
    /// from the other.
    pub fn insert(&mut self, style: Style, element: ElementId, proportional: bool) -> NodeId {
        let item = Some(Item {
            style,
            element,
            cache: Cache::new(),
            layout: Layout::new(),
            moved: true,
            parent: None,
            children: Vec::new(),
            hoisted: Vec::new(),
            proportional,
            steady: None,
        });
        let index = match self.free.pop() {
            Some(index) => {
                self.items[index] = item;
                index
            }
            None => {
                self.items.push(item);
                self.items.len() - 1
            }
        };
        index.into()
    }
    /// Removes a box. Its children stay, without a parent.
    pub fn remove(&mut self, id: NodeId) {
        if let Some(parent) = self.item(id).parent {
            self.item_mut(parent).children.retain(|child| *child != id);
            self.mark_dirty(parent);
        }
        for child in std::mem::take(&mut self.item_mut(id).children) {
            self.item_mut(child).parent = None;
        }
        self.items[usize::from(id)] = None;
        self.free.push(id.into());
    }
    pub fn style(&self, id: NodeId) -> &Style {
        &self.item(id).style
    }
    pub fn set_style(&mut self, id: NodeId, style: Style) {
        self.item_mut(id).style = style;
        self.mark_dirty(id);
        self.mark_moved(id);
    }
    pub fn layout(&self, id: NodeId) -> &Layout {
        &self.item(id).layout
    }
    fn set_layout(&mut self, id: NodeId, layout: Layout) {
        let item = self.item_mut(id);
        if item.moved {
            item.layout = layout;
        } else if item.layout != layout {
            item.layout = layout;
            self.mark_moved(id);
        }
    }
    /// Whether positions in this box may differ from those at [`Self::set_placed`], even
    /// if the box itself did not move.
    pub fn moved(&self, id: NodeId) -> bool {
        self.item(id).moved
    }
    /// Records that positions in this box follow its layout. Those inside it come first.
    pub fn set_placed(&mut self, id: NodeId) {
        self.item_mut(id).moved = false;
    }
    /// Asks for new positions in a box, which its layout does not call for by itself.
    pub fn mark_moved(&mut self, id: NodeId) {
        let mut next = Some(id);
        while let Some(id) = next {
            let item = self.item_mut(id);
            if item.moved {
                break;
            }
            item.moved = true;
            next = item.parent;
        }
    }
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.item(id).parent
    }
    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.item(id).children
    }
    /// Replaces the children. A child that has another parent moves.
    pub fn set_children(&mut self, id: NodeId, children: &[NodeId]) {
        for child in std::mem::take(&mut self.item_mut(id).children) {
            self.item_mut(child).parent = None;
        }
        for &child in children {
            if let Some(old) = self.item_mut(child).parent.replace(id)
                && old != id
            {
                self.item_mut(old).children.retain(|other| *other != child);
                self.mark_dirty(old);
            }
        }
        self.item_mut(id).children = children.to_vec();
        self.mark_dirty(id);
        self.mark_moved(id);
    }
    /// Whether the next [`Self::compute`] must visit this box.
    pub fn dirty(&self, id: NodeId) -> bool {
        self.item(id).cache.is_empty()
    }
    /// Drops the answers of a box and of every box around it.
    pub fn mark_dirty(&mut self, id: NodeId) {
        let mut next = Some(id);
        while let Some(id) = next {
            let item = self.item_mut(id);
            // A box has answers only while the boxes around it do.
            if item.cache.is_empty() {
                break;
            }
            item.cache.clear();
            item.steady = None;
            next = item.parent;
        }
    }
    /// Lays out a root and the boxes in it.
    ///
    /// Taffy 0.17 can reuse a stale size after a resize, so elements are rarely misplaced
    /// until their own layout changes. Its cache ignores the parent's height for some sizes
    /// (<https://github.com/DioxusLabs/taffy/issues/1499>) and the sign of a parent size
    /// below zero (avoided by <https://github.com/DioxusLabs/taffy/pull/1532>).
    pub fn compute(
        &mut self,
        root: NodeId,
        available: Size<AvailableSpace>,
        measure: &mut MeasureLeaf<'_>,
    ) {
        let mut view = View {
            tree: self,
            measure,
        };
        compute_root_layout(&mut view, root, available);
    }
}

/// What Taffy's algorithms run over.
struct View<'a, 'm> {
    tree: &'a mut LayoutTree,
    measure: &'a mut MeasureLeaf<'m>,
}

impl View<'_, '_> {
    /// Whether a box never needs more room when it gets less. An image in a column that
    /// shrinks can: a smaller height gives it another width.
    fn steady(&mut self, id: NodeId) -> bool {
        let item = self.tree.item(id);
        if let Some(steady) = item.steady {
            return steady;
        }
        let steady = !item.proportional
            && item.style.display == Display::Flex
            && item.style.flex_wrap == FlexWrap::NoWrap
            && plain(&item.style).is_some()
            && (0..self.child_count(id)).all(|index| self.steady(self.get_child_id(id, index)));
        self.tree.item_mut(id).steady = Some(steady);
        steady
    }
}

impl TraversePartialTree for View<'_, '_> {
    type ChildIter<'a>
        = std::iter::Copied<std::slice::Iter<'a, NodeId>>
    where
        Self: 'a;
    fn child_ids(&self, id: NodeId) -> Self::ChildIter<'_> {
        self.tree.children(id).iter().copied()
    }
    fn child_count(&self, id: NodeId) -> usize {
        self.tree.children(id).len()
    }
    fn get_child_id(&self, id: NodeId, index: usize) -> NodeId {
        self.tree.children(id)[index]
    }
}
impl TraverseTree for View<'_, '_> {}
impl CacheTree for View<'_, '_> {
    fn cache_get(&self, id: NodeId, input: &LayoutInput) -> Option<LayoutOutput> {
        self.tree.item(id).cache.get(input)
    }
    fn cache_store(&mut self, id: NodeId, input: &LayoutInput, output: LayoutOutput) {
        self.tree.item_mut(id).cache.store(input, output);
    }
    fn cache_clear(&mut self, id: NodeId) {
        let item = self.tree.item_mut(id);
        item.cache.clear();
        item.steady = None;
    }
}
impl LayoutPartialTree for View<'_, '_> {
    type CoreContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type CustomIdent = String;
    fn get_core_container_style(&self, id: NodeId) -> &Style {
        self.tree.style(id)
    }
    fn set_unrounded_layout(&mut self, id: NodeId, layout: &Layout) {
        self.tree.set_layout(id, *layout);
    }
    fn compute_child_layout(&mut self, id: NodeId, input: LayoutInput) -> LayoutOutput {
        if input.run_mode == RunMode::PerformHiddenLayout {
            self.tree.set_layout(id, Layout::with_order(0));
            return compute_hidden_layout(self, id);
        }
        compute_cached_layout(self, id, input, |view, id, input| {
            let item = view.tree.item(id);
            let mut output = match item.style.display {
                Display::None => compute_hidden_layout(view, id),
                _ if item.children.is_empty() => (view.measure)(input, item.element, &item.style),
                Display::Grid => compute_grid_layout(view, id, input),
                // Another crate can turn on Taffy's block layout, which adds variants.
                // RXUI lays those out as `Flex`.
                _ => match simple(view, id, input) {
                    // No child is out of flow, so nothing is left to place.
                    Some(output) => return output,
                    None => compute_flexbox_layout(view, id, input),
                },
            };
            if input.run_mode == RunMode::PerformLayout {
                compute_oof_layout(view, id, &mut output);
            }
            output
        })
    }
}
impl LayoutContainingBlock for View<'_, '_> {
    type OofItemStyle<'a>
        = &'a Style
    where
        Self: 'a;
    fn get_oof_item_style(&self, id: NodeId) -> &Style {
        self.tree.style(id)
    }
    fn clear_hoisted_children(&mut self, id: NodeId) {
        self.tree.item_mut(id).hoisted.clear();
    }
    fn add_hoisted_children(&mut self, id: NodeId, hoisted: &[NodeId]) {
        self.tree.item_mut(id).hoisted.extend_from_slice(hoisted);
    }
}
impl LayoutFlexboxContainer for View<'_, '_> {
    type FlexboxContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type FlexboxItemStyle<'a>
        = &'a Style
    where
        Self: 'a;
    fn get_flexbox_container_style(&self, id: NodeId) -> &Style {
        self.tree.style(id)
    }
    fn get_flexbox_child_style(&self, id: NodeId) -> &Style {
        self.tree.style(id)
    }
}
impl LayoutGridContainer for View<'_, '_> {
    type GridContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type GridItemStyle<'a>
        = &'a Style
    where
        Self: 'a;
    fn get_grid_container_style(&self, id: NodeId) -> &Style {
        self.tree.style(id)
    }
    fn get_grid_child_style(&self, id: NodeId) -> &Style {
        self.tree.style(id)
    }
}

/// A length in points; `None` for a percentage, a keyword or an expression.
fn points(raw: CompactLength) -> Option<f32> {
    (raw.tag() == CompactLength::LENGTH_TAG).then(|| raw.value())
}
fn edges(rect: Rect<LengthPercentage>) -> Option<Rect<f32>> {
    Some(Rect {
        left: points(rect.left.into_raw())?,
        right: points(rect.right.into_raw())?,
        top: points(rect.top.into_raw())?,
        bottom: points(rect.bottom.into_raw())?,
    })
}
/// `Some(None)` for an automatic size; `None` for one that is not in points.
fn dimension(value: Dimension) -> Option<Option<f32>> {
    if value.is_auto() {
        Some(None)
    } else {
        points(value.into_raw()).map(Some)
    }
}
/// The sizes and insets of a box whose own size depends on nothing else.
struct Plain {
    size: [Option<f32>; 2],
    padding: Rect<f32>,
    border: Rect<f32>,
    /// Padding and border along each axis.
    inset: [f32; 2],
}
fn plain(style: &Style) -> Option<Plain> {
    let default = &Style::<String>::DEFAULT;
    if style.min_size != default.min_size
        || style.max_size != default.max_size
        || style.aspect_ratio.is_some()
        || style.box_sizing != default.box_sizing
        || style.overflow != default.overflow
        || style.direction != default.direction
        || style.contain != default.contain
    {
        return None;
    }
    let (padding, border) = (edges(style.padding)?, edges(style.border)?);
    let inset = (padding + border).sum_axes();
    Some(Plain {
        size: [dimension(style.size.width)?, dimension(style.size.height)?],
        padding,
        border,
        inset: [inset.width, inset.height],
    })
}
/// A size from its length along a row or column and its breadth across it.
fn sides<T>(row: bool, along: T, across: T) -> Size<T> {
    let (width, height) = if row {
        (along, across)
    } else {
        (across, along)
    };
    Size { width, height }
}
/// Where a child sits across the row or column.
#[derive(Clone, Copy, PartialEq)]
enum Across {
    Stretch,
    Start,
    Center,
}
impl Across {
    fn new(align: AlignItems) -> Option<Self> {
        match align {
            AlignItems::NORMAL | AlignItems::STRETCH => Some(Self::Stretch),
            AlignItems::START | AlignItems::FLEX_START => Some(Self::Start),
            AlignItems::CENTER => Some(Self::Center),
            _ => None,
        }
    }
}
struct Child {
    id: NodeId,
    plain: Plain,
    across: Across,
    size: [f32; 2],
}

/// Lays out a row or a column whose children keep their natural size, or returns `None`
/// to leave it to Taffy.
///
/// Such a row needs no wrapping, growing or shrinking, so it needs fewer measurements
/// than Taffy makes: mostly no smallest sizes, and no second round for the container.
/// The measurements that remain are the ones Taffy makes, with the same inputs. Labels
/// that wrap and images that keep their proportions depend on those. A box that is not
/// [`steady`](View::steady) is also measured at its smallest, because it could need more
/// than its natural size there.
fn simple(view: &mut View<'_, '_>, id: NodeId, input: LayoutInput) -> Option<LayoutOutput> {
    let default = &Style::<String>::DEFAULT;
    let style = view.tree.style(id);
    let main = match style.flex_direction {
        FlexDirection::Row => 0,
        FlexDirection::Column => 1,
        _ => return None,
    };
    let cross = 1 - main;
    if style.flex_wrap != FlexWrap::NoWrap || style.justify_content != default.justify_content {
        return None;
    }
    let own = plain(style)?;
    let inset = own.inset;
    let gap = points([style.gap.width, style.gap.height][main].into_raw())?;
    let align = style.align_items;

    let given = [input.known_dimensions.width, input.known_dimensions.height];
    let known = [0, 1].map(|axis| {
        given[axis].or(own.size[axis]
            .filter(|_| input.sizing_mode == SizingMode::InherentSize)
            .map(|size| size.max(inset[axis])))
    });
    let wants_size = input.run_mode == RunMode::ComputeSize;
    if wants_size
        && let Some(width) = known[0]
        && (known[1].is_some() || input.axis == RequestedAxis::Horizontal)
    {
        return Some(LayoutOutput::from_outer_size(Size {
            width,
            height: known[1].unwrap_or(0.),
        }));
    }
    let inner = [0, 1].map(|axis| known[axis].map(|size| size - inset[axis]));
    if inner.iter().flatten().any(|size| *size < 0.) {
        return None;
    }
    let outer_space = [input.available_space.width, input.available_space.height];
    let space = [0, 1].map(|axis| match (inner[axis], outer_space[axis]) {
        (Some(size), _) => AvailableSpace::Definite(size),
        (None, AvailableSpace::Definite(size)) => {
            AvailableSpace::Definite((size - inset[axis]).max(0.))
        }
        (None, space) => space,
    });
    // The children then give their smallest sizes, not their natural ones.
    if space[main] == AvailableSpace::MinContent {
        return None;
    }

    let mut children = Vec::with_capacity(view.tree.children(id).len());
    for &child in view.tree.children(id) {
        let style = view.tree.style(child);
        if style.display == Display::None
            || style.position.is_out_of_flow()
            || style.inset != default.inset
            || style.margin != default.margin
            || style.flex_grow != 0.
            || !style.flex_basis.is_auto()
        {
            return None;
        }
        children.push(Child {
            id: child,
            plain: plain(style)?,
            across: Across::new(style.align_self.unwrap_or(align))?,
            size: [0.; 2],
        });
    }

    let row = main == 0;
    let along = |size: Size<f32>| [size.width, size.height][main];
    let across = |size: Size<f32>| [size.width, size.height][cross];
    let request = LayoutInput {
        run_mode: RunMode::ComputeSize,
        sizing_mode: SizingMode::ContentSize,
        axis: RequestedAxis::Both,
        known_dimensions: Size::NONE,
        known_dimensions_are_definite: Size {
            width: true,
            height: true,
        },
        parent_size: Size::NONE,
        available_space: Size::MAX_CONTENT,
        vertical_margins_are_collapsible: Line::FALSE,
    };
    let [main_axis, cross_axis] = if row {
        [RequestedAxis::Horizontal, RequestedAxis::Vertical]
    } else {
        [RequestedAxis::Vertical, RequestedAxis::Horizontal]
    };

    // The length of each child.
    let mut content = 0.;
    for child in &mut children {
        let length = match child.plain.size[main] {
            Some(length) => length,
            None => {
                let breadth = child.plain.size[cross].or(match child.across {
                    Across::Stretch => space[cross].into_option(),
                    _ => None,
                });
                let steady = view.steady(child.id);
                let mut length = |space_along| {
                    let input = LayoutInput {
                        axis: main_axis,
                        known_dimensions: sides(row, None, breadth),
                        parent_size: sides(row, None, inner[cross]),
                        available_space: sides(row, space_along, space[cross]),
                        ..request
                    };
                    along(view.compute_child_layout(child.id, input).size)
                };
                let natural = length(AvailableSpace::MaxContent);
                let smallest = (!steady).then(|| length(AvailableSpace::MinContent));
                if smallest.is_some_and(|smallest| smallest > natural) {
                    return None;
                }
                natural
            }
        };
        child.size[main] = length.max(child.plain.inset[main]);
        content += child.size[main];
    }
    content += gap * children.len().saturating_sub(1) as f32;
    if inner[main].is_some_and(|room| content > room) {
        return None;
    }
    let mut size = [0.; 2];
    size[main] = known[main].unwrap_or(content + inset[main]);
    if wants_size && input.axis == main_axis {
        return Some(LayoutOutput::from_outer_size(sides(row, size[main], 0.)));
    }

    // The breadth of each child. A stretched child of a container with a known breadth
    // takes that one.
    let parent_size = sides(row, Some(size[main] - inset[main]), inner[cross]);
    // A height that follows from the content is no base for percentages.
    let definite = |child: &Child| Size {
        width: true,
        height: child.plain.size[1].is_some()
            || if row {
                child.across == Across::Stretch
            } else {
                known[1].is_some()
                    && (given[1].is_none() || input.known_dimensions_are_definite.height)
            },
    };
    let mut line = inner[cross].unwrap_or(0.);
    for child in &mut children {
        let stretches = child.across == Across::Stretch && child.plain.size[cross].is_none();
        if stretches && inner[cross].is_some() {
            continue;
        }
        let breadth = match child.plain.size[cross] {
            Some(breadth) => breadth,
            None => across(
                view.compute_child_layout(
                    child.id,
                    LayoutInput {
                        axis: cross_axis,
                        known_dimensions: sides(row, Some(child.size[main]), None),
                        known_dimensions_are_definite: definite(child),
                        parent_size,
                        available_space: sides(
                            row,
                            AvailableSpace::Definite(size[main]),
                            space[cross],
                        ),
                        ..request
                    },
                )
                .size,
            ),
        };
        child.size[cross] = breadth.max(child.plain.inset[cross]);
        if inner[cross].is_none() {
            line = line.max(child.size[cross]);
        }
    }
    size[cross] = known[cross].unwrap_or(line + inset[cross]);
    let outer = Size {
        width: size[0],
        height: size[1],
    };
    if wants_size {
        return Some(LayoutOutput::from_outer_size(outer));
    }

    let start = [
        own.padding.left + own.border.left,
        own.padding.top + own.border.top,
    ];
    let mut at = start[main];
    let mut baseline = None;
    let mut overflow = Rect::ZERO;
    for (order, child) in children.iter_mut().enumerate() {
        if child.across == Across::Stretch && child.plain.size[cross].is_none() {
            child.size[cross] = line;
        }
        let offset = match child.across {
            Across::Center => (line - child.size[cross]) / 2.,
            _ => 0.,
        };
        let output = view.compute_child_layout(
            child.id,
            LayoutInput {
                run_mode: RunMode::PerformLayout,
                known_dimensions: sides(row, Some(child.size[main]), Some(child.size[cross])),
                known_dimensions_are_definite: definite(child),
                parent_size,
                available_space: outer.map(AvailableSpace::Definite),
                ..request
            },
        );
        // Taffy places a descendant that is out of flow after its container.
        if !output.oof_candidates.is_empty() {
            return None;
        }
        let gap = if order == 0 { 0. } else { gap };
        let place = sides(row, at + gap, start[cross] + offset);
        let location = Point {
            x: place.width,
            y: place.height,
        };
        at += gap + along(output.size);
        baseline.get_or_insert(location.y + output.baselines.first.unwrap_or(output.size.height));

        let content = output.scrollable_overflow_rect.rect();
        let border = child.plain.border;
        let right = output.size.width.max(content.right + border.left);
        let bottom = output.size.height.max(content.bottom + border.top);
        if right > 0. && bottom > 0. {
            let [x, y] = [location.x - own.border.left, location.y - own.border.top];
            overflow = Rect {
                left: overflow.left.min(x + (content.left + border.left).min(0.)),
                top: overflow.top.min(y + (content.top + border.top).min(0.)),
                right: overflow.right.max(x + right),
                bottom: overflow.bottom.max(y + bottom),
            };
        }
        view.set_unrounded_layout(
            child.id,
            &Layout {
                size: output.size,
                location,
                scrollable_overflow_rect: output.scrollable_overflow_rect,
                border,
                padding: child.plain.padding,
                ..Layout::with_order(order as u32)
            },
        );
    }
    let overflow = ScrollableOverflow::new(overflow, Point { x: false, y: false });
    Some(LayoutOutput::from_sizes_and_baselines(
        outer,
        overflow,
        Baselines::from_first(baseline),
    ))
}

#[cfg(test)]
#[path = "layout_tree_tests.rs"]
mod tests;
