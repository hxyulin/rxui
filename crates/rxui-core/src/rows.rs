//! Rows that are not in memory: a list asks for the ones that it shows.
use crate::{
    follow::{Follow, Followed, count_set, request_sweep},
    list::{DerivedList, ListValue, Row, RowId},
    trace,
    value::Source,
};
use rustc_hash::FxHashMap;
use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
};

/// Gives rows to a list that shows only some of them, such as the lines of a large file or the open
/// nodes of a tree. [`LazyList`] is the handle that a list takes.
///
/// These functions run while the list lays itself out, so they must not wait. A row that has to be
/// loaded can be a variant: the item is an `Option`, [`Self::row`] asks a thread and returns none,
/// and the message of the thread calls [`LazyList::update`].
///
/// They do not follow what they read, and they must not call [`LazyList::update`] themselves.
pub trait RowSource: 'static {
    /// The data of a row. After an update, only the rows on the screen that differ run their
    /// bindings again.
    type Item: PartialEq + 'static;
    /// Number of rows.
    fn len(&self) -> usize;
    /// Names a row for as long as it exists, wherever it is. No two rows have the same key. It is
    /// cheap, because some lists ask for the keys of all rows.
    fn key(&self, at: usize) -> u64;
    /// Makes the data of a row. This only runs for rows near the visible ones.
    fn row(&self, at: usize) -> Self::Item;
    /// Whether there is no row.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Finds a row, which probably is near the place `last`.
    ///
    /// The list calls this after updates, for the first visible row and the selected one. Without
    /// an own implementation, it looks at all keys if the row is gone. Keys that are in order allow
    /// a binary search.
    fn position(&self, key: u64, last: usize) -> Option<usize> {
        outward(last, self.len()).find(|at| self.key(*at) == key)
    }
}
/// All places below `len`, and first those near `last`.
pub(crate) fn outward(last: usize, len: usize) -> impl Iterator<Item = usize> {
    let last = last.min(len);
    let both = (0..=len).flat_map(move |by| [last.checked_sub(by), Some(last + by)]);
    both.flatten().filter(move |at| *at < len)
}

struct Inner<S> {
    follow: Follow,
    source: RefCell<S>,
    /// Number of updates.
    version: Cell<u64>,
}
impl<S> Followed for Inner<S> {
    fn follow(&self) -> &Follow {
        &self.follow
    }
}
/// Rows that a [`RowSource`] makes when a list shows them. Use it like a [`ListValue`]:
/// `ui.list(&rows, 20., ..)`.
///
/// - Rows of different heights need [`RowHeight::measured`](crate::RowHeight::measured), which
///   reads the keys of all rows after each update and keeps nine bytes for each.
/// - A [`MultiSelection`](crate::MultiSelection) reads the keys of all rows after each update while
///   something is selected.
/// - [`ListValue::derive_list`] and [`Ui::each`](crate::Ui::each) do not take it, because
///   they need all rows.
///
/// A clone is another handle to the same rows.
pub struct LazyList<S>(Rc<Inner<S>>);
impl<S> Clone for LazyList<S> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<S> fmt::Debug for LazyList<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let version = self.0.version.get();
        f.debug_struct("LazyList")
            .field("updates", &version)
            .finish()
    }
}
impl<S: RowSource> LazyList<S> {
    /// Makes a handle.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn new(source: S) -> Self {
        let inner = Rc::new(Inner {
            follow: Follow::new(),
            source: RefCell::new(source),
            version: Cell::new(0),
        });
        trace::note_source::<Self>(&inner);
        Self(inner)
    }
    /// Changes the source. Lists then ask again for the rows that they show.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn update<R>(&self, f: impl FnOnce(&mut S) -> R) -> R {
        let result = f(&mut self.0.source.borrow_mut());
        self.0.version.set(self.0.version.get() + 1);
        count_set(&self.0.follow);
        self.0.follow.changed();
        result
    }
    /// Reads the source in place. What runs now follows it.
    pub fn with<R>(&self, f: impl FnOnce(&S) -> R) -> R {
        if self.0.follow.read() {
            request_sweep(self.0.clone());
        }
        f(&self.0.source.borrow())
    }
}
impl<S: RowSource> Source for LazyList<S> {
    type Item = S;
    fn read<R>(&self, f: impl FnOnce(&S) -> R) -> R {
        self.with(f)
    }
}

/// The rows of a list of any kind.
pub(crate) enum Shown<T> {
    List(ListValue<T>),
    Source(Box<dyn Pull<T>>),
}
/// [`Pulls`] without the type of the source.
pub(crate) trait Pull<T> {
    /// Number of rows. The caller follows it.
    fn len(&self) -> usize;
    /// Whether nothing changed since [`Self::note_seen`].
    fn is_current(&self) -> bool;
    /// The list has compared its rows. It does not get here if a function of the source panics.
    fn note_seen(&self);
    fn id(&self, at: usize) -> RowId;
    fn position(&self, id: RowId, last: usize) -> Option<usize>;
    /// The rows that should exist now, and no others.
    fn pull(&self, places: &[usize]) -> Vec<Row<T>>;
    /// A row that does not have to exist after this.
    fn look(&self, at: usize) -> Row<T>;
}
/// What one list has of a source.
struct Pulls<S: RowSource> {
    rows: LazyList<S>,
    /// The rows that exist now, so that scrolling does not make them again.
    known: RefCell<FxHashMap<RowId, Row<S::Item>>>,
    /// The version of `known`.
    pulled: Cell<Option<u64>>,
    /// The version of the last [`Self::note_seen`].
    seen: Cell<Option<u64>>,
}
impl<S: RowSource> Pull<S::Item> for Pulls<S> {
    fn len(&self) -> usize {
        self.rows.with(S::len)
    }
    fn is_current(&self) -> bool {
        self.seen.get() == Some(self.rows.0.version.get())
    }
    fn note_seen(&self) {
        self.seen.set(Some(self.rows.0.version.get()));
    }
    fn id(&self, at: usize) -> RowId {
        RowId::from_key(self.rows.0.source.borrow().key(at))
    }
    fn position(&self, id: RowId, last: usize) -> Option<usize> {
        self.rows.0.source.borrow().position(id.key(), last)
    }
    fn pull(&self, places: &[usize]) -> Vec<Row<S::Item>> {
        let source = self.rows.0.source.borrow();
        let now = Some(self.rows.0.version.get());
        let is_same = self.pulled.replace(now) == now;
        let mut known = self.known.borrow_mut();
        let pull = |&at: &usize| {
            let id = RowId::from_key(source.key(at));
            let old = known.get(&id);
            if let Some(row) = old.filter(|_| is_same) {
                return row.clone();
            }
            let data = source.row(at);
            let old = old.filter(|old| ***old == data).cloned();
            old.unwrap_or_else(|| Row::new(id, data))
        };
        let rows: Vec<_> = places.iter().map(pull).collect();
        *known = rows.iter().map(|row| (Row::id(row), row.clone())).collect();
        rows
    }
    fn look(&self, at: usize) -> Row<S::Item> {
        let is_same = self.pulled.get() == Some(self.rows.0.version.get());
        let id = self.id(at);
        let known = is_same.then(|| self.known.borrow().get(&id).cloned());
        known
            .flatten()
            .unwrap_or_else(|| Row::new(id, self.rows.0.source.borrow().row(at)))
    }
}

/// What [`Ui::list`](crate::Ui::list) shows: a [`ListValue`], a [`DerivedList`] or [`LazyList`].
pub trait AnyList<T>: private::Show<T> {}
mod private {
    pub trait Show<T> {
        #[doc(hidden)]
        #[expect(private_interfaces, reason = "only this crate calls it")]
        fn shown(&self) -> super::Shown<T>;
    }
}
impl<T> AnyList<T> for &ListValue<T> {}
impl<T> AnyList<T> for &DerivedList<T> {}
impl<S: RowSource> AnyList<S::Item> for &LazyList<S> {}
#[expect(private_interfaces, reason = "only this crate calls it")]
impl<T> private::Show<T> for &ListValue<T> {
    fn shown(&self) -> Shown<T> {
        Shown::List((*self).clone())
    }
}
#[expect(private_interfaces, reason = "only this crate calls it")]
impl<T> private::Show<T> for &DerivedList<T> {
    fn shown(&self) -> Shown<T> {
        Shown::List(crate::StoredList::list(self, crate::seal::CORE))
    }
}
#[expect(private_interfaces, reason = "only this crate calls it")]
impl<S: RowSource> private::Show<S::Item> for &LazyList<S> {
    fn shown(&self) -> Shown<S::Item> {
        Shown::Source(Box::new(Pulls {
            rows: (*self).clone(),
            known: RefCell::default(),
            pulled: Cell::new(None),
            seen: Cell::new(None),
        }))
    }
}
