//! Rows of a list, made from one template.
#[cfg(feature = "accessibility")]
use crate::access::Fact;
use crate::{
    access::RowFact,
    entity::{Cx, Entity},
    follow::Follower,
    input::EventState,
    list::{ListValue, Row, RowId, Step},
    record::{Fill, Run, Setting, Site},
    scene::Paint,
    selection::Selection,
    view::Ui,
    words::{Out, Words},
};
use std::{
    cell::{Cell, RefCell},
    fmt,
    ops::Range,
    rc::Rc,
};

/// What changed. The new row of a step is in the [`RowSet`].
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
    fn pull_rows(&self, places: &[usize]) -> Vec<RowId>;
    /// The place of a row, which is probably still `last`.
    fn position(&self, id: RowId, last: usize) -> Option<usize>;
    /// Runs a function for assistive technology.
    #[cfg(feature = "accessibility")]
    fn fact(&self, fact: u16, record: u32, out: &mut Out) -> Fact;
    /// Gives row `pulled` of the last pull to a record. Returns whether its data changed.
    fn assign(&self, pulled: usize, record: u32) -> bool;
    fn release(&self, record: u32);
    fn run(&self, bind: u16, record: u32, out: &mut Out) -> Setting;
    fn call(&self, listener: u16, record: u32, event: &EventState);
    fn part(&self, part: u16, record: u32) -> Fill;
}

/// Computes a property of a row.
pub(crate) type RowGet<V, T, R> = Box<dyn Fn(&V, &Row<T>) -> R>;
/// Writes a text of a row.
pub(crate) type RowText<V, T> = Box<dyn Fn(&V, &Row<T>, &mut Out) -> fmt::Result>;
/// Records the content of a part of a row.
pub(crate) type RowFill<V, T> = Box<dyn Fn(&V, &Row<T>, &mut Ui<'_, V>)>;
pub(crate) enum RowBind<V, T> {
    Text(RowText<V, T>),
    Number(RowGet<V, T, f32>, fn(f32) -> Setting),
    Paint(RowGet<V, T, Paint>, fn(Paint) -> Setting),
    Bool(RowGet<V, T, bool>, fn(bool) -> Setting),
    Shared(Run),
}
pub(crate) type RowCall<V, T> = Box<dyn Fn(&mut V, &Row<T>, &EventState, &mut Cx<'_, V>)>;
pub(crate) struct RowPart<V: 'static, T> {
    /// Shows nothing if this is false.
    pub condition: Option<RowGet<V, T, bool>>,
    pub fill: RowFill<V, T>,
}
/// The functions of a template. They exist once for each list, not for each row.
pub struct RowFns<V: 'static, T> {
    pub(crate) binds: Vec<RowBind<V, T>>,
    pub(crate) listeners: Vec<RowCall<V, T>>,
    /// Rows share them, because the content of a part keeps its function.
    pub(crate) parts: Vec<Rc<RowPart<V, T>>>,
    pub(crate) facts: Vec<RowFact<V, T>>,
}
impl<V, T> Default for RowFns<V, T> {
    fn default() -> Self {
        Self {
            binds: Vec::new(),
            listeners: Vec::new(),
            parts: Vec::new(),
            facts: Vec::new(),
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
        if let Some(steps) = self.list.changes_since(&self.seen, &mut pulled) {
            return Pulled::Steps(steps);
        }
        pulled.clear();
        self.list.with(|rows| {
            pulled.extend(rows.iter().cloned().map(Some));
            Pulled::All(rows.iter().map(Row::id).collect())
        })
    }
    fn pull_rows(&self, places: &[usize]) -> Vec<RowId> {
        self.list.with(|rows| {
            let mut pulled = self.pulled.borrow_mut();
            pulled.clear();
            pulled.extend(places.iter().map(|at| Some(rows[*at].clone())));
            places.iter().map(|at| Row::id(&rows[*at])).collect()
        })
    }
    fn position(&self, id: RowId, last: usize) -> Option<usize> {
        self.list.with(|rows| {
            let is_same = rows.get(last).is_some_and(|row| Row::id(row) == id);
            let find = || rows.iter().position(|row| Row::id(row) == id);
            if is_same { Some(last) } else { find() }
        })
    }
    #[cfg(feature = "accessibility")]
    fn fact(&self, fact: u16, record: u32, out: &mut Out) -> Fact {
        let row = self.row(record);
        self.entity
            .peek(|view| self.fns.facts[fact as usize].run(view, &row, out))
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
            RowBind::Bool(f, make) => make(f(view, row)),
            RowBind::Shared(_) => unreachable!("handled above"),
        })
    }
    fn call(&self, listener: u16, record: u32, event: &EventState) {
        let row = self.row(record);
        self.entity.update_for(Some(event), |view, cx| {
            (self.fns.listeners[listener as usize])(view, &row, event, cx);
        });
    }
    fn part(&self, part: u16, record: u32) -> Fill {
        let (entity, row) = (self.entity.clone(), self.row(record));
        let part = self.fns.parts[part as usize].clone();
        Rc::new(move |rec| {
            let mut show = |view: &V| (part.fill)(view, &row, &mut Ui::new(rec, &entity));
            match &part.condition {
                None => entity.read(show),
                Some(condition) => entity.read(|view| {
                    if condition(view, &row) {
                        show(view);
                    }
                }),
            }
        })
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
    /// It has read a selection.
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
    /// The selections that rows read, each with the row that was selected last.
    pub selections: Vec<(Selection, Option<RowId>)>,
    /// Queued by the values that the list reads.
    pub me: Follower,
    /// The shown rows of a virtual list.
    pub range: Option<Range<usize>>,
    /// Rows outside of the range that exist too, with their places, in order.
    pub kept: Vec<(RowId, usize)>,
}
impl Each {
    /// The places in the list of the rows that a virtual list has, in order.
    pub fn places(&self) -> impl Iterator<Item = usize> + '_ {
        let range = self.range.clone().unwrap_or_default();
        let kept = |is_before: bool| {
            let start = range.start;
            let kept = self.kept.iter().map(|k| k.1);
            kept.filter(move |at| (*at < start) == is_before)
        };
        kept(true).chain(range.clone()).chain(kept(false))
    }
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
