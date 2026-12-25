//! Lists that record their changes.
use crate::{
    follow::{
        Derive, DeriveSlot, Follow, Followed, attach_derive, count_set, prepare_queues,
        request_sweep, run_derives,
    },
    seal::{CORE, Core, Sealed},
    value::{Derived, Source, derive},
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fmt,
    hash::Hash,
    ops::Deref,
    rc::{Rc, Weak},
};

/// Names a row for its whole life. A new row never gets the ID of an old one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RowId {
    /// Rows that exist at the same time in one [`ListValue`] have different places.
    pub(crate) slot: u32,
    pub(crate) birth: u32,
}

impl RowId {
    /// The ID of the row of a [`RowSource`](crate::RowSource) that has this key.
    pub fn from_key(key: u64) -> Self {
        Self {
            slot: key as u32,
            birth: (key >> 32) as u32,
        }
    }
    /// The key of a row of a [`RowSource`](crate::RowSource). Rows of other lists have none, and
    /// give any number.
    pub fn key(self) -> u64 {
        u64::from(self.birth) << 32 | u64::from(self.slot)
    }
}

/// A row of a list. A clone is another handle to the same data.
pub struct Row<T> {
    id: RowId,
    data: Rc<T>,
}
impl<T> Row<T> {
    pub(crate) fn new(id: RowId, data: T) -> Self {
        let data = Rc::new(data);
        Self { id, data }
    }
    /// The ID of the row.
    pub fn id(this: &Self) -> RowId {
        this.id
    }
}
impl<T> Clone for Row<T> {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            data: self.data.clone(),
        }
    }
}
impl<T> Deref for Row<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.data
    }
}
impl<T: fmt::Debug> fmt::Debug for Row<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Row")
            .field("id", &self.id)
            .field("data", &self.data)
            .finish()
    }
}

/// One change, in the order in which they happened. It does not know the type of the rows, so
/// the code for it exists once.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Step {
    Insert(usize, RowId),
    Remove(usize, RowId),
    Move(usize, usize),
    Set(usize),
}
impl Step {
    /// The place of a row after the change, or none if it is gone.
    pub fn moved(self, row: usize) -> Option<usize> {
        match self {
            Self::Insert(at, _) => Some(row + (at <= row) as usize),
            Self::Remove(at, _) if at == row => None,
            Self::Remove(at, _) => Some(row - (at < row) as usize),
            Self::Move(from, to) if from == row => Some(to),
            Self::Move(from, to) => {
                let row = row - (from < row) as usize;
                Some(row + (to <= row) as usize)
            }
            Self::Set(_) => Some(row),
        }
    }
}
/// The log must not keep the data of rows that are gone.
struct WeakRow<T>(RowId, Weak<T>);
impl<T> WeakRow<T> {
    fn new(row: &Row<T>) -> Self {
        Self(row.id, Rc::downgrade(&row.data))
    }
    fn upgrade(&self) -> Option<Row<T>> {
        let data = self.1.upgrade()?;
        Some(Row { id: self.0, data })
    }
}
struct Rows<T> {
    rows: Vec<Row<T>>,
    free: Vec<u32>,
    slots: u32,
    changes: Vec<Step>,
    /// The new row of each change, if it has one.
    changed: Vec<Option<WeakRow<T>>>,
    /// Number of the first change in `changes`. A follower that saw less compares all rows.
    first: u64,
}
impl<T> Rows<T> {
    fn record(&mut self, change: Step, row: Option<WeakRow<T>>) {
        // Comparing all rows costs about as much as this many changes.
        if self.changes.len() > self.rows.len() / 4 + 32 {
            self.forget();
        }
        self.changes.push(change);
        self.changed.push(row);
    }
    fn forget(&mut self) {
        // One more, so that a follower that saw everything until now also compares.
        self.first += self.changes.len() as u64 + 1;
        self.changes.clear();
        self.changed.clear();
    }
    // Stage application callbacks on handles to the old rows. Keep the live log intact.
    fn snapshot(&self) -> Self {
        Self {
            rows: self.rows.clone(),
            slots: self.slots,
            free: self.free.clone(),
            first: self.first + self.changes.len() as u64,
            changes: Vec::new(),
            changed: Vec::new(),
        }
    }
    fn commit(&mut self, next: Self) -> Self {
        assert_eq!(
            next.first,
            self.first + self.changes.len() as u64 + 1,
            "list changed during replacement"
        );
        std::mem::replace(self, next)
    }
    /// See [`ListValue::replace`].
    fn replace<K: Hash + Eq>(&mut self, rows: impl IntoIterator<Item = T>, key: impl Fn(&T) -> K)
    where
        T: PartialEq,
    {
        let mut old: HashMap<K, Row<T>> = HashMap::with_capacity(self.rows.len());
        // Reuse the staged allocation for the replacement rows.
        for row in self.rows.drain(..) {
            match old.entry(key(&row)) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(row);
                }
                std::collections::hash_map::Entry::Occupied(_) => self.free.push(row.id.slot),
            }
        }
        for data in rows {
            let row = match old.remove(&key(&data)) {
                Some(row) if *row == data => row,
                Some(row) => Row {
                    id: row.id,
                    data: Rc::new(data),
                },
                None => Row {
                    id: self.new_id(),
                    data: Rc::new(data),
                },
            };
            self.rows.push(row);
        }
        self.free.extend(old.into_values().map(|row| row.id.slot));
        self.forget();
    }
    fn new_id(&mut self) -> RowId {
        let slot = self.free.pop().unwrap_or_else(|| {
            self.slots += 1;
            self.slots - 1
        });
        RowId {
            slot,
            birth: crate::follow::new_birth(),
        }
    }
}
struct Inner<T> {
    follow: Follow,
    rows: RefCell<Rows<T>>,
}
impl<T> Followed for Inner<T> {
    fn follow(&self) -> &Follow {
        &self.follow
    }
}

/// A list that records inserted, removed, moved and changed rows.
///
/// A clone is another handle to the same list.
pub struct ListValue<T>(Rc<Inner<T>>);
impl<T> Clone for ListValue<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<T> fmt::Debug for ListValue<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rows = self.0.rows.try_borrow().map_or(0, |r| r.rows.len());
        f.debug_struct("ListValue").field("len", &rows).finish()
    }
}
impl<T: 'static> Default for ListValue<T> {
    fn default() -> Self {
        Self::new([])
    }
}
impl<T: 'static> ListValue<T> {
    /// Makes a list.
    pub fn new(rows: impl IntoIterator<Item = T>) -> Self {
        let mut all = Rows {
            rows: Vec::new(),
            free: Vec::new(),
            slots: 0,
            changes: Vec::new(),
            changed: Vec::new(),
            first: 0,
        };
        all.rows = rows
            .into_iter()
            .map(|data| Row {
                id: all.new_id(),
                data: Rc::new(data),
            })
            .collect();
        Self(Rc::new(Inner {
            follow: Follow::new(),
            rows: RefCell::new(all),
        }))
    }
    fn follow(&self) {
        if self.0.follow.read() {
            request_sweep(self.0.clone());
        }
    }
    fn change<R>(&self, f: impl FnOnce(&mut Rows<T>) -> R) -> R {
        let result = f(&mut self.0.rows.borrow_mut());
        count_set();
        self.0.follow.changed();
        result
    }
    /// Number of rows.
    pub fn len(&self) -> usize {
        self.follow();
        self.0.rows.borrow().rows.len()
    }
    /// Whether there is no row.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Returns a row.
    pub fn get(&self, index: usize) -> Option<Row<T>> {
        self.follow();
        self.0.rows.borrow().rows.get(index).cloned()
    }
    /// Reads all rows in place.
    pub fn with<R>(&self, f: impl FnOnce(&[Row<T>]) -> R) -> R {
        self.follow();
        f(&self.0.rows.borrow().rows)
    }
    /// Computes a value from all rows, see [`derive()`](crate::derive()).
    #[track_caller]
    pub fn derive<R: PartialEq + 'static>(
        &self,
        f: impl Fn(&[Row<T>]) -> R + 'static,
    ) -> Derived<R> {
        let list = self.clone();
        derive(move || list.with(&f))
    }
    /// Finds a row, if it still is in the list. This looks at all rows.
    pub fn find(&self, row: RowId) -> Option<Row<T>> {
        self.with(|rows| rows.iter().find(|r| r.id == row).cloned())
    }
    /// The place of a row. This looks at all rows.
    pub fn position(&self, row: RowId) -> Option<usize> {
        self.with(|rows| rows.iter().position(|r| r.id == row))
    }
    /// Inserts a row and returns its ID.
    ///
    /// # Panics
    /// If `index` is larger than the length.
    pub fn insert(&self, index: usize, data: T) -> RowId {
        assert!(index <= self.0.rows.borrow().rows.len());
        self.change(|all| {
            let row = Row {
                id: all.new_id(),
                data: Rc::new(data),
            };
            let id = row.id;
            all.record(Step::Insert(index, id), Some(WeakRow::new(&row)));
            all.rows.insert(index, row);
            id
        })
    }
    /// Appends a row and returns its ID.
    pub fn push(&self, data: T) -> RowId {
        let end = self.0.rows.borrow().rows.len();
        self.insert(end, data)
    }
    /// Removes a row and returns it.
    ///
    /// # Panics
    /// If there is no such row.
    pub fn remove(&self, index: usize) -> Row<T> {
        self.change(|all| {
            let row = all.rows.remove(index);
            all.free.push(row.id.slot);
            all.record(Step::Remove(index, row.id), None);
            row
        })
    }
    /// Moves a row, so that it is at `to` afterwards.
    ///
    /// # Panics
    /// If one of the rows does not exist.
    pub fn move_row(&self, from: usize, to: usize) {
        let len = self.0.rows.borrow().rows.len();
        assert!(from < len && to < len);
        if from != to {
            self.change(|all| {
                let row = all.rows.remove(from);
                all.rows.insert(to, row);
                all.record(Step::Move(from, to), None);
            });
        }
    }
    /// Replaces the data of a row, which stays the same row. All its bindings run again.
    ///
    /// # Panics
    /// If there is no such row.
    pub fn set(&self, index: usize, data: T) {
        assert!(index < self.0.rows.borrow().rows.len());
        self.change(|all| {
            let old = std::mem::replace(&mut all.rows[index].data, Rc::new(data));
            let row = WeakRow::new(&all.rows[index]);
            all.record(Step::Set(index), Some(row));
            old
        });
    }
    /// Replaces all rows. A row with the same key as an old one stays the same row, and counts
    /// as changed only if its data differs. Of rows with equal keys, only the first can stay.
    pub fn replace<K: Hash + Eq>(&self, rows: impl IntoIterator<Item = T>, key: impl Fn(&T) -> K)
    where
        T: PartialEq,
    {
        let mut next = self.0.rows.borrow().snapshot();
        next.replace(rows, key);
        self.change(|all| all.commit(next));
    }

    /// Gives the changes since `seen`, or none if all rows have to be compared. `new` gets the
    /// new row of each change.
    pub(crate) fn changes_since(
        &self,
        seen: &Cell<Option<u64>>,
        new: &mut Vec<Option<Row<T>>>,
    ) -> Option<Vec<Step>> {
        self.follow();
        let all = self.0.rows.borrow();
        let end = all.first + all.changes.len() as u64;
        let from = seen
            .replace(Some(end))
            .and_then(|s| s.checked_sub(all.first))? as usize;
        let steps = all.changes.get(from..)?;
        for row in &all.changed[from..] {
            new.push(match row {
                Some(row) => Some(row.upgrade()?),
                None => None,
            });
        }
        Some(steps.to_vec())
    }
}

/// A [`ListValue`] or a [`DerivedList`].
/// Only RXUI implements it.
pub trait ListSource<T>: Sealed {
    #[doc(hidden)]
    fn list(&self, _: Core) -> ListValue<T>;
}
impl<T> ListSource<T> for &ListValue<T> {
    fn list(&self, _: Core) -> ListValue<T> {
        (*self).clone()
    }
}
impl<T> ListSource<T> for &DerivedList<T> {
    fn list(&self, _: Core) -> ListValue<T> {
        self.0.clone()
    }
}

/// A list that is computed from another one. See [`derive_list`].
pub struct DerivedList<T>(ListValue<T>);
impl<T> Clone for DerivedList<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<T> fmt::Debug for DerivedList<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("DerivedList").field(&self.0).finish()
    }
}
impl<T: 'static> DerivedList<T> {
    /// Reads all rows in place, with all changes so far.
    pub fn with<R>(&self, f: impl FnOnce(&[Row<T>]) -> R) -> R {
        run_derives();
        self.0.with(f)
    }
    /// Computes a value from all rows, see [`derive()`](crate::derive()).
    #[track_caller]
    pub fn derive<R: PartialEq + 'static>(
        &self,
        f: impl Fn(&[Row<T>]) -> R + 'static,
    ) -> Derived<R> {
        let list = self.clone();
        derive(move || list.with(&f))
    }
}
struct ListNode<T, F> {
    source: ListValue<T>,
    list: Weak<Inner<T>>,
    slot: DeriveSlot,
    f: F,
}
impl<T: 'static, F: Fn(&mut Vec<Row<T>>)> ListNode<T, F> {
    fn rows(&self) -> Vec<Row<T>> {
        self.slot.track(|| {
            let mut rows = self.source.with(<[Row<T>]>::to_vec);
            (self.f)(&mut rows);
            rows
        })
    }
}
impl<T: 'static, F: Fn(&mut Vec<Row<T>>)> Derive for ListNode<T, F> {
    fn busy(&self) -> bool {
        self.list
            .upgrade()
            .is_some_and(|list| list.rows.try_borrow_mut().is_err())
    }
    fn run(&self) {
        let new = self.rows();
        let Some(list) = self.list.upgrade() else {
            return;
        };
        let mut all = list.rows.borrow_mut();
        let same = |(a, b): (&Row<T>, &Row<T>)| a.id == b.id && Rc::ptr_eq(&a.data, &b.data);
        if all.rows.len() != new.len() || !all.rows.iter().zip(&new).all(same) {
            let old = std::mem::replace(&mut all.rows, new);
            all.forget();
            drop(all);
            list.follow.changed();
            drop(old);
        }
    }
}
/// Makes a filtered, sorted or shortened list from a [`ListValue`] or another derived one. Its rows
/// are rows of the source and keep their IDs, so a selection works for both. `f` changes the rows of
/// the source, and runs again when the source or a value that it reads changes.
///
/// # Panics
/// Showing the list panics if `f` repeats a row.
#[track_caller]
pub fn derive_list<T: 'static>(
    source: impl ListSource<T>,
    f: impl Fn(&mut Vec<Row<T>>) + 'static,
) -> DerivedList<T> {
    prepare_queues();
    let list = ListValue::new([]);
    let node = Rc::new(ListNode {
        source: source.list(CORE),
        list: Rc::downgrade(&list.0),
        slot: DeriveSlot::new(),
        f,
    });
    list.0.rows.borrow_mut().rows = node.rows();
    attach_derive(&list.0.follow, &node.slot, node.clone());
    DerivedList(list)
}

struct RowsNode<S, T, F> {
    source: S,
    list: Weak<Inner<T>>,
    slot: DeriveSlot,
    key: F,
}
impl<S, T, K, F> RowsNode<S, T, F>
where
    S: Source<Item = Vec<T>>,
    T: Clone + PartialEq + 'static,
    K: Hash + Eq,
    F: Fn(&T) -> K,
{
    fn update(&self, list: &Inner<T>) {
        let next = self.slot.track(|| {
            self.source.read(|new| {
                let mut next = {
                    let current = list.rows.borrow();
                    if current.rows.len() == new.len()
                        && current.rows.iter().zip(new).all(|(old, new)| **old == *new)
                    {
                        return None;
                    }
                    current.snapshot()
                };
                next.replace(new.iter().cloned(), &self.key);
                Some(next)
            })
        });
        if let Some(next) = next {
            let old = list.rows.borrow_mut().commit(next);
            list.follow.changed();
            drop(old);
        }
    }
}
impl<S, T, K, F> Derive for RowsNode<S, T, F>
where
    S: Source<Item = Vec<T>>,
    T: Clone + PartialEq + 'static,
    K: Hash + Eq,
    F: Fn(&T) -> K,
{
    fn busy(&self) -> bool {
        self.list
            .upgrade()
            .is_some_and(|list| list.rows.try_borrow_mut().is_err())
    }
    fn run(&self) {
        if let Some(list) = self.list.upgrade() {
            self.update(&list);
        }
    }
}
/// Makes a list from a [`Value`](crate::Value) or a [`Derived`] with a vector. `key` names each
/// item: a row stays the same row as long as the vector has an item with its key, and only a row
/// whose item differs runs its bindings again. Of items with equal keys, only the first can stay.
///
/// Each change compares and may clone all items. So a [`ListValue`] suits a list that changes
/// often or has many rows. Call this for a field or in `build`. In a part, each run makes new rows.
#[track_caller]
pub fn derive_rows<S: Source<Item = Vec<T>>, T: Clone + PartialEq + 'static, K: Hash + Eq>(
    source: &S,
    key: impl Fn(&T) -> K + 'static,
) -> DerivedList<T> {
    prepare_queues();
    let list = ListValue::new([]);
    let node = Rc::new(RowsNode {
        source: source.clone(),
        list: Rc::downgrade(&list.0),
        slot: DeriveSlot::new(),
        key,
    });
    node.update(&list.0);
    attach_derive(&list.0.follow, &node.slot, node.clone());
    DerivedList(list)
}
