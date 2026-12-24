//! The lists of the panel: problems, the element tree and containers.
use super::*;
use crate::{FocusHandle, HoverEvent, Icon, PointerButton, SemanticRole, virtual_list};

/// Rows that the tree shows when it opens.
const OPENED: usize = 40;

pub(super) struct TreeRow {
    /// Position in the elements of the inspection.
    index: usize,
    depth: usize,
    branch: bool,
}
impl Panel {
    /// Shows the children of every parent of the selected element.
    pub(super) fn reveal_selected(&mut self) {
        self.reveal.set(true);
        if let Some(selected) = self.selected() {
            let parents: Vec<_> = self.parents(selected).map(|parent| parent.id).collect();
            self.expand_first();
            self.expanded.get_or_insert_default().extend(parents);
        }
    }
    /// Expands whole levels from the root while they fit in a panel.
    fn expand_first(&mut self) {
        let elements = &self.inspection.elements;
        if self.expanded.is_some() || elements.is_empty() {
            return;
        }
        let mut children = vec![Vec::new(); elements.len()];
        let mut level = Vec::new();
        for (index, element) in elements.iter().enumerate() {
            match element
                .parent
                .and_then(|parent| self.positions.get(&parent))
            {
                Some(&parent) => children[parent].push(index),
                None => level.push(index),
            }
        }
        let mut rows = level.len();
        let expanded = self.expanded.get_or_insert_default();
        while !level.is_empty() {
            rows += level
                .iter()
                .map(|index| children[*index].len())
                .sum::<usize>();
            if rows > OPENED {
                break;
            }
            expanded.extend(level.iter().map(|index| elements[*index].id));
            level = level
                .iter()
                .flat_map(|index| children[*index].clone())
                .collect();
        }
    }
    /// Collects the rows of the tree. Visits every element, but reads only its parent.
    pub(super) fn grow_tree(&mut self) {
        self.tree.clear();
        if self.tab() != Tab::Elements {
            return;
        }
        self.expand_first();
        let expanded = self.expanded.get_or_insert_default();
        let elements = &self.inspection.elements;
        let mut parents = vec![false; elements.len()];
        // The depth of the children, where the tree shows them.
        let mut inside = vec![None; elements.len()];
        for (index, element) in elements.iter().enumerate() {
            let parent = element
                .parent
                .and_then(|parent| self.positions.get(&parent));
            let depth = match parent {
                None => 0,
                Some(&parent) => {
                    parents[parent] = true;
                    match inside[parent] {
                        Some(depth) => depth,
                        None => continue,
                    }
                }
            };
            if expanded.contains(&element.id) {
                inside[index] = Some(depth + 1);
            }
            self.tree.push(TreeRow {
                index,
                depth,
                branch: false,
            });
        }
        for row in &mut self.tree {
            row.branch = parents[row.index];
        }
    }
    fn expand(&mut self, id: ElementId, expand: bool) {
        let expanded = self.expanded.get_or_insert_default();
        if expand {
            expanded.insert(id);
        } else {
            expanded.remove(&id);
            // The selection does not disappear.
            let selected = self.selected();
            if selected.is_some_and(|selected| self.parents(selected).any(|e| e.id == id)) {
                self.select(id);
            }
        }
        self.grow_tree();
    }
    fn is_expanded(&self, id: ElementId) -> bool {
        self.expanded.as_ref().is_some_and(|e| e.contains(&id))
    }

    /// Elements in the list of the current tab.
    fn listed(&self, index: usize) -> Option<ElementId> {
        match self.tab() {
            Tab::Problems => self.problems.get(index).map(|(id, _)| *id),
            Tab::Elements => Some(self.inspection.elements[self.tree.get(index)?.index].id),
            Tab::Frames => self.containers.get(index).map(|(id, _)| *id),
        }
    }
    fn count(&self) -> usize {
        match self.tab() {
            Tab::Problems => self.problems.len().min(LISTED),
            Tab::Elements => self.tree.len(),
            Tab::Frames => self.containers.len().min(LISTED),
        }
    }
    fn selected_row(&self) -> Option<usize> {
        let selected = self.shown.selected?;
        (0..self.count()).find(|index| self.listed(*index) == Some(selected))
    }
    /// Moves the selection in the list of the tab. Returns whether the key does that.
    pub(super) fn list_key(&mut self, event: &KeyEvent) -> bool {
        let Some(last) = self.count().checked_sub(1) else {
            return false;
        };
        let row = self.selected_row();
        let from = row.unwrap_or(0);
        let to = match event.key {
            KeyboardKey::ArrowDown => row.map_or(0, |row| (row + 1).min(last)),
            KeyboardKey::ArrowUp => from.saturating_sub(1),
            KeyboardKey::PageDown => (from + self.page.get()).min(last),
            KeyboardKey::PageUp => from.saturating_sub(self.page.get()),
            KeyboardKey::Home => 0,
            KeyboardKey::End => last,
            KeyboardKey::ArrowRight | KeyboardKey::ArrowLeft if self.tab() == Tab::Elements => {
                let right = event.key == KeyboardKey::ArrowRight;
                let Some(element) = self.selected().filter(|_| row.is_some()) else {
                    return true;
                };
                let (id, parent) = (element.id, element.parent);
                let branch = self.tree[from].branch;
                if branch && right != self.is_expanded(id) {
                    self.expand(id, right);
                    return true;
                }
                match parent.and_then(|parent| self.get(parent)) {
                    Some(parent) if !right => {
                        self.select(parent.id);
                        return true;
                    }
                    _ if right && branch => from + 1,
                    _ => return true,
                }
            }
            _ => return false,
        };
        if let Some(id) = self.listed(to) {
            self.change(|c| c.highlighted = None);
            self.select(id);
        }
        true
    }

    /// Selects an element on a press and highlights it under the pointer.
    pub(super) fn selects(
        &self,
        cx: &ViewContext<'_, Self>,
        row: Element,
        id: ElementId,
    ) -> Element {
        row.on_pointer_down(cx.listener(move |this, event: &PointerInput, _| {
            if event.button == Some(PointerButton::Primary) {
                // Else the press takes the focus from the list.
                event.prevent_default();
                this.select(id);
            }
        }))
        .on_hover(cx.listener(move |this, event: &HoverEvent, _| {
            this.change(|c| {
                if event.hovered {
                    c.highlighted = Some(id);
                } else if c.highlighted == Some(id) {
                    c.highlighted = None;
                }
            });
        }))
    }
    /// The list of the current tab, one Tab stop with a row for each element.
    fn list(
        &self,
        cx: &ViewContext<'_, Self>,
        name: &'static str,
        role: [SemanticRole; 2],
        row: impl Fn(usize, &InspectedElement) -> Element,
    ) -> Element {
        let height = cx.theme().sizes().row_height;
        let scroll = &self.scroll[self.tab() as usize];
        let state = scroll.state(cx).filter(|state| state.viewport[1] > 0.);
        let selected = self.selected_row();
        if let Some(state) = state
            && let Some(selected) = selected
            && let Some(tree) = scroll.source_tree(cx)
        {
            let (top, view) = (selected as f32 * height, state.viewport[1]);
            let offset = state.offset[1];
            let hidden = top < offset || top + height > offset + view;
            // A row that the user scrolled away stays there. One that the panel hides by
            // moving or resizing comes back.
            let (before, was_in_view) = self.in_view.get();
            let reveal = self.reveal.take() || was_in_view && before != view;
            self.in_view.set((view, reveal || !hidden));
            // It comes to the middle, with its neighbours.
            if reveal && hidden {
                let middle = (top - (view - height) / 2.).max(0.);
                scroll.anchor_to(tree, [0., middle], [0.; 2]);
            }
        }
        if let Some(state) = state {
            let page = (state.viewport[1] / height).floor().max(1.);
            self.page.set(page as usize);
        }
        let focus = FocusHandle::new();
        let [role, row_role] = role;
        let mut rows = virtual_list(self.count(), height, scroll, cx, |index| {
            let Some(element) = self.listed(index).and_then(|id| self.get(id)) else {
                return column();
            };
            let row = row(index, element)
                .key(index)
                .fill_width()
                .align_items(AlignItems::CENTER)
                .list_row(selected == Some(index))
                .accessibility_role(row_role)
                .accessibility_label(title(element))
                .accessibility_selected(selected == Some(index));
            self.selects(cx, row, element.id)
        })
        .fill_width()
        .fill_height()
        .scrollbars(state.is_some_and(|state| state.range[1] > 0.))
        .into_element();
        // The keys scroll by moving the selection.
        crate::tree::unfocus_bars(&mut rows);
        column()
            .key(name)
            .fill_width()
            .fill_height()
            .focusable(true)
            .focus_handle(focus.clone())
            .theme(ring_inside(cx))
            .accessibility_role(role)
            .accessibility_label(name)
            .on_pointer_down(cx.listener(move |_, event: &PointerInput, cx| {
                event.prevent_default();
                focus.focus_bound(cx);
            }))
            .child(rows)
    }
    pub(super) fn problem_list(&self, cx: &ViewContext<'_, Self>) -> Element {
        let roles = [SemanticRole::ListBox, SemanticRole::ListBoxOption];
        self.list(cx, "Problems", roles, |index, element| {
            let problem = &self.problems[index].1;
            row()
                .padding_x(SPACE)
                .gap(SPACE)
                .child(named(element))
                .child(label(self.short(element, problem)).color(marks::color(problem)))
        })
    }
    pub(super) fn container_list(&self, cx: &ViewContext<'_, Self>) -> Element {
        let roles = [SemanticRole::ListBox, SemanticRole::ListBoxOption];
        self.list(cx, "Containers and parts", roles, |index, element| {
            let built = format!("built {}×", self.containers[index].1);
            row()
                .padding_x(SPACE)
                .gap(SPACE)
                .child(named(element))
                .child(muted(built))
        })
    }
    pub(super) fn element_tree(&self, cx: &ViewContext<'_, Self>) -> Element {
        let width = self.shown.panel_area(self.inspection.viewport).width;
        // Deep trees indent less, so that names keep their space.
        let deepest = self.tree.iter().map(|row| row.depth).max().unwrap_or(0);
        let step = (width.min(600.) * 0.4 / deepest.max(1) as f32).min(12.);
        let roles = [SemanticRole::Tree, SemanticRole::TreeItem];
        self.list(cx, "Elements", roles, |index, element| {
            let TreeRow { depth, branch, .. } = self.tree[index];
            let (id, open) = (element.id, self.is_expanded(element.id));
            let arrow = column().size(16., 22.).flex_shrink(0.);
            let arrow = if branch {
                let icon = if open {
                    Icon::CHEVRON_DOWN
                } else {
                    Icon::CHEVRON_RIGHT
                };
                arrow
                    .align_items(AlignItems::CENTER)
                    .justify_content(taffy::JustifyContent::CENTER)
                    .child(
                        crate::icon(icon)
                            .size(12., 12.)
                            .color(ThemeColor::TextMuted),
                    )
                    .on_pointer_down(cx.listener(move |this, event: &PointerInput, _| {
                        if event.button == Some(PointerButton::Primary) {
                            event.stop_propagation();
                            this.expand(id, !open);
                        }
                    }))
            } else {
                arrow
            };
            let marks = [
                self.problems
                    .iter()
                    .find(|(problem, _)| *problem == id)
                    .map(|(_, problem)| marks::color(problem)),
                (self.inspection.focus == Some(id)).then_some(marks::FOCUS),
                (self.inspection.pointer_target == Some(id)).then_some(marks::TARGET),
            ];
            let row = row()
                .padding_left(4. + depth as f32 * step)
                .padding_right(SPACE)
                .accessibility_level(depth + 1)
                .child(arrow)
                .child(named(element))
                .child(row().gap(3.).children(marks.into_iter().flatten().map(dot)));
            match branch {
                true => row.accessibility_expanded(open),
                false => row,
            }
        })
    }
}
