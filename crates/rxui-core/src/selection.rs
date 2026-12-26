//! Which rows of a list are selected.
use crate::{
    follow::{Follow, Followed, count_set, request_sweep},
    list::{Row, RowId},
    seal::identity,
    trace,
    value::{Derived, derive},
};
use rustc_hash::FxHashSet;
use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
};

struct Inner {
    follow: Follow,
    /// The selected row, or with several rows the one that the keys move from.
    row: Cell<Option<RowId>>,
    many: Option<RefCell<Many>>,
}
/// Several rows.
#[derive(Default)]
struct Many {
    rows: FxHashSet<RowId>,
    /// Where a range with Shift starts.
    anchor: Option<RowId>,
    /// The keys moved last, so the row that they are at has to show.
    is_marked: bool,
    /// Rows that changed, in order. A list that saw less than all of them updates all its rows.
    log: Vec<RowId>,
    /// Number of the first change in `log`.
    first: u64,
}
impl Many {
    /// Lists update all rows instead of more changes than this.
    const MOST: usize = 1024;
    fn note(&mut self, row: RowId) {
        if self.log.len() >= Self::MOST {
            self.forget();
        }
        self.log.push(row);
    }
    fn forget(&mut self) {
        // One more, so that a list that saw everything until now also updates all rows.
        self.first += self.log.len() as u64 + 1;
        self.log.clear();
    }
    fn insert(&mut self, row: RowId) {
        if self.rows.insert(row) {
            self.note(row);
        }
    }
    fn clear(&mut self) {
        if self.rows.len() >= Self::MOST {
            self.rows = FxHashSet::default();
            return self.forget();
        }
        for row in std::mem::take(&mut self.rows) {
            self.note(row);
        }
    }
}
impl Followed for Inner {
    fn follow(&self) -> &Follow {
        &self.follow
    }
}

/// What a list has seen of a [`Choice`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seen {
    row: Option<RowId>,
    at: u64,
}
/// What both kinds of selection are for a list.
#[derive(Clone)]
pub struct Choice(Rc<Inner>);
impl fmt::Debug for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Choice").finish_non_exhaustive()
    }
}
impl Choice {
    #[cfg_attr(feature = "devtools", track_caller)]
    fn new(many: Option<RefCell<Many>>) -> Self {
        let inner = Rc::new(Inner {
            follow: Follow::new(),
            row: Cell::new(None),
            many,
        });
        trace::note_source::<Self>(&inner);
        Self(inner)
    }
    pub fn is_same(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
    /// Whether it can have several rows.
    pub fn is_many(&self) -> bool {
        self.0.many.is_some()
    }
    /// Notes the caller as a follower.
    pub fn follow(&self) {
        if self.0.follow.read() {
            request_sweep(self.0.clone());
        }
    }
    /// The same for a function of a row. The answer for another row can change without it.
    fn follow_row(&self) {
        let read = self.0.follow.read_selection();
        if read.sweep {
            request_sweep(self.0.clone());
        }
        if read.is_new {
            FOUND.with_borrow_mut(|found| found.push(self.clone()));
        }
    }
    /// The selected row, or the one that the keys move from.
    pub fn now(&self) -> Option<RowId> {
        self.0.row.get()
    }
    pub fn contains(&self, row: RowId) -> bool {
        match &self.0.many {
            None => self.now() == Some(row),
            Some(many) => many.borrow().rows.contains(&row),
        }
    }
    /// Whether a row has to show that the keys are at it.
    pub fn marks(&self, row: RowId) -> bool {
        let is_marked = |many: &RefCell<Many>| many.borrow().is_marked;
        self.now() == Some(row) && self.0.many.as_ref().is_some_and(is_marked)
    }
    pub fn seen(&self) -> Seen {
        let end = |many: &RefCell<Many>| {
            let many = many.borrow();
            many.first + many.log.len() as u64
        };
        Seen {
            row: self.now(),
            at: self.0.many.as_ref().map_or(0, end),
        }
    }
    /// The rows that changed since the last call, or none if all can have changed. A row can be in
    /// it twice.
    pub fn changes(&self, seen: &mut Seen) -> Option<Vec<RowId>> {
        let old = std::mem::replace(seen, self.seen());
        let mut rows = Vec::new();
        if old.row != seen.row || self.is_many() {
            rows.extend([old.row, seen.row].into_iter().flatten());
        }
        if let Some(many) = &self.0.many {
            let many = many.borrow();
            let from = old.at.checked_sub(many.first)? as usize;
            rows.extend(many.log.get(from..)?);
        }
        Some(rows)
    }
    #[cfg_attr(feature = "devtools", track_caller)]
    fn changed(&self) {
        count_set(&self.0.follow);
        self.0.follow.changed();
    }
    /// Selects this row or none, and nothing else.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn set(&self, row: Option<RowId>) {
        let is_other = self.0.row.replace(row) != row;
        let Some(many) = &self.0.many else {
            if is_other {
                self.changed();
            }
            return;
        };
        let mut many = many.borrow_mut();
        many.anchor = row;
        let is_same = match row {
            Some(row) => many.rows.len() == 1 && many.rows.contains(&row),
            None => many.rows.is_empty(),
        };
        if !is_same {
            many.clear();
            row.into_iter().for_each(|row| many.insert(row));
        }
        let was_marked = std::mem::take(&mut many.is_marked);
        drop(many);
        if !is_same || is_other || was_marked {
            self.changed();
        }
    }
    /// Changes several rows.
    #[cfg_attr(feature = "devtools", track_caller)]
    fn change<R>(&self, f: impl FnOnce(&mut Many) -> R) -> R {
        let many = self.0.many.as_ref().expect("it can have several rows");
        let result = f(&mut many.borrow_mut());
        self.changed();
        result
    }
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn set_marked(&self, is_marked: bool) {
        if let Some(many) = &self.0.many
            && many.borrow().is_marked != is_marked
        {
            self.change(|many| many.is_marked = is_marked);
        }
    }
    /// Selects or releases a row, from which the next range starts.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn toggle(&self, row: RowId) {
        if !self.is_many() {
            return self.set((self.now() != Some(row)).then_some(row));
        }
        self.0.row.set(Some(row));
        self.change(|many| {
            if !many.rows.remove(&row) {
                many.rows.insert(row);
            }
            many.note(row);
            many.anchor = Some(row);
        });
    }
    /// Moves the keys to a row, without selecting it.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn move_to(&self, row: RowId) {
        if self.0.row.replace(Some(row)) != Some(row) {
            self.changed();
        }
    }
    /// The start of a range, or the row that the keys were at.
    pub fn anchor(&self) -> Option<RowId> {
        let anchor = |many: &RefCell<Many>| many.borrow().anchor;
        let anchor = self.0.many.as_ref().and_then(anchor);
        anchor.or(self.now())
    }
    /// Selects a range, which ends at `row`. `adds` keeps what was selected.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn select_range(&self, rows: Vec<RowId>, row: RowId, adds: bool) {
        let before = self.0.row.replace(Some(row));
        self.change(|many| {
            // One that is hidden now stays the start.
            many.anchor = many.anchor.or(before);
            if !adds {
                let wanted: FxHashSet<_> = rows.iter().copied().collect();
                let gone: Vec<_> = many.rows.difference(&wanted).copied().collect();
                for row in gone {
                    many.rows.remove(&row);
                    many.note(row);
                }
            }
            rows.into_iter().for_each(|row| many.insert(row));
        });
    }
    /// Selects many rows. The start of a range and the row for the keys stay.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn select_all(&self, rows: Vec<RowId>) {
        self.change(|many| {
            many.rows = rows.into_iter().collect();
            many.forget();
        });
    }
    /// Takes out rows that are not in the list any more. If the row for the keys is gone, they go on
    /// at `next`. If all selected rows are gone, the row for the keys is selected.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn remove(&self, gone: impl Fn(RowId) -> bool, next: impl FnOnce() -> Option<RowId>) {
        let is_gone = self.now().is_some_and(&gone);
        let Some(many) = &self.0.many else {
            if is_gone {
                self.set(next());
            }
            return;
        };
        let (had_some, is_empty) = {
            let mut many = many.borrow_mut();
            let lost: Vec<_> = many.rows.iter().copied().filter(|row| gone(*row)).collect();
            if lost.is_empty() && !is_gone {
                return;
            }
            let had_some = !many.rows.is_empty();
            for row in lost {
                many.rows.remove(&row);
                many.note(row);
            }
            many.anchor = many.anchor.filter(|row| !gone(*row));
            (had_some, many.rows.is_empty())
        };
        if is_gone {
            self.0.row.set(next());
        }
        if had_some && is_empty {
            return self.set(self.now());
        }
        self.changed();
    }
    /// The selected rows, in no order.
    fn rows(&self) -> Vec<RowId> {
        let rows = |many: &RefCell<Many>| many.borrow().rows.iter().copied().collect();
        self.0.many.as_ref().map(rows).unwrap_or_default()
    }
    pub fn has_rows(&self) -> bool {
        self.len() != 0 || !self.is_many() && self.now().is_some()
    }
    fn len(&self) -> usize {
        self.0.many.as_ref().map_or(0, |m| m.borrow().rows.len())
    }
}

/// A [`Selection`] or a [`MultiSelection`]. Only RXUI implements it. See
/// [`Element::selection`](crate::Element::selection).
pub trait AnySelection: private::Choose {}
mod private {
    pub trait Choose {
        #[doc(hidden)]
        fn choice(&self) -> super::Choice;
    }
}
impl AnySelection for Selection {}
impl AnySelection for MultiSelection {}
impl private::Choose for Selection {
    fn choice(&self) -> Choice {
        self.0.clone()
    }
}
impl private::Choose for MultiSelection {
    fn choice(&self) -> Choice {
        self.0.clone()
    }
}

thread_local! {
    /// Selections that the running row has read, and that its list does not know yet.
    static FOUND: RefCell<Vec<Choice>> = const { RefCell::new(Vec::new()) };
}
/// Returns what [`Selection::is_selected`] found in a binding of a row.
pub(crate) fn take_found() -> Vec<Choice> {
    FOUND.take()
}

/// The selected row of a list, or none. Usually a field of the view that shows the list.
///
/// `ui.list(..).selection(&selection)` lets the user choose; see
/// [`Element::selection`](crate::Element::selection). For several rows, see [`MultiSelection`].
///
/// A clone is another handle to the same selection. Two views of one list can each have their own.
/// It also works for lists that are made from others, because those have the same rows.
///
/// ```
/// use rxui_core::*;
///
/// let names = ListValue::from(vec!["Ada", "Grace"]);
/// let chosen = Selection::new();
/// chosen.select(&names.get_at(1).unwrap());
/// let row = chosen.get().and_then(|id| names.get(id));
/// assert_eq!(row.map(|name| *name), Some("Grace"));
/// ```
#[derive(Clone)]
pub struct Selection(Choice);
identity! {
    <> Selection: |s: &Self| Rc::as_ptr(&s.0.0);
    <> MultiSelection: |s: &Self| Rc::as_ptr(&s.0.0);
}
impl Default for Selection {
    #[cfg_attr(feature = "devtools", track_caller)]
    fn default() -> Self {
        Self::new()
    }
}
impl fmt::Debug for Selection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Selection").field(&self.0.now()).finish()
    }
}
impl Selection {
    /// Makes a selection without a row.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn new() -> Self {
        Self(Choice::new(None))
    }
    /// Selects a row. In a list, only the old and the new row are updated.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn select<T>(&self, row: &Row<T>) {
        self.0.set(Some(Row::id(row)));
    }
    /// Selects the row with an ID, or none.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn set(&self, row: Option<RowId>) {
        self.0.set(row);
    }
    /// Selects no row.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn clear(&self) {
        self.0.set(None);
    }
    /// The selected row. When it leaves a list with this selection, the next one is selected. A
    /// list without [`Element::selection`](crate::Element::selection) does not know of this one, so
    /// the row stays selected, and [`ListValue::find`](crate::ListValue::find) tells whether it
    /// still exists.
    pub fn get(&self) -> Option<RowId> {
        self.0.follow();
        self.0.now()
    }
    /// Computes a value from the selected row, see [`derive()`](crate::derive()).
    #[track_caller]
    pub fn derive<R: PartialEq + 'static>(
        &self,
        f: impl Fn(Option<RowId>) -> R + 'static,
    ) -> Derived<R> {
        let selection = self.clone();
        derive(move || f(selection.get()))
    }
    /// Whether a row is selected. A binding of a row that asks this runs only when the answer for
    /// its row changes.
    pub fn is_selected<T>(&self, row: &Row<T>) -> bool {
        self.0.follow_row();
        self.0.contains(Row::id(row))
    }
    #[cfg(test)]
    pub(crate) fn followers(&self) -> usize {
        self.0.0.follow.len()
    }
}

/// The selected rows of a list. Usually a field of the view that shows the list.
///
/// `ui.list(..).selection(&selection)` lets the user choose; see
/// [`Element::selection`](crate::Element::selection). One of the rows is the active one, from which
/// the arrow keys move.
///
/// A clone is another handle to the same selection.
#[derive(Clone)]
pub struct MultiSelection(Choice);
impl Default for MultiSelection {
    #[cfg_attr(feature = "devtools", track_caller)]
    fn default() -> Self {
        Self::new()
    }
}
impl fmt::Debug for MultiSelection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MultiSelection")
            .field("len", &self.0.len())
            .field("active", &self.0.now())
            .finish()
    }
}
impl MultiSelection {
    /// Makes a selection without rows.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn new() -> Self {
        Self(Choice::new(Some(RefCell::default())))
    }
    /// Selects only this row, which also becomes the active one.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn select<T>(&self, row: &Row<T>) {
        self.0.set(Some(Row::id(row)));
    }
    /// Selects the row, or releases it if it is selected. The others stay as they are.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn toggle<T>(&self, row: &Row<T>) {
        self.0.toggle(Row::id(row));
    }
    /// Selects the rows with these IDs and no others. The active row stays.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn set(&self, rows: impl IntoIterator<Item = RowId>) {
        self.0.select_all(rows.into_iter().collect());
    }
    /// Selects no row.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn clear(&self) {
        self.0.set(None);
    }
    /// The selected rows, in no certain order. For the order of the list, go through its rows and
    /// ask [`Self::is_selected`].
    pub fn get(&self) -> Vec<RowId> {
        self.0.follow();
        self.0.rows()
    }
    /// The number of selected rows.
    pub fn len(&self) -> usize {
        self.0.follow();
        self.0.len()
    }
    /// Whether no row is selected.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Computes a value from the selected rows, see [`derive()`](crate::derive()).
    #[track_caller]
    pub fn derive<R: PartialEq + 'static>(
        &self,
        f: impl Fn(&[RowId]) -> R + 'static,
    ) -> Derived<R> {
        let selection = self.clone();
        derive(move || f(&selection.get()))
    }
    /// The row that the arrow keys move from. It does not have to be selected.
    pub fn active(&self) -> Option<RowId> {
        self.0.follow();
        self.0.now()
    }
    /// Whether a row is selected. A binding of a row that asks this runs only when the answer for
    /// its row can have changed.
    pub fn is_selected<T>(&self, row: &Row<T>) -> bool {
        self.0.follow_row();
        self.0.contains(Row::id(row))
    }
}
