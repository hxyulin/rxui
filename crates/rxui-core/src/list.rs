//! Lists that record their changes.
use crate::{
    follow::{
        Derive, DeriveSlot, Follow, Followed, attach_derive, count_set, prepare_queues,
        request_sweep, run_derives,
    },
    hot,
    seal::{Core, Sealed, identity},
    trace,
    value::{Derived, Source, change_in, derive, read_in},
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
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
    /// Slots of rows that were removed one by one. Someone can still have such a row, to insert it
    /// again with its ID. The slot is free when nobody has.
    removed: Vec<(u32, Weak<T>)>,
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
            removed: self.removed.clone(),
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
    /// Notes the slot of a removed row.
    fn note_removed(&mut self, row: &Row<T>) {
        if self.removed.len() == self.removed.capacity() {
            let gone = self
                .removed
                .extract_if(.., |(_, data)| data.strong_count() == 0);
            self.free.extend(gone.map(|(slot, _)| slot));
        }
        self.removed.push((row.id.slot, Rc::downgrade(&row.data)));
    }
    /// Takes the slot of a row that comes back. Returns false if another row has it.
    fn take_slot(&mut self, slot: u32) -> bool {
        if let Some(at) = self.removed.iter().rposition(|(s, _)| *s == slot) {
            self.removed.swap_remove(at);
            return true;
        }
        let at = self.free.iter().rposition(|s| *s == slot);
        at.map(|at| self.free.swap_remove(at)).is_some()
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
/// A clone is another handle to the same list, and `==` compares the handles, as for a
/// [`Value`](crate::Value).
///
/// ```
/// # extern crate rxui_core as rxui;
/// use rxui::ListValue;
/// let names = ListValue::from(["Ada", "Grace"]);
/// let id = names.push("Edsger");
/// names.update(id, |name| *name = "Barbara");
/// // `take` and `insert_row` are enough for an undo. The row keeps its ID.
/// let row = names.remove(id).unwrap();
/// names.insert_row(0, row);
/// assert_eq!(names.position(id), Some(0));
/// ```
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
identity! {
    <T> ListValue<T>: |l: &Self| Rc::as_ptr(&l.0);
    <T> DerivedList<T>: |l: &Self| Rc::as_ptr(&l.0.0);
}
impl<T: 'static> Default for ListValue<T> {
    #[cfg_attr(feature = "devtools", track_caller)]
    fn default() -> Self {
        Self::new()
    }
}
impl<T: 'static> From<Vec<T>> for ListValue<T> {
    #[cfg_attr(feature = "devtools", track_caller)]
    fn from(rows: Vec<T>) -> Self {
        Self::from_iter(rows)
    }
}
impl<T: 'static, const N: usize> From<[T; N]> for ListValue<T> {
    #[cfg_attr(feature = "devtools", track_caller)]
    fn from(rows: [T; N]) -> Self {
        Self::from_iter(rows)
    }
}
impl<T: 'static> Extend<T> for &ListValue<T> {
    #[cfg_attr(feature = "devtools", track_caller)]
    fn extend<I: IntoIterator<Item = T>>(&mut self, rows: I) {
        ListValue::extend(self, rows);
    }
}
impl<T: 'static> FromIterator<T> for ListValue<T> {
    #[cfg_attr(feature = "devtools", track_caller)]
    fn from_iter<I: IntoIterator<Item = T>>(rows: I) -> Self {
        let mut all = Rows {
            rows: Vec::new(),
            free: Vec::new(),
            removed: Vec::new(),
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
        let inner = Rc::new(Inner {
            follow: Follow::new(),
            rows: RefCell::new(all),
        });
        trace::note_source::<Self>(&inner);
        Self(inner)
    }
}
impl<T: 'static> ListValue<T> {
    /// Makes an empty list. `ListValue::from(vec)` and `collect` make one with rows.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn new() -> Self {
        Self::from_iter([])
    }
    fn follow(&self) {
        if self.0.follow.read() {
            request_sweep(self.0.clone());
        }
    }
    #[cfg_attr(any(debug_assertions, feature = "devtools"), track_caller)]
    fn change<R>(&self, f: impl FnOnce(&mut Rows<T>) -> R) -> R {
        let result = f(&mut change_in(&self.0.rows));
        count_set(&self.0.follow);
        self.0.follow.changed();
        result
    }
    /// Number of rows.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn len(&self) -> usize {
        self.follow();
        read_in(&self.0.rows).rows.len()
    }
    /// Whether there is no row.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Returns the row at a place. See also [`Self::get`].
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn get_at(&self, index: usize) -> Option<Row<T>> {
        self.follow();
        read_in(&self.0.rows).rows.get(index).cloned()
    }
    /// Reads all rows in place.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn with<R>(&self, f: impl FnOnce(&[Row<T>]) -> R) -> R {
        self.follow();
        f(&read_in(&self.0.rows).rows)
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
    /// Makes a filtered, sorted or shortened list. Its rows are rows of this one and keep their IDs, so
    /// a selection works for both. `f` changes a vector with the rows, and runs again when this list or
    /// a value that it reads changes.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// use rxui::{ListValue, Value};
    /// let names = ListValue::from(["Ada", "Grace", "Alan"]);
    /// let search = Value::new("A");
    /// let shown = names.derive_list({
    ///     let search = search.clone();
    ///     move |rows| rows.retain(|name| name.starts_with(search.get()))
    /// });
    /// assert_eq!(shown.len(), 2);
    /// search.set("G");
    /// assert_eq!(shown.len(), 1);
    /// ```
    ///
    /// # Panics
    /// Showing the list panics if `f` repeats a row.
    #[track_caller]
    pub fn derive_list(&self, f: impl Fn(&mut Vec<Row<T>>) + 'static) -> DerivedList<T> {
        derive_list(self.clone(), f)
    }
    /// Returns the row with an ID, if it still is in the list. This looks at all rows.
    pub fn get(&self, row: RowId) -> Option<Row<T>> {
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
    #[cfg_attr(any(debug_assertions, feature = "devtools"), track_caller)]
    pub fn insert(&self, index: usize, data: T) -> RowId {
        let len = read_in(&self.0.rows).rows.len();
        assert!(
            index <= len,
            "row {index} is after the end of a list with {len} rows"
        );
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
    #[cfg_attr(any(debug_assertions, feature = "devtools"), track_caller)]
    pub fn push(&self, data: T) -> RowId {
        let end = read_in(&self.0.rows).rows.len();
        self.insert(end, data)
    }
    /// Appends rows.
    #[cfg_attr(any(debug_assertions, feature = "devtools"), track_caller)]
    pub fn extend(&self, rows: impl IntoIterator<Item = T>) {
        for data in rows {
            self.push(data);
        }
    }
    /// Inserts a row that [`Self::remove`] or [`Self::remove_at`] gave, for example to undo that. It keeps
    /// its ID, which this returns. Only a row that is in the list already, or that comes from another
    /// one, can get a new ID.
    ///
    /// # Panics
    /// If `index` is larger than the length.
    #[cfg_attr(any(debug_assertions, feature = "devtools"), track_caller)]
    pub fn insert_row(&self, index: usize, row: Row<T>) -> RowId {
        let len = read_in(&self.0.rows).rows.len();
        assert!(
            index <= len,
            "row {index} is after the end of a list with {len} rows"
        );
        self.change(|all| {
            let id = match all.take_slot(row.id.slot) {
                true => row.id,
                false => all.new_id(),
            };
            let row = Row { id, ..row };
            all.record(Step::Insert(index, id), Some(WeakRow::new(&row)));
            all.rows.insert(index, row);
            id
        })
    }
    /// Removes the row at a place and returns it. See also [`Self::remove`].
    ///
    /// # Panics
    /// If there is no such row.
    #[cfg_attr(any(debug_assertions, feature = "devtools"), track_caller)]
    pub fn remove_at(&self, index: usize) -> Row<T> {
        let len = read_in(&self.0.rows).rows.len();
        assert!(
            index < len,
            "there is no row {index} in a list with {len} rows"
        );
        self.change(|all| {
            let row = all.rows.remove(index);
            all.note_removed(&row);
            all.record(Step::Remove(index, row.id), None);
            row
        })
    }
    /// Removes the row with an ID, and returns it if it was in the list. This looks at all rows.
    #[cfg_attr(any(debug_assertions, feature = "devtools"), track_caller)]
    pub fn remove(&self, row: RowId) -> Option<Row<T>> {
        let index = self.place(row)?;
        Some(self.remove_at(index))
    }
    /// Removes the rows for which `f` returns `false`.
    #[cfg_attr(any(debug_assertions, feature = "devtools"), track_caller)]
    pub fn retain(&self, mut f: impl FnMut(&T) -> bool) {
        // `f` may read the list.
        let mut rows = read_in(&self.0.rows).rows.clone();
        rows.retain(|row| !f(row));
        if rows.is_empty() {
            return;
        }
        let gone: HashSet<RowId> = rows.into_iter().map(|row| row.id).collect();
        let old: Vec<Row<T>> = self.change(|all| {
            for at in (0..all.rows.len()).rev() {
                let id = all.rows[at].id;
                if gone.contains(&id) {
                    all.record(Step::Remove(at, id), None);
                    all.free.push(id.slot);
                }
            }
            let gone = all.rows.extract_if(.., |row| gone.contains(&row.id));
            gone.collect()
        });
        // This may run code of the application.
        drop(old);
    }
    /// Removes all rows.
    #[cfg_attr(any(debug_assertions, feature = "devtools"), track_caller)]
    pub fn clear(&self) {
        let old = self.change(|all| {
            all.forget();
            let old = std::mem::take(&mut all.rows);
            all.free.extend(old.iter().map(|row| row.id.slot));
            old
        });
        // This may run code of the application.
        drop(old);
    }
    /// Moves a row, so that it is at `to` afterwards.
    ///
    /// # Panics
    /// If one of the rows does not exist.
    #[cfg_attr(any(debug_assertions, feature = "devtools"), track_caller)]
    pub fn move_row(&self, from: usize, to: usize) {
        let len = read_in(&self.0.rows).rows.len();
        for row in [from, to] {
            assert!(row < len, "there is no row {row} in a list with {len} rows");
        }
        if from != to {
            self.change(|all| {
                let row = all.rows.remove(from);
                all.rows.insert(to, row);
                all.record(Step::Move(from, to), None);
            });
        }
    }
    /// Changes the row with an ID in place, and returns what `f` returns, or `None` if the row is gone.
    /// It stays the same row, and all its bindings run again. This looks at all rows, and `f` gets a
    /// clone, because others can still show the old data.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// # use rxui::ListValue;
    /// let counts = ListValue::from([1, 2]);
    /// let id = counts.push(3);
    /// counts.update(id, |n| *n += 1);
    /// assert_eq!(**counts.get(id).as_ref().unwrap(), 4);
    /// ```
    #[cfg_attr(any(debug_assertions, feature = "devtools"), track_caller)]
    pub fn update<R>(&self, row: RowId, f: impl FnOnce(&mut T) -> R) -> Option<R>
    where
        T: Clone,
    {
        let index = self.place(row)?;
        let mut data = T::clone(&read_in(&self.0.rows).rows[index]);
        let result = f(&mut data);
        // `f` may have changed the list.
        if let Some(index) = self.place(row) {
            self.set_at(index, data);
        }
        Some(result)
    }
    /// The index of a row, without following the list.
    fn place(&self, row: RowId) -> Option<usize> {
        read_in(&self.0.rows).rows.iter().position(|r| r.id == row)
    }
    /// Replaces the data of the row at a place. It stays the same row, and all its bindings run again.
    ///
    /// # Panics
    /// If there is no such row.
    #[cfg_attr(any(debug_assertions, feature = "devtools"), track_caller)]
    pub fn set_at(&self, index: usize, data: T) {
        let len = read_in(&self.0.rows).rows.len();
        assert!(
            index < len,
            "there is no row {index} in a list with {len} rows"
        );
        self.change(|all| {
            let old = std::mem::replace(&mut all.rows[index].data, Rc::new(data));
            let row = WeakRow::new(&all.rows[index]);
            all.record(Step::Set(index), Some(row));
            old
        });
    }
    /// Replaces all rows. A row with the same key as an old one stays the same row, and counts
    /// as changed only if its data differs. Of rows with equal keys, only the first can stay.
    #[cfg_attr(any(debug_assertions, feature = "devtools"), track_caller)]
    pub fn replace<K: Hash + Eq>(&self, rows: impl IntoIterator<Item = T>, key: impl Fn(&T) -> K)
    where
        T: PartialEq,
    {
        let mut next = read_in(&self.0.rows).snapshot();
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
        let all = read_in(&self.0.rows);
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

/// A list whose rows are all in memory: a [`ListValue`] or a [`DerivedList`]. [`Ui::each`](crate::Ui::each)
/// takes it. Only RXUI implements it.
pub trait StoredList<T>: Sealed {
    #[doc(hidden)]
    fn list(&self, _: Core) -> ListValue<T>;
}
impl<T> From<&ListValue<T>> for DerivedList<T> {
    /// The same rows, in a list that nobody can change through this.
    fn from(list: &ListValue<T>) -> Self {
        Self(list.clone())
    }
}
impl<T> From<&DerivedList<T>> for DerivedList<T> {
    fn from(list: &DerivedList<T>) -> Self {
        list.clone()
    }
}
impl<T> StoredList<T> for &ListValue<T> {
    fn list(&self, _: Core) -> ListValue<T> {
        (*self).clone()
    }
}
impl<T> StoredList<T> for &DerivedList<T> {
    fn list(&self, _: Core) -> ListValue<T> {
        self.0.clone()
    }
}

/// A list that is computed from another one, by [`ListValue::derive_list`] or
/// [`Value::derive_list_by`](crate::Value::derive_list_by). `==` compares the handles.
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
    /// Number of rows.
    pub fn len(&self) -> usize {
        self.with(<[_]>::len)
    }
    /// Whether there is no row.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Returns the row at a place. See also [`Self::get`].
    pub fn get_at(&self, index: usize) -> Option<Row<T>> {
        self.with(|rows| rows.get(index).cloned())
    }
    /// Returns the row with an ID, if it is in the list. This looks at all rows.
    pub fn get(&self, row: RowId) -> Option<Row<T>> {
        self.with(|rows| rows.iter().find(|r| r.id == row).cloned())
    }
    /// The place of a row. This looks at all rows.
    pub fn position(&self, row: RowId) -> Option<usize> {
        self.with(|rows| rows.iter().position(|r| r.id == row))
    }
    /// Makes another list from this one, see [`ListValue::derive_list`].
    #[track_caller]
    pub fn derive_list(&self, f: impl Fn(&mut Vec<Row<T>>) + 'static) -> Self {
        derive_list(self.0.clone(), f)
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
            hot::call(|| (self.f)(&mut rows));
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
            list.follow.changed_at(list.follow.info.made());
            drop(old);
        }
    }
}
#[track_caller]
fn derive_list<T: 'static>(
    source: ListValue<T>,
    f: impl Fn(&mut Vec<Row<T>>) + 'static,
) -> DerivedList<T> {
    prepare_queues();
    let list = ListValue::new();
    let node = Rc::new(ListNode {
        source,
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
            self.source.with(|new| {
                let mut next = {
                    let current = list.rows.borrow();
                    if current.rows.len() == new.len()
                        && current.rows.iter().zip(new).all(|(old, new)| **old == *new)
                    {
                        return None;
                    }
                    current.snapshot()
                };
                hot::call(|| next.replace(new.iter().cloned(), &self.key));
                Some(next)
            })
        });
        if let Some(next) = next {
            let old = list.rows.borrow_mut().commit(next);
            list.follow.changed_at(list.follow.info.made());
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
/// See [`Value::derive_list_by`](crate::Value::derive_list_by).
#[track_caller]
pub(crate) fn derive_rows<
    S: Source<Item = Vec<T>>,
    T: Clone + PartialEq + 'static,
    K: Hash + Eq,
>(
    source: &S,
    key: impl Fn(&T) -> K + 'static,
) -> DerivedList<T> {
    prepare_queues();
    let list = ListValue::new();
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
