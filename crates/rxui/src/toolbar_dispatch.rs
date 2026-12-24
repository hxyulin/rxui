//! Toolbars whose items move into a menu. What fits follows only from the natural
//! sizes of the items and the size of the toolbar, which does not depend on them, so
//! one size always has one result.
use super::*;
use crate::{Axis, Listener};
use taffy::MaybeResolve;

/// How an item takes part when space is short.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ToolbarItem {
    /// Moves into the menu, from the end of the toolbar.
    Moves,
    /// Shown between shown items only.
    Separator,
    Stays,
}
/// Set on the root of a toolbar whose last child, after `items`, opens the menu.
#[derive(Clone)]
pub(crate) struct ToolbarOverflow {
    pub axis: Axis,
    pub items: Vec<ToolbarItem>,
    /// Receives the number of moving items that the toolbar shows.
    pub shown: Listener<usize>,
}
/// Retained state of one such toolbar.
pub(super) struct Fit {
    root: ElementId,
    /// Sizes along the axis from the last layout that had the child in the row.
    natural: IdMap<ElementId, f32>,
    shown: usize,
    published: Option<usize>,
}

/// Which children to show, the menu button last, and how many moving items that is.
fn fit(items: &[ToolbarItem], sizes: &[f32], gap: f32, space: f32) -> (Vec<bool>, usize) {
    let moving = items.iter().filter(|i| **i == ToolbarItem::Moves).count();
    let mut result = (Vec::new(), 0);
    for shown in (0..=moving).rev() {
        let mut left = shown;
        let mut show = vec![false; items.len() + 1];
        let (mut any, mut separator) = (false, None);
        for (index, item) in items.iter().enumerate() {
            match item {
                ToolbarItem::Separator => {
                    separator = any.then_some(index);
                    continue;
                }
                ToolbarItem::Moves if left == 0 => continue,
                ToolbarItem::Moves => left -= 1,
                ToolbarItem::Stays => {}
            }
            show[index] = true;
            any = true;
            if let Some(separator) = separator.take() {
                show[separator] = true;
            }
        }
        show[items.len()] = shown < moving;
        let used = show.iter().zip(sizes).filter(|(show, _)| **show);
        let (count, size) = used.fold((0_u16, 0.), |(n, sum), (_, size)| (n + 1, sum + size));
        let size = size + f32::from(count.saturating_sub(1)) * gap;
        result = (show, shown);
        // Rounding in layout must not hide an item.
        if size <= space + 0.01 {
            break;
        }
    }
    result
}
impl Ui {
    fn toolbar_overflow(&self, id: ElementId) -> Option<&ToolbarOverflow> {
        let input = self.nodes.get(&id)?.element.input.as_ref()?;
        input.toolbar.as_deref()
    }
    /// Keeps the list of overflowing toolbars in step with the description of `id`.
    pub(super) fn register_toolbar(&mut self, id: ElementId) {
        if self.toolbar_overflow(id).is_some() && !self.toolbars.iter().any(|t| t.root == id) {
            self.toolbars.push(Fit {
                root: id,
                natural: IdMap::default(),
                shown: usize::MAX,
                published: None,
            });
        }
    }
    pub(super) fn set_collapsed(&mut self, id: ElementId, collapsed: bool) -> Result<(), UiError> {
        let node = self.nodes.get_mut(&id).unwrap();
        node.collapsed = collapsed;
        let mut style = self.taffy.style(node.layout)?.clone();
        style.position = if collapsed {
            taffy::Position::Absolute
        } else {
            node.element.style.position
        };
        self.taffy.set_style(node.layout, style)?;
        Ok(())
    }
    /// Before layout: puts hidden items whose content changed back in the row, which
    /// gives their new size, and drops toolbars that no longer overflow into a menu.
    pub(super) fn prepare_toolbars(&mut self) -> Result<(), UiError> {
        for mut toolbar in std::mem::take(&mut self.toolbars) {
            let Some(node) = self.nodes.get(&toolbar.root) else {
                continue;
            };
            let children = node.children.clone();
            let keep = self.toolbar_overflow(toolbar.root).is_some();
            for &id in &children {
                let node = &self.nodes[&id];
                if node.collapsed && (!keep || self.taffy.dirty(node.layout)?) {
                    self.set_collapsed(id, false)?;
                }
            }
            if keep {
                toolbar.natural.retain(|id, _| children.contains(id));
                self.toolbars.push(toolbar);
            }
        }
        Ok(())
    }
    /// After layout: shows the items that fit. Returns whether that made it stale.
    pub(super) fn fit_toolbars(&mut self) -> Result<bool, UiError> {
        let mut changed = false;
        let mut toolbars = std::mem::take(&mut self.toolbars);
        for toolbar in &mut toolbars {
            let node = &self.nodes[&toolbar.root];
            let Some(props) = self.toolbar_overflow(toolbar.root) else {
                continue;
            };
            let axis = props.axis.index();
            let layout = self.taffy.layout(node.layout)?;
            let space = [layout.content_box_width(), layout.content_box_height()][axis];
            // Hidden, such as in an inactive tab.
            if layout.size.width <= 0. || layout.size.height <= 0. {
                continue;
            }
            let gap = self.taffy.style(node.layout)?.gap;
            let gap = [gap.width, gap.height][axis].resolve_or_zero(Some(space), |_, _| 0.);
            let children = node.children.clone();
            let mut sizes = Vec::with_capacity(children.len());
            for &id in &children {
                if !self.nodes[&id].collapsed {
                    toolbar
                        .natural
                        .insert(id, self.natural_size(id, axis, space)?);
                }
                sizes.push(toolbar.natural.get(&id).copied().unwrap_or(0.));
            }
            let (show, shown) = fit(&props.items, &sizes, gap, space);
            toolbar.shown = shown;
            for (&id, show) in children.iter().zip(show) {
                if self.nodes[&id].collapsed == show {
                    self.set_collapsed(id, !show)?;
                    changed = true;
                }
            }
        }
        self.toolbars = toolbars;
        Ok(changed)
    }
    /// Size a child in the row needs along `axis`, with its margins. A child that grows
    /// counts with the size it starts from.
    fn natural_size(&self, id: ElementId, axis: usize, space: f32) -> Result<f32, UiError> {
        let layout_id = self.nodes[&id].layout;
        let (layout, style) = (self.taffy.layout(layout_id)?, self.taffy.style(layout_id)?);
        let margin = [
            layout.margin.left + layout.margin.right,
            layout.margin.top + layout.margin.bottom,
        ][axis];
        if style.flex_grow <= 0. {
            return Ok([layout.size.width, layout.size.height][axis] + margin);
        }
        let resolve = |size: Dimension| size.maybe_resolve(Some(space), |_, _| 0.);
        let size = [style.size.width, style.size.height][axis];
        let min = [style.min_size.width, style.min_size.height][axis];
        let start = resolve(style.flex_basis).or(resolve(size)).unwrap_or(0.);
        Ok(start.max(min.resolve_or_zero(Some(space), |_, _| 0.)) + margin)
    }
    /// The control that takes over focus from `id`, when it is in a toolbar item that
    /// moved into the menu, or in the menu button after every item fits.
    pub(super) fn toolbar_stand_in(&self, id: ElementId) -> Option<ElementId> {
        self.toolbars.iter().find_map(|toolbar| {
            let children = &self.nodes.get(&toolbar.root)?.children;
            let from = children.iter().find(|child| self.within(id, **child))?;
            if !self.nodes[from].collapsed {
                return None;
            }
            children.iter().rev().find_map(|child| {
                (self.order.iter().copied())
                    .find(|id| self.within(*id, *child) && self.enabled(*id))
            })
        })
    }
    pub(super) fn restore_toolbar_focus(&mut self) {
        let target = self.focused.and_then(|id| self.toolbar_stand_in(id));
        if target.is_some() {
            self.change_focus(target);
        }
    }
    /// Tells each toolbar's menu which items it holds. Only an open menu reads that.
    pub(super) fn publish_toolbars(&mut self, runtime: &mut Runtime) -> Result<(), UiError> {
        for index in 0..self.toolbars.len() {
            let toolbar = &mut self.toolbars[index];
            let (root, shown) = (toolbar.root, toolbar.shown);
            if toolbar.published.replace(shown) == Some(shown) {
                continue;
            }
            if let Some(listener) = self.toolbar_overflow(root).map(|p| p.shown.clone()) {
                runtime.update(|cx| listener.dispatch(&shown, cx))?;
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::{ToolbarItem::*, fit};
    #[test]
    fn items_leave_from_the_end_and_separators_never_dangle() {
        let items = [Moves, Separator, Moves, Moves, Separator, Stays, Moves];
        let sizes = [20., 1., 20., 20., 1., 30., 20., 10.];
        let shown = |space| {
            let (show, count) = fit(&items, &sizes, 2., space);
            let show: String = show.iter().map(|s| if *s { 'x' } else { '.' }).collect();
            (show, count)
        };
        let all = 112. + 12.;
        assert_eq!(shown(all), ("xxxxxxx.".into(), 4));
        assert_eq!(shown(all - 1.), ("xxxxxx.x".into(), 3));
        assert_eq!(shown(100.), ("xxx.xx.x".into(), 2));
        assert_eq!(shown(80.), ("x...xx.x".into(), 1));
        // What stays is shown even when it does not fit.
        assert_eq!(shown(5.), (".....x.x".into(), 0));
        assert_eq!(fit(&[], &[10.], 2., 0.), (vec![false], 0));
    }
}
