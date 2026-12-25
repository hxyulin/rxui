//! Rows of a list, made from one template.
use crate::{
    entity::{Cx, Entity},
    follow::Follower,
    input::EventState,
    list::{Change, ListValue, Row, RowId},
    record::{Fill, Run, Setting, Site},
    scene::Paint,
    view::Ui,
    words::{Out, Words},
};
use std::{
    cell::{Cell, RefCell},
    fmt,
    ops::Range,
    rc::Rc,
};

/// A change of the rows, without their type. The new row of a step is in the [`RowSet`].
#[derive(Clone, Copy, Debug)]
pub(crate) enum Step {
    Insert(usize, RowId),
    Remove(usize),
    Move(usize, usize),
    Set(usize),
}
#[derive(Debug)]
pub(crate) enum Pulled {
    Steps(Vec<Step>),
    /// All rows that should be shown.
    All(Vec<RowId>),
}

/// The typed side of a list. A record is the number of a row on the screen.
pub(crate) trait RowSet {
    /// Number of rows, also of those that are not shown.
    fn len(&self) -> usize;
    /// Returns what changed since the last call.
    fn pull(&self) -> Pulled;
    /// Returns some of the rows.
    fn pull_range(&self, range: Range<usize>) -> Vec<RowId>;
    /// Gives row `pulled` of the last pull to a record. Returns whether its data changed.
    fn assign(&self, pulled: usize, record: u32) -> bool;
    fn release(&self, record: u32);
    fn run(&self, bind: u16, record: u32, out: &mut Out) -> Setting;
    fn call(&self, listener: u16, record: u32, event: &EventState);
    fn part(&self, part: u16, record: u32) -> Fill;
    fn selected(&self) -> Option<RowId>;
}

pub(crate) type TextFn<V, T> = fn(&V, &Row<T>, &mut Out) -> fmt::Result;
pub(crate) enum RowBind<V, T> {
    Text(TextFn<V, T>),
    Number(fn(&V, &Row<T>) -> f32, fn(f32) -> Setting),
    Paint(fn(&V, &Row<T>) -> Paint, fn(Paint) -> Setting),
    Shared(Run),
}
/// A listener for clicks, the only event that rows have in the slice.
pub(crate) type RowClick<V, T> = fn(&mut V, &Row<T>, &mut Cx<'_, V>);
pub(crate) enum RowPart<V: 'static, T> {
    Part(fn(&V, &Row<T>, &mut Ui<'_, V>)),
    When(fn(&V, &Row<T>) -> bool, fn(&V, &Row<T>, &mut Ui<'_, V>)),
}
/// The functions of a template.
pub struct RowFns<V: 'static, T> {
    pub(crate) binds: Vec<RowBind<V, T>>,
    pub(crate) clicks: Vec<RowClick<V, T>>,
    pub(crate) parts: Vec<RowPart<V, T>>,
}
impl<V, T> Default for RowFns<V, T> {
    fn default() -> Self {
        Self {
            binds: Vec::new(),
            clicks: Vec::new(),
            parts: Vec::new(),
        }
    }
}
pub(crate) struct TypedRows<V: 'static, T> {
    entity: Entity<V>,
    list: ListValue<T>,
    fns: RowFns<V, T>,
    items: RefCell<Vec<Option<Row<T>>>>,
    pulled: RefCell<Vec<Option<Row<T>>>>,
    seen: Cell<Option<u64>>,
}
impl<V, T> TypedRows<V, T> {
    pub fn new(entity: Entity<V>, list: ListValue<T>, fns: RowFns<V, T>) -> Self {
        Self {
            entity,
            list,
            fns,
            items: RefCell::default(),
            pulled: RefCell::default(),
            seen: Cell::new(None),
        }
    }
}
impl<V: 'static, T: 'static> TypedRows<V, T> {
    fn row(&self, record: u32) -> Row<T> {
        self.items.borrow()[record as usize]
            .clone()
            .expect("the record is in use")
    }
}
impl<V: 'static, T: 'static> RowSet for TypedRows<V, T> {
    fn len(&self) -> usize {
        self.list.len()
    }
    fn pull(&self) -> Pulled {
        let mut pulled = self.pulled.borrow_mut();
        pulled.clear();
        if let Some(changes) = self.list.changes_since(&self.seen) {
            let steps = changes.into_iter().map(|change| {
                let (step, row) = match change {
                    Change::Insert(at, row) => (Step::Insert(at, Row::id(&row)), Some(row)),
                    Change::Remove(at) => (Step::Remove(at), None),
                    Change::Move(from, to) => (Step::Move(from, to), None),
                    Change::Set(at, row) => (Step::Set(at), Some(row)),
                };
                pulled.push(row);
                step
            });
            return Pulled::Steps(steps.collect());
        }
        self.list.with(|rows| {
            pulled.extend(rows.iter().cloned().map(Some));
            Pulled::All(rows.iter().map(Row::id).collect())
        })
    }
    fn pull_range(&self, range: Range<usize>) -> Vec<RowId> {
        self.list.with(|rows| {
            let rows = &rows[range];
            let mut pulled = self.pulled.borrow_mut();
            pulled.clear();
            pulled.extend(rows.iter().cloned().map(Some));
            rows.iter().map(Row::id).collect()
        })
    }
    fn assign(&self, pulled: usize, record: u32) -> bool {
        let row = self.pulled.borrow_mut()[pulled]
            .take()
            .expect("each pulled row is assigned once");
        let mut items = self.items.borrow_mut();
        if items.len() <= record as usize {
            items.resize_with(record as usize + 1, || None);
        }
        let old = items[record as usize].replace(row.clone());
        !old.is_some_and(|old| std::ptr::eq(&*old, &*row))
    }
    fn release(&self, record: u32) {
        let row = self
            .items
            .borrow_mut()
            .get_mut(record as usize)
            .and_then(Option::take);
        // Dropping the data may run code of the application.
        drop(row);
    }
    fn run(&self, bind: u16, record: u32, out: &mut Out) -> Setting {
        let bind = &self.fns.binds[bind as usize];
        if let RowBind::Shared(run) = bind {
            return run(out);
        }
        let items = self.items.borrow();
        let row = items[record as usize]
            .as_ref()
            .expect("the record is in use");
        self.entity.peek(|view| match bind {
            RowBind::Text(f) => {
                f(view, row, out).expect("formatting a text works");
                Setting::Text
            }
            RowBind::Number(f, make) => make(f(view, row)),
            RowBind::Paint(f, make) => make(f(view, row)),
            RowBind::Shared(_) => unreachable!("handled above"),
        })
    }
    fn call(&self, listener: u16, record: u32, event: &EventState) {
        let row = self.row(record);
        self.entity.update_for(Some(event), |view, cx| {
            (self.fns.clicks[listener as usize])(view, &row, cx);
        });
    }
    fn part(&self, part: u16, record: u32) -> Fill {
        let (entity, row) = (self.entity.clone(), self.row(record));
        match self.fns.parts[part as usize] {
            RowPart::Part(f) => Rc::new(move |rec| {
                entity.read(|view| f(view, &row, &mut Ui::new(rec, &entity)));
            }),
            RowPart::When(condition, f) => Rc::new(move |rec| {
                entity.peek(|view| {
                    if condition(view, &row) {
                        f(view, &row, &mut Ui::new(rec, &entity));
                    }
                });
            }),
        }
    }
    fn selected(&self) -> Option<RowId> {
        self.list.selected_now()
    }
}

/// An element of a template, ready to be copied.
pub(crate) struct Part {
    pub kind: crate::tree::Kind,
    /// Offset of the parent in the row, or [`crate::record::NO_PARENT`].
    pub parent: u32,
    pub style: u32,
    pub text: Words,
    /// Number of the part in the [`RowSet`].
    pub content: Option<(u16, Site)>,
    pub needs_extra: bool,
}
/// A binding of a template: the offset of its element.
pub(crate) struct PartBind {
    pub part: u32,
    pub site: Site,
    /// It has read the selection of the list.
    pub reads_selection: bool,
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct Record {
    /// First element of the row. The others follow it.
    pub base: u32,
    pub id: RowId,
}
/// A list on the screen.
pub(crate) struct Each {
    /// What was recorded, to see whether a new template has the same structure.
    pub nodes: Rc<Vec<crate::record::Node>>,
    pub parts: Vec<Part>,
    pub binds: Vec<PartBind>,
    pub listeners: Vec<(u32, crate::record::Listener)>,
    pub rows: Rc<dyn RowSet>,
    pub records: Vec<Record>,
    pub free: Vec<u32>,
    /// Records in the order of the rows.
    pub order: Vec<u32>,
    /// Record for each [`RowId::slot`].
    pub by_slot: Vec<u32>,
    /// What each binding of each record read last.
    pub signatures: Vec<u32>,
    pub selected: Option<RowId>,
    /// Queued by the values that the list reads.
    pub me: Follower,
    /// The shown rows of a virtual list.
    pub range: Option<Range<usize>>,
}
impl Each {
    /// Whether rows of another template can go on with this one.
    pub fn has_structure_of(&self, other: &Self) -> bool {
        self.range.is_some() == other.range.is_some()
            && self.parts.len() == other.parts.len()
            && self.binds.len() == other.binds.len()
            && self.parts.iter().zip(&other.parts).all(|(a, b)| {
                a.kind == b.kind
                    && a.parent == b.parent
                    && a.content.is_some() == b.content.is_some()
            })
            && self
                .binds
                .iter()
                .zip(&other.binds)
                .all(|(a, b)| a.part == b.part)
    }
    pub fn record_of(&self, id: RowId) -> Option<u32> {
        let record = *self.by_slot.get(id.slot as usize)?;
        let live = record != u32::MAX && self.records[record as usize].id == id;
        live.then_some(record)
    }
}
