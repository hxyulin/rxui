//! Which row of a list is selected.
use crate::{
    follow::{Follow, Followed, count_set, request_sweep},
    list::{Row, RowId},
};
use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
};

struct Inner {
    follow: Follow,
    row: Cell<Option<RowId>>,
}
impl Followed for Inner {
    fn follow(&self) -> &Follow {
        &self.follow
    }
}
/// The selected row of a list, usually a field of the view that shows the list.
///
/// A clone is another handle to the same selection. Two views of one list can each have their own.
/// It also works for lists that are made from others, and stays while its row is hidden there.
#[derive(Clone)]
pub struct Selection(Rc<Inner>);
impl Default for Selection {
    fn default() -> Self {
        Self::new()
    }
}
impl fmt::Debug for Selection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Selection").field(&self.0.row.get()).finish()
    }
}

thread_local! {
    /// Selections that the running row has read, and that its list does not know yet.
    static FOUND: RefCell<Vec<Selection>> = const { RefCell::new(Vec::new()) };
}
/// Returns what [`Selection::is_selected`] found in a binding of a row.
pub(crate) fn take_found() -> Vec<Selection> {
    FOUND.take()
}

impl Selection {
    /// Makes a selection without a row.
    pub fn new() -> Self {
        Self(Rc::new(Inner {
            follow: Follow::new(),
            row: Cell::new(None),
        }))
    }
    /// Selects a row or none. In a list, only the old and the new row are updated.
    pub fn select(&self, row: Option<RowId>) {
        if self.0.row.replace(row) != row {
            count_set();
            self.0.follow.changed();
        }
    }
    /// The selected row. It stays selected when it is removed from its list, so
    /// [`ListValue::find`](crate::ListValue::find) tells whether it still exists.
    pub fn get(&self) -> Option<RowId> {
        if self.0.follow.read() {
            request_sweep(self.0.clone());
        }
        self.now()
    }
    /// Whether a row is selected. A binding of a row that asks this runs only when the answer for
    /// its row changes.
    pub fn is_selected<T>(&self, row: &Row<T>) -> bool {
        let read = self.0.follow.read_selection();
        if read.sweep {
            request_sweep(self.0.clone());
        }
        if read.is_new {
            FOUND.with_borrow_mut(|found| found.push(self.clone()));
        }
        self.now() == Some(Row::id(row))
    }
    /// Reads without following.
    pub(crate) fn now(&self) -> Option<RowId> {
        self.0.row.get()
    }
    #[cfg(test)]
    pub(crate) fn followers(&self) -> usize {
        self.0.follow.len()
    }
}
