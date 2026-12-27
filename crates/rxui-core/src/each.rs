//! Rows of a list, made from one template.
use crate::{
    access::{Fact, RowFact},
    choose::Chosen,
    entity::{Cx, Entity},
    follow::Follower,
    heights::{Height, Heights, pixels},
    icon::Icon,
    image::Image,
    input::EventState,
    key::KeyId,
    list::{Row, RowId, Step},
    record::{Fill, Node, Run, Setting, Site, Target},
    rows::{Pull, Shown, outward},
    scene::Color,
    selection::{Choice, Seen},
    style::Size,
    view::Ui,
    words::{Out, Words},
};
use rustc_hash::FxHashMap;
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
    /// The changes since the last call for a virtual list, or none if all rows can differ. Also
    /// brings the heights up to date, which stay away if all rows have the same.
    fn sync(&self, heights: &mut Option<Box<Heights>>) -> Option<Vec<Step>>;
    /// Brings the heights to other sizes of the theme. Without them, [`Self::sync`] makes new ones.
    fn follow_sizes(&self, heights: &mut Option<Box<Heights>>);
    /// Whether the content of a row decides its height.
    fn is_measured(&self) -> bool;
    #[cfg(all(target_arch = "wasm32", feature = "dom"))]
    fn dom_rows(
        &self,
        item: &crate::dom::Item,
        event: crate::dom::rows::Event<'_>,
    ) -> Result<(), wasm_bindgen::JsValue>;
    /// An empty map from rows to records.
    fn by_id(&self) -> ByRow;
    /// Returns some of the rows.
    fn pull_rows(&self, places: &[usize]) -> Vec<RowId>;
    /// The IDs of the rows in a range, as far as they exist.
    fn ids(&self, range: Range<usize>) -> Vec<RowId>;
    /// The place of a row, which is probably still `last`.
    fn position(&self, id: RowId, last: usize) -> Option<usize>;
    /// Whether the user can choose all rows.
    fn can_choose_all(&self) -> bool;
    /// Whether the user can choose the row at a place, which exists.
    fn can_choose(&self, at: usize) -> bool;
    /// The same for a row on the screen.
    fn can_choose_record(&self, record: u32) -> bool;
    /// Runs a function for assistive technology.
    fn fact(&self, fact: u16, record: u32, out: &mut Out) -> Fact;
    /// The template for row `pulled` of the last pull.
    fn template(&self, pulled: usize) -> usize;
    /// Gives row `pulled` of the last pull to a record. Returns whether its data changed.
    fn assign(&self, pulled: usize, record: u32) -> bool;
    fn release(&self, record: u32);
    fn run(&self, bind: u16, record: u32, out: &mut Out) -> Setting;
    /// The ID of the entity whose plain fields the functions can read.
    fn owner(&self) -> u32;
    /// Whether a binding gets the view.
    fn reads_view(&self, bind: u16) -> bool;
    /// Takes the rows of a list of the same type, so that [`Self::run`] works for them.
    #[cfg(debug_assertions)]
    fn copy_rows(&self, from: &dyn RowSet) -> bool;
    #[cfg(debug_assertions)]
    fn as_any(&self) -> &dyn std::any::Any;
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
    Color(RowGet<V, T, Color>, fn(Color) -> Setting),
    Size(RowGet<V, T, Size>, fn(Size) -> Setting),
    Icon(RowGet<V, T, Option<Icon>>, fn(Option<Icon>) -> Setting),
    Bool(RowGet<V, T, bool>, fn(bool) -> Setting),
    Pair(RowGet<V, T, [f32; 2]>, fn([f32; 2]) -> Setting),
    Shared(Run),
    Image(RowGet<V, T, Option<Image>>),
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
    /// The first one that is true for a row chooses its template. Without any, it is the last one.
    pub(crate) variants: Vec<RowTest<T>>,
    /// Whether the user can choose a row. Without it, all of them.
    pub(crate) can_choose: Option<RowTest<T>>,
}
/// Whether a row has a variant.
pub(crate) type RowTest<T> = Box<dyn Fn(&T) -> bool>;
impl<V, T> Default for RowFns<V, T> {
    fn default() -> Self {
        Self {
            binds: Vec::new(),
            listeners: Vec::new(),
            parts: Vec::new(),
            facts: Vec::new(),
            variants: Vec::new(),
            can_choose: None,
        }
    }
}
pub(crate) struct TypedRows<V: 'static, T> {
    entity: Entity<V>,
    /// The place of the list, for controls in its rows.
    place: KeyId,
    list: Shown<T>,
    height: Height<T>,
    fns: RowFns<V, T>,
    items: RefCell<Vec<Option<Row<T>>>>,
    pulled: RefCell<Vec<Option<Row<T>>>>,
    seen: Cell<Option<u64>>,
    choices: RefCell<Vec<usize>>,
}
impl<V, T> TypedRows<V, T> {
    pub fn new(
        entity: Entity<V>,
        place: KeyId,
        list: Shown<T>,
        height: Height<T>,
        fns: RowFns<V, T>,
    ) -> Self {
        assert!(
            !matches!((&list, &height), (Shown::Source(_), Height::By(_))),
            "`RowHeight::by` would make all rows of a `RowSource`, so use `RowHeight::measured`"
        );
        Self {
            entity,
            place,
            list,
            height,
            fns,
            items: RefCell::default(),
            pulled: RefCell::default(),
            seen: Cell::new(None),
            choices: RefCell::default(),
        }
    }
}
impl<V: 'static, T: 'static> TypedRows<V, T> {
    // Decide all variants before the window changes the first record.
    fn prepare(&self, pulled: Vec<Option<Row<T>>>) {
        let variants = &self.fns.variants;
        if !variants.is_empty() {
            let mut choices = self.choices.borrow_mut();
            choices.clear();
            choices.extend(pulled.iter().map(|row| {
                row.as_ref()
                    .and_then(|row| variants.iter().position(|test| test(row)))
                    .unwrap_or(variants.len())
            }));
        }
        drop(self.pulled.replace(pulled));
    }
    fn row(&self, record: u32) -> Row<T> {
        self.items.borrow()[record as usize]
            .clone()
            .expect("the record is in use")
    }
    /// The height of a new row, and its slot if the list has to find it again.
    fn height_of(&self, row: &Row<T>) -> (f32, Option<u32>) {
        match &self.height {
            // The style of the list has it.
            Height::One(height) => (height.0, None),
            Height::By(f) => (pixels(f(row)), None),
            Height::Measured(guess) => (pixels(*guess), Some(Row::id(row).slot)),
        }
    }
}
impl<V: 'static, T: 'static> TypedRows<V, T> {
    /// Brings the measured heights of a source up to date.
    fn sync_source(&self, source: &dyn Pull<T>, heights: &mut Option<Box<Heights>>) {
        let Height::Measured(guess) = self.height else {
            return;
        };
        let guess = pixels(guess);
        // Two rows can share one. Then one of them has a bad guess.
        let slot = |at: usize| {
            let RowId { slot, birth } = source.id(at);
            slot ^ birth
        };
        let slots: Vec<_> = (0..source.len()).map(slot).collect();
        *heights = Some(Heights::follow(heights.take(), &slots, guess));
    }
}
impl<V: 'static, T: 'static> RowSet for TypedRows<V, T> {
    fn len(&self) -> usize {
        match &self.list {
            Shown::List(list) => list.len(),
            Shown::Source(source) => source.len(),
        }
    }
    fn pull(&self) -> Pulled {
        let Shown::List(list) = &self.list else {
            unreachable!("only a virtual list takes a source");
        };
        let seen = Cell::new(self.seen.take());
        let mut pulled = self.pulled.take();
        pulled.clear();
        let result = if let Some(steps) = list.changes_since(&seen, &mut pulled) {
            Pulled::Steps(steps)
        } else {
            pulled.clear();
            list.with(|rows| {
                pulled.extend(rows.iter().cloned().map(Some));
                Pulled::All(rows.iter().map(Row::id).collect())
            })
        };
        self.prepare(pulled);
        self.seen.set(seen.get());
        result
    }
    #[cfg(all(target_arch = "wasm32", feature = "dom"))]
    fn dom_rows(
        &self,
        item: &crate::dom::Item,
        event: crate::dom::rows::Event<'_>,
    ) -> Result<(), wasm_bindgen::JsValue> {
        if !matches!(self.height, Height::One(_)) {
            return Err("WebDom needs a fixed row height".into());
        }
        item.rows(event)
    }
    fn is_measured(&self) -> bool {
        matches!(self.height, Height::Measured(_))
    }
    fn by_id(&self) -> ByRow {
        match self.list {
            Shown::List(_) => ByRow::Slots(Vec::new()),
            Shown::Source(_) => ByRow::Ids(FxHashMap::default()),
        }
    }
    fn sync(&self, heights: &mut Option<Box<Heights>>) -> Option<Vec<Step>> {
        let list = match &self.list {
            Shown::List(list) => list,
            Shown::Source(source) if source.is_current() => return Some(Vec::new()),
            Shown::Source(source) => {
                self.sync_source(&**source, heights);
                source.note_seen();
                return None;
            }
        };
        let mut new = Vec::new();
        // A panic in a function for the heights leaves none here, so the next call compares all rows.
        let seen = Cell::new(self.seen.take());
        let steps = list.changes_since(&seen, &mut new);
        if matches!(self.height, Height::One(_)) {
            *heights = None;
            self.seen.set(seen.get());
            return steps;
        }
        if let (Some(steps), Some(heights)) = (&steps, heights.as_deref_mut()) {
            for (step, row) in steps.iter().zip(&new) {
                let row = row.as_ref().map(|row| self.height_of(row));
                match (*step, row) {
                    (Step::Insert(at, _), Some((height, slot))) => heights.insert(at, height, slot),
                    // What was measured stays until the row is laid out again.
                    (Step::Set(at), Some((height, None))) => heights.set(at, height),
                    (Step::Remove(at, _), _) => drop(heights.remove(at)),
                    (Step::Move(from, to), _) => {
                        let (height, slot) = heights.remove(from);
                        heights.insert(to, height, slot);
                    }
                    (Step::Insert(..) | Step::Set(_), _) => {}
                }
            }
            self.seen.set(seen.get());
            return Some(steps.clone());
        }
        let known = heights.take().map(|h| h.by_slot()).unwrap_or_default();
        let mut new = list.with(|rows| {
            Heights::new(rows.iter().map(|row| {
                let (height, slot) = self.height_of(row);
                let known = slot.and_then(|slot| known.get(&slot));
                (known.copied().unwrap_or(height), slot)
            }))
        });
        if let Height::Measured(guess) = self.height {
            new.guess = pixels(guess);
        }
        *heights = Some(Box::new(new));
        self.seen.set(seen.get());
        // Without heights before, this is a new list.
        steps
    }
    fn follow_sizes(&self, heights: &mut Option<Box<Heights>>) {
        match (&self.height, heights.as_deref_mut()) {
            (Height::By(_), _) => *heights = None,
            (Height::Measured(guess), Some(heights)) => {
                let guess = pixels(*guess);
                if guess != heights.guess {
                    heights.scale_to(guess);
                }
            }
            _ => {}
        }
    }
    fn pull_rows(&self, places: &[usize]) -> Vec<RowId> {
        let rows = match &self.list {
            Shown::List(list) => {
                list.with(|rows| places.iter().map(|at| rows[*at].clone()).collect())
            }
            Shown::Source(source) => source.pull(places),
        };
        let ids = rows.iter().map(Row::id).collect();
        let mut pulled = self.pulled.take();
        pulled.clear();
        pulled.extend(rows.into_iter().map(Some));
        self.prepare(pulled);
        ids
    }
    fn ids(&self, range: Range<usize>) -> Vec<RowId> {
        let range = |len: usize| range.start.min(len)..range.end.min(len);
        match &self.list {
            Shown::List(list) => {
                list.with(|rows| rows[range(rows.len())].iter().map(Row::id).collect())
            }
            Shown::Source(source) => range(source.len()).map(|at| source.id(at)).collect(),
        }
    }
    fn position(&self, id: RowId, last: usize) -> Option<usize> {
        match &self.list {
            // Most rows move only a little.
            Shown::List(list) => {
                list.with(|rows| outward(last, rows.len()).find(|at| Row::id(&rows[*at]) == id))
            }
            Shown::Source(source) => source.position(id, last),
        }
    }
    fn can_choose_all(&self) -> bool {
        self.fns.can_choose.is_none()
    }
    fn can_choose(&self, at: usize) -> bool {
        let Some(test) = &self.fns.can_choose else {
            return true;
        };
        match &self.list {
            Shown::List(list) => list.with(|rows| test(&rows[at])),
            Shown::Source(source) => test(&source.look(at)),
        }
    }
    fn can_choose_record(&self, record: u32) -> bool {
        let test = self.fns.can_choose.as_ref();
        test.is_none_or(|test| test(&self.row(record)))
    }
    fn fact(&self, fact: u16, record: u32, out: &mut Out) -> Fact {
        let row = self.row(record);
        self.entity
            .peek(|view| self.fns.facts[fact as usize].run(view, &row, out))
    }
    fn template(&self, pulled: usize) -> usize {
        self.choices.borrow()[pulled]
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
        drop(items);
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
            return run.run(out);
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
            RowBind::Color(f, make) => make(f(view, row)),
            RowBind::Size(f, make) => make(f(view, row)),
            RowBind::Icon(f, make) => make(f(view, row)),
            RowBind::Image(f) => {
                out.image = f(view, row);
                Setting::Image
            }
            RowBind::Bool(f, make) => make(f(view, row)),
            RowBind::Pair(f, make) => make(f(view, row)),
            RowBind::Shared(_) => unreachable!("handled above"),
        })
    }
    fn owner(&self) -> u32 {
        self.entity.id()
    }
    fn reads_view(&self, bind: u16) -> bool {
        !matches!(self.fns.binds[bind as usize], RowBind::Shared(_))
    }
    #[cfg(debug_assertions)]
    fn copy_rows(&self, from: &dyn RowSet) -> bool {
        let from = from.as_any().downcast_ref::<Self>();
        if let Some(from) = from {
            self.items.replace(from.items.borrow().clone());
        }
        from.is_some()
    }
    #[cfg(debug_assertions)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn call(&self, listener: u16, record: u32, event: &EventState) {
        let row = self.row(record);
        self.entity.update_for(Some(event), |view, cx| {
            (self.fns.listeners[listener as usize])(view, &row, event, cx);
        });
    }
    fn part(&self, part: u16, record: u32) -> Fill {
        let (entity, place, row) = (self.entity.clone(), self.place, self.row(record));
        let part = self.fns.parts[part as usize].clone();
        Rc::new(move |rec| {
            let mut show = |view: &V| (part.fill)(view, &row, &mut Ui::at(rec, &entity, place));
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
    /// For a scroll area.
    pub area: Option<Box<crate::scroll::AreaSpec>>,
    pub motion: Option<std::rc::Rc<crate::animation::Motion>>,
}
/// A binding of a template: the offset of its element.
pub(crate) struct PartBind {
    pub part: u32,
    pub site: Site,
    #[cfg(feature = "devtools")]
    pub target: Target,
    /// It has read a selection.
    pub reads_selection: bool,
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct Record {
    /// First element of the row. The others follow it.
    pub base: u32,
    pub id: RowId,
}
/// What all rows of one kind share.
pub(crate) struct Template {
    pub parts: Vec<Part>,
    pub binds: Vec<PartBind>,
    /// Number of the first binding in the [`RowSet`].
    pub first_bind: u16,
    pub listeners: Vec<(u32, crate::record::NodeListener)>,
    /// Records of rows that are gone. Their elements are still reserved.
    pub free: Vec<u32>,
}
/// A list on the screen.
pub(crate) struct Each {
    /// What was recorded for each template, to compare it with a new one.
    pub nodes: Rc<Vec<Vec<Node>>>,
    pub templates: Vec<Template>,
    /// The template of each record. Empty if there is only one.
    pub kinds: Vec<u8>,
    /// The largest number of bindings in a template.
    pub most_binds: usize,
    pub rows: Rc<dyn RowSet>,
    pub records: Vec<Record>,
    /// Records in the order of the rows.
    pub order: Vec<u32>,
    /// Record for each row. The rows of a [`RowSource`](crate::RowSource) have any IDs.
    pub by_id: ByRow,
    /// What each binding of each record read last, with [`Self::most_binds`] for each record.
    pub signatures: Vec<u32>,
    /// Birth numbers of bindings that read other values than in their first run, by record and
    /// number. The others have that of their row, so that rows without them need no memory.
    pub rebound: FxHashMap<(u32, u16), u32>,
    /// The selections that rows read, each with what the rows have seen of it.
    pub selections: Vec<(Choice, Seen)>,
    /// The selection of a list in which the user chooses rows.
    pub chosen: Option<Chosen>,
    /// Queued by the values that the list reads.
    pub me: Follower,
    /// The shown rows of a virtual list.
    pub range: Option<Range<usize>>,
    /// Rows outside of the range that exist too, with their places, in order.
    pub kept: Vec<(RowId, usize)>,
    /// The heights of all rows of a virtual list, if they differ.
    pub heights: Option<Box<Heights>>,
    /// The heights belong to other sizes of the theme.
    pub has_old_sizes: bool,
    /// What the rows had before an edit gave them other elements.
    #[cfg(feature = "hot-reload")]
    pub carried: crate::hot::Carried,
}
impl Each {
    /// The places in the list of the rows that a virtual list has, in order.
    pub fn places(&self) -> impl Iterator<Item = usize> + '_ {
        Self::places_in(self.range.clone().unwrap_or_default(), &self.kept)
    }
    pub fn places_in(
        range: Range<usize>,
        retained: &[(RowId, usize)],
    ) -> impl Iterator<Item = usize> + '_ {
        let kept = |is_before: bool| {
            let start = range.start;
            let kept = retained.iter().map(|k| k.1);
            kept.filter(move |at| (*at < start) == is_before)
        };
        kept(true).chain(range.clone()).chain(kept(false))
    }
    pub fn kind_of(&self, record: u32) -> usize {
        match self.kinds.is_empty() {
            true => 0,
            false => self.kinds[record as usize].into(),
        }
    }
    pub fn template_of(&self, record: u32) -> &Template {
        &self.templates[self.kind_of(record)]
    }
    /// The template that a pulled row needs.
    pub fn kind_of_pulled(&self, pulled: usize) -> usize {
        match self.templates.len() {
            1 => 0,
            _ => self.rows.template(pulled),
        }
    }
    /// Whether rows of another list can go on with the templates of this one.
    pub fn has_structure_of(&self, other: &Self) -> bool {
        let mut pairs = self.templates.iter().zip(&other.templates);
        self.range.is_some() == other.range.is_some()
            && self.templates.len() == other.templates.len()
            && pairs.all(|(a, b)| a.has_structure_of(b))
    }
    #[inline(always)]
    pub fn record_of(&self, id: RowId) -> Option<u32> {
        match &self.by_id {
            ByRow::Slots(all) => {
                let record = *all.get(id.slot as usize)?;
                let live = record != u32::MAX && self.records[record as usize].id == id;
                live.then_some(record)
            }
            ByRow::Ids(all) => all.get(&id).copied(),
        }
    }
}
/// The record of each row that exists.
pub(crate) enum ByRow {
    /// By [`RowId::slot`].
    Slots(Vec<u32>),
    Ids(FxHashMap<RowId, u32>),
}
impl ByRow {
    #[inline(always)]
    pub fn set(&mut self, id: RowId, record: Option<u32>) {
        let slot = id.slot as usize;
        match (self, record) {
            (Self::Slots(all), record) => {
                if all.len() <= slot {
                    all.resize(slot + 1, u32::MAX);
                }
                all[slot] = record.unwrap_or(u32::MAX);
            }
            (Self::Ids(all), Some(record)) => drop(all.insert(id, record)),
            (Self::Ids(all), None) => drop(all.remove(&id)),
        }
    }
}
/// What the bindings of one element of a template set.
pub(crate) fn targets(nodes: &[Node], part: usize) -> impl Iterator<Item = Target> {
    let node = nodes.get(part);
    node.into_iter().flat_map(|n| n.binds.iter().map(|b| b.2))
}
impl Template {
    fn has_structure_of(&self, other: &Self) -> bool {
        self.parts.len() == other.parts.len()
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
}
