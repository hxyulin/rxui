//! What a [`table`](super::table) and a [`tree`](super::tree) share: their rows and the chosen ones.
use super::typed::Typed;
use crate::{
    Cx, DerivedList, Element, ElementRef, Key, KeyEvent, LazyList, ListValue, Listener, Modifiers,
    MultiSelection, Row, RowHeight, RowId, RowSource, RowUi, Selection, Ui, kinds,
};
use std::rc::Rc;

/// The rows of a [`table`](super::table): a [`ListValue`], a [`DerivedList`] or a [`LazyList`].
pub trait TableRows: Clone + 'static {
    /// The data of a row.
    type Item: 'static;
    /// Shows the rows with [`Ui::list`].
    #[track_caller]
    fn list<'u, 'a, V: 'static>(
        &self,
        ui: &'u mut Ui<'a, V>,
        height: RowHeight<Self::Item>,
        f: impl FnOnce(&mut RowUi<'_, V, Self::Item>),
    ) -> Element<'u, Ui<'a, V>, kinds::List>;
    /// Reads the rows, if all of them are in memory.
    fn with<R>(&self, f: impl FnOnce(&[Row<Self::Item>]) -> R) -> Option<R>;
}
macro_rules! stored {
    ($($list:ident)*) => {$(
        impl<T: 'static> TableRows for $list<T> {
            type Item = T;
            #[track_caller]
            fn list<'u, 'a, V: 'static>(
                &self,
                ui: &'u mut Ui<'a, V>,
                height: RowHeight<T>,
                f: impl FnOnce(&mut RowUi<'_, V, T>),
            ) -> Element<'u, Ui<'a, V>, kinds::List> {
                ui.list(self, height, f)
            }
            fn with<R>(&self, f: impl FnOnce(&[Row<T>]) -> R) -> Option<R> {
                Some($list::with(self, f))
            }
        }
    )*};
}
stored!(ListValue DerivedList);
impl<S: RowSource> TableRows for LazyList<S> {
    type Item = S::Item;
    #[track_caller]
    fn list<'u, 'a, V: 'static>(
        &self,
        ui: &'u mut Ui<'a, V>,
        height: RowHeight<S::Item>,
        f: impl FnOnce(&mut RowUi<'_, V, S::Item>),
    ) -> Element<'u, Ui<'a, V>, kinds::List> {
        ui.list(self, height, f)
    }
    fn with<R>(&self, _: impl FnOnce(&[Row<S::Item>]) -> R) -> Option<R> {
        None
    }
}

/// The rows that the user chose in a [`table`](super::table) or a [`tree`](super::tree): one or
/// several. Both take a `&Selection` or a `&MultiSelection`.
#[derive(Clone, Debug, PartialEq)]
pub enum RowSelection {
    /// At most one.
    One(Selection),
    /// Any number.
    Many(MultiSelection),
}
impl From<&Selection> for RowSelection {
    fn from(selection: &Selection) -> Self {
        Self::One(selection.clone())
    }
}
impl From<&MultiSelection> for RowSelection {
    fn from(selection: &MultiSelection) -> Self {
        Self::Many(selection.clone())
    }
}
impl RowSelection {
    /// The row that the arrow keys move from.
    pub(super) fn active(&self) -> Option<RowId> {
        match self {
            Self::One(one) => one.get(),
            Self::Many(many) => many.active(),
        }
    }
    pub(super) fn select<T>(&self, row: &Row<T>) {
        match self {
            Self::One(one) => one.select(row),
            Self::Many(many) => many.select(row),
        }
    }
    pub(super) fn apply<'u, 'a, V: 'static>(
        &self,
        list: Element<'u, Ui<'a, V>, kinds::List>,
    ) -> Element<'u, Ui<'a, V>, kinds::List> {
        match self {
            Self::One(one) => list.selection(one),
            Self::Many(many) => list.selection(many),
        }
    }
}

/// The text by which typing finds a row.
pub(super) type RowText<T> = Box<dyn Fn(&T) -> String>;
/// Whether the user can choose a row.
pub(super) type RowRule<T> = Rc<dyn Fn(&T) -> bool>;
/// The keys of rows that the list itself does not know: Enter and letters.
pub(super) struct RowKeys<R: TableRows> {
    pub rows: R,
    pub selection: Option<RowSelection>,
    pub open: Option<Listener<RowId>>,
    pub text: Option<RowText<R::Item>>,
    pub rule: Option<RowRule<R::Item>>,
    pub typed: Typed,
    pub list: ElementRef,
}
impl<R: TableRows> RowKeys<R> {
    /// Returns whether the key means something.
    pub fn key<V: 'static>(&self, e: &KeyEvent, cx: &mut Cx<'_, V>) -> bool {
        let shift = Modifiers {
            shift: e.modifiers.shift,
            ..Modifiers::default()
        };
        let Some(selection) = self.selection.as_ref().filter(|_| e.modifiers == shift) else {
            return false;
        };
        match (e.key, &self.open, &self.text) {
            (Key::Enter, Some(open), _) if !shift.shift => {
                if let Some(row) = selection.active().filter(|_| !e.is_repeat) {
                    open.call(row);
                }
                true
            }
            (Key::Char(letter), _, Some(text)) if letter != ' ' || self.typed.is_active() => {
                let active = selection.active();
                let found = self.rows.with(|rows| {
                    let from = rows.iter().position(|row| Some(Row::id(row)) == active);
                    let can_choose = |row: &Row<R::Item>| match &self.rule {
                        Some(rule) => rule(row),
                        None => true,
                    };
                    let fits = |at: usize, typed: &str| {
                        let row = &rows[at];
                        can_choose(row) && text(row).to_lowercase().starts_with(typed)
                    };
                    let found = self.typed.find(letter, from, rows.len(), fits, cx)?;
                    Some(rows[found].clone())
                });
                if let Some(row) = found.flatten() {
                    selection.select(&row);
                    cx.reveal_row(&self.list, Row::id(&row));
                }
                true
            }
            _ => false,
        }
    }
}
