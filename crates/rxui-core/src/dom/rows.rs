//! Keep records only for rows in or near the viewport. A retained row keeps its DOM and focus.
use super::*;
use crate::{RowId, Size, each::RowSet, selection::Choice};

#[wasm_bindgen(module = "/src/dom/host.js")]
extern "C" {
    fn viewport(list: &JsValue, total: f32) -> f32;
    fn reveal(list: &JsValue, top: f32, size: f32);
    fn row(list: &JsValue, record: u32) -> JsValue;
    fn position(el: &JsValue, pulled: usize, index: usize, size: f32, total: usize, selected: bool);
    fn discard(el: &JsValue);
}
#[derive(Clone)]
pub(super) struct Data {
    pub rows: Rc<dyn RowSet>,
    pub record: u32,
    pub bind: u16,
}
struct Visible {
    el: JsValue,
    record: u32,
    template: usize,
    block: Block,
}
#[derive(Default)]
pub(super) struct Rows {
    visible: FxHashMap<RowId, Visible>,
    free: Vec<u32>,
    next: u32,
}
pub(crate) enum Event<'a> {
    Update,
    Choose(&'a str, &'a str),
}

impl Item {
    // Reached through RowSet so that a page without a list links none of this code.
    pub(crate) fn rows(&self, event: Event<'_>) -> Result<(), JsValue> {
        let Some(NodeContent::Each(templates, rows)) = &self.node.content else {
            unreachable!()
        };
        match event {
            Event::Update => self.update_rows(templates, rows),
            Event::Choose(action, data) => {
                self.select(action, data);
                Ok(())
            }
        }
    }
    fn selection(&self) -> Option<&Choice> {
        let OwnSpec::Area(area) = self.node.own.as_deref()? else {
            return None;
        };
        area.selection.as_ref()
    }
    fn row_height(&self) -> f32 {
        if self.node.kind == Kind::List {
            self.page
                .theme
                .size(Size(self.node.style.layout.row_height))
        } else {
            0.
        }
    }
    pub(super) fn select(&self, action: &str, data: &str) {
        let Some(choice) = self.selection() else {
            return;
        };
        let Some(NodeContent::Each(_, rows)) = &self.node.content else {
            return;
        };
        if action == "select" {
            let Ok(record) = data.parse::<u32>() else {
                return;
            };
            if let Some(state) = self.rows.borrow().as_ref()
                && let Some((id, _)) = state.visible.iter().find(|(_, v)| v.record == record)
                && rows.can_choose_record(record)
            {
                choice.set(Some(*id));
            }
            return;
        }
        let len = rows.len();
        let current = choice.now().and_then(|id| rows.position(id, 0));
        let down = data == "ArrowDown";
        let mut at = match current {
            None if down => Some(0),
            None => len.checked_sub(1),
            Some(i) if down => Some(i + 1),
            Some(i) => i.checked_sub(1),
        };
        while let Some(i) = at.filter(|i| *i < len) {
            if rows.can_choose(i) {
                choice.set(rows.ids(i..i + 1).first().copied());
                let size = self.row_height();
                reveal(&self.el, i as f32 * size, size);
                break;
            }
            at = if down { Some(i + 1) } else { i.checked_sub(1) };
        }
    }
    pub(super) fn update_rows(
        &self,
        templates: &[Vec<Node>],
        rows: &Rc<dyn RowSet>,
    ) -> Result<(), JsValue> {
        let total = rows.len();
        let size = self.row_height();
        let indices: Vec<_> = if size > 0. {
            let top = viewport(&self.el, total as f32 * size);
            let start = ((top / size) as usize).saturating_sub(2);
            let end = (((top + height(&self.el)) / size).ceil() as usize).saturating_add(2);
            (start..end.min(total)).collect()
        } else {
            (0..total).collect()
        };
        let ids = rows.pull_rows(&indices);
        let mut slot = self.rows.borrow_mut();
        let state = slot.get_or_insert_default();
        let mut previous = std::mem::take(&mut state.visible);
        let selection = self.selection();
        if let Some(choice) = selection {
            if choice.is_many() {
                return Err("WebDom needs a single selection".into());
            }
            choice.follow();
        }
        for (pulled, (id, index)) in ids.into_iter().zip(indices).enumerate() {
            let template = if templates.len() == 1 {
                0
            } else {
                rows.template(pulled)
            };
            let mut existing = previous.remove(&id);
            let record = if let Some(old) = &existing {
                old.record
            } else if let Some(free) = state.free.pop() {
                free
            } else {
                state.next += 1;
                state.next - 1
            };
            let changed = rows.assign(pulled, record);
            if let Some(old) = &existing
                && old.template != template
            {
                discard(&old.el);
                existing = None;
            }
            let visible = if let Some(old) = existing {
                if changed {
                    for item in &old.block.items {
                        item.props();
                        if matches!(item.node.content, Some(NodeContent::Row(_))) {
                            item.content()?;
                        }
                    }
                }
                old
            } else {
                let el = row(&self.el, record);
                let mut block = Block::default();
                let bind = templates[..template]
                    .iter()
                    .flatten()
                    .map(|n| n.binds.len() as u16)
                    .sum();
                let data = Data {
                    rows: rows.clone(),
                    record,
                    bind,
                };
                self.page
                    .nodes(&el, templates[template].clone(), &mut block, Some(data))?;
                Visible {
                    el,
                    record,
                    template,
                    block,
                }
            };
            position(
                &visible.el,
                pulled,
                index,
                size,
                total,
                selection.is_some_and(|s| s.contains(id)),
            );
            state.visible.insert(id, visible);
        }
        for old in previous.into_values() {
            discard(&old.el);
            rows.release(old.record);
            state.free.push(old.record);
        }
        Ok(())
    }
}
