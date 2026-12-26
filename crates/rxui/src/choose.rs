//! Clicks and keys for the rows of a list with a selection, and the keys of all scroll areas.
use crate::{
    access::Facts,
    each::Each,
    focus::{Key, KeyEvent, Modifiers},
    follow::{self, Follower, SELECTION, Track},
    input::Named,
    list::{RowId, Step},
    record::{NO_PARENT, Node, Target},
    scene::Color,
    selection::{AnySelection, Choice, Seen},
    theme,
    tree::{Kind, NONE, flag},
    view::{Element, Ui, kinds},
    window::Window,
};
use rustc_hash::FxHashSet;

/// The selection of a list on the screen.
pub(crate) struct Chosen {
    pub choice: Choice,
    seen: Seen,
    /// The selected row, or the one for the keys, and its last place.
    place: Option<(RowId, usize)>,
    /// All rows need their look.
    is_new: bool,
    /// The list has compared its rows once, so it can tell which ones are gone.
    knows_rows: bool,
}
impl Chosen {
    pub fn new(choice: Choice) -> Self {
        Self {
            seen: choice.seen(),
            choice,
            place: None,
            is_new: true,
            knows_rows: false,
        }
    }
}

impl<V: 'static> Element<'_, Ui<'_, V>, kinds::List> {
    /// Lets the user choose rows.
    ///
    /// - A click on a row chooses it, unless a control in the row used the click or a listener
    ///   called [`Cx::prevent_default`](crate::Cx::prevent_default).
    /// - The list can have the keyboard focus. Up, Down, Page Up, Page Down, Home and End move the
    ///   choice, and the chosen row scrolls into view.
    /// - A chosen row gets [`theme::ROW_SELECTED`](crate::theme::ROW_SELECTED) as its background, or
    ///   [`theme::ROW_SELECTED_INACTIVE`](crate::theme::ROW_SELECTED_INACTIVE) while the list does
    ///   not have the focus, unless the template sets one with `bind_background`.
    ///   Assistive technology hears that it is selected.
    /// - When the chosen row leaves the list, the next one is chosen, or the last one. This also
    ///   counts for a row that a filter hides. So two lists with different rows of the same source
    ///   need a selection each.
    ///
    /// With a [`MultiSelection`](crate::MultiSelection), Shift chooses all rows from the last
    /// chosen one. Command on a Mac, or Control, with a click or Space adds or releases a row, and
    /// with the arrow keys moves without choosing. Command or Control with A chooses all rows.
    ///
    /// [`RowUi::selectable_by`](crate::RowUi::selectable_by) names rows that the user cannot
    /// choose, such as headings.
    pub fn selection(mut self, selection: &impl AnySelection) -> Self {
        let choice = selection.choice();
        let node = self.node();
        let look = &mut node.style.look;
        if look.focusable & crate::style::Look::TAKES_FOCUS == 0 {
            look.focusable |= 1;
        }
        self.area().selection = Some(choice);
        self
    }
}

/// Whether the list gives a row of this template the look of a chosen one.
pub(crate) fn shows_choice(nodes: &[Node]) -> bool {
    let is_background = |n: &Node| n.binds.iter().any(|b| b.2 == Target::Background);
    nodes.first().is_some_and(|n| !is_background(n))
}

impl Each {
    /// The closest row that the user can choose, from a place on and to the end or the start. If
    /// there is none, the closest one in the other direction.
    fn choosable(&self, at: usize, is_down: bool) -> Option<usize> {
        let can_choose = |at: &usize| self.rows.can_choose(*at);
        let down = || (at..self.rows.len()).find(can_choose);
        let up = || (0..=at).rev().find(can_choose);
        match is_down {
            true => down().or_else(up),
            false => up().or_else(down),
        }
    }
    /// The rows in a range that the user can choose.
    fn choosables(&self, range: std::ops::Range<usize>) -> Vec<RowId> {
        let ids = self.rows.ids(range.clone());
        if self.rows.can_choose_all() {
            return ids;
        }
        let all = range.zip(ids).filter(|(at, _)| self.rows.can_choose(*at));
        all.map(|(_, id)| id).collect()
    }
}
impl Window {
    /// Starts to follow the selection of a list.
    pub(crate) fn follow_choice(&mut self, e: u32, each: &mut Each, old: Option<Chosen>) {
        let spec = self.tree.area(e).map(|a| a.spec.selection.clone());
        let Some(choice) = spec.flatten() else {
            return;
        };
        let me = Follower {
            binding: SELECTION,
            ..each.me
        };
        follow::run(me, Follower::NOBODY, Track::Again, || choice.follow());
        each.chosen = Some(match old {
            Some(old) if old.choice.is_same(&choice) => Chosen {
                is_new: true,
                ..old
            },
            _ => Chosen::new(choice),
        });
    }
    /// Gives rows their look after the selection changed.
    pub(crate) fn sync_choice(&mut self, each: &mut Each) {
        let Some(mut chosen) = each.chosen.take() else {
            return;
        };
        let rows = chosen.choice.changes(&mut chosen.seen);
        let records = match rows.filter(|_| !std::mem::take(&mut chosen.is_new)) {
            Some(rows) => rows.iter().filter_map(|id| each.record_of(*id)).collect(),
            None => each.order.clone(),
        };
        let now = chosen.choice.now();
        if chosen.place.map(|p| p.0) != now {
            let last = chosen.place.map(|p| p.1);
            let last = last.or(each.range.as_ref().map(|r| r.start)).unwrap_or(0);
            chosen.place = now.and_then(|id| Some((id, each.rows.position(id, last)?)));
        }
        each.chosen = Some(chosen);
        for record in records {
            self.show_choice(each, record);
        }
    }
    /// A list got the focus, or lost it.
    #[cold]
    pub(crate) fn show_choice_again(&mut self, list: u32) {
        self.with_each(list, |window, each| {
            if let Some(chosen) = &mut each.chosen {
                chosen.is_new = true;
                window.sync_choice(each);
            }
        });
    }
    /// Gives a row the look that it has with the selection of its list.
    pub(crate) fn show_choice(&mut self, each: &Each, record: u32) {
        let Some(chosen) = &each.chosen else {
            return;
        };
        let row = each.records[record as usize];
        let is_chosen = chosen.choice.contains(row.id);
        let e = row.base;
        let kind = each.kind_of(record);
        if shows_choice(&each.nodes[kind]) {
            let own = self
                .tree
                .styles
                .named(each.templates[kind].parts[0].style)
                .look;
            let mut style = *self.tree.named_style(e);
            (style.look.background, style.look.hover_background) = match is_chosen {
                true if self.focused() == Some(each.me.element) => {
                    (theme::ROW_SELECTED, Color::NONE)
                }
                true => (theme::ROW_SELECTED_INACTIVE, Color::NONE),
                false if !each.rows.can_choose_record(record) => (own.background, Color::NONE),
                false => (own.background, own.hover_background),
            };
            self.tree.set_style(e, &style);
        }
        let named = (e, self.tree.heads[e as usize].birth);
        self.tree
            .set_flag(named, flag::FOCUS, chosen.choice.marks(row.id));
        self.tree.note(e);
    }
    /// Takes rows that left the list out of its selection. `steps` is none if all rows can differ.
    pub(crate) fn check_choice(&mut self, each: &mut Each, steps: Option<&[Step]>) {
        let Some(chosen) = &mut each.chosen else {
            return;
        };
        if !std::mem::replace(&mut chosen.knows_rows, true) {
            return;
        }
        let choice = chosen.choice.clone();
        let now = choice.now();
        let known = chosen.place.filter(|p| Some(p.0) == now).map(|p| p.1);
        let rows = &each.rows;
        let last = rows.len().checked_sub(1);
        let next = |at: usize| {
            let at = each.choosable(at.min(last?), true)?;
            rows.ids(at..at + 1).first().copied()
        };
        let mut place = known;
        let before = choice.seen();
        if let Some(steps) = steps {
            let mut gone = FxHashSet::default();
            for step in steps {
                let old = place;
                // The place of a row that is gone is that of the row after it.
                place = place.map(|at| step.moved(at).unwrap_or(at));
                match *step {
                    Step::Remove(at, id) => {
                        gone.insert(id);
                        place = if Some(id) == now { Some(at) } else { place };
                    }
                    Step::Insert(at, id) => {
                        gone.remove(&id);
                        place = if Some(id) == now { Some(at) } else { place };
                    }
                    _ => debug_assert_eq!(old.is_some(), place.is_some()),
                }
            }
            if !gone.is_empty() {
                choice.remove(|id| gone.contains(&id), || next(place.unwrap_or(0)));
            }
        } else {
            place = now.and_then(|id| rows.position(id, known.unwrap_or(0)));
            let is_gone = place.is_none() && known.is_some();
            if let (true, Some(known)) = (is_gone, known) {
                // The first row after it that is still there, as far as the rows existed.
                let shown = each.order.iter().map(|r| each.records[*r as usize].id);
                let mut after = shown.skip_while(|id| Some(*id) != now).skip(1);
                place = after
                    .find_map(|id| rows.position(id, known))
                    .or(Some(known));
            }
            if choice.is_many() && (now.is_some() || choice.has_rows()) {
                let all = rows.ids(0..rows.len()).into_iter();
                let left: FxHashSet<_> = all
                    .filter(|id| Some(*id) == now || choice.contains(*id))
                    .collect();
                choice.remove(|id| !left.contains(&id), || next(place.unwrap_or(0)));
            } else if is_gone {
                choice.set(next(place.unwrap_or(0)));
            }
        }
        let mut place = place.map(|at| at.min(last.unwrap_or(0)));
        if !rows.can_choose_all() {
            // The next one was not always the closest.
            place = choice
                .now()
                .and_then(|id| rows.position(id, place.unwrap_or(0)));
        }
        let now = choice.now().zip(place);
        self.has_new_choice |= choice.seen() != before;
        if let Some(chosen) = &mut each.chosen {
            chosen.place = now;
        }
    }

    /// Chooses the row that a click is in, if nothing in it used the click.
    pub(crate) fn choose_clicked(&mut self, path: &[Named], modifiers: Modifiers) {
        let enabled = self.enabled(path).to_vec();
        for (e, birth) in enabled {
            if !self.tree.is_live(e, birth) {
                return;
            }
            let list = self.tree.links[e as usize].parent;
            let row = self.tree.record(e).filter(|_| list != NONE);
            let Some(each) = row.and_then(|_| self.tree.each(list)) else {
                continue;
            };
            if each.chosen.is_none() {
                continue;
            }
            let id = each.records[row.expect("checked above") as usize].id;
            let last = each.range.as_ref().map_or(0, |r| r.start);
            if let Some(at) = each.rows.position(id, last)
                && each.rows.can_choose(at)
            {
                self.choose(list, at, modifiers, true);
                let choice = |x: &Each| x.chosen.as_ref().map(|c| c.choice.clone());
                if let Some(choice) = self.tree.each(list).and_then(choice) {
                    choice.set_marked(false);
                }
            }
            return;
        }
    }
    /// Moves to a row with the rules of a pointer (`toggles`) or of the arrow keys.
    fn choose(&mut self, list: u32, at: usize, modifiers: Modifiers, toggles: bool) {
        let Some(each) = self.tree.each(list) else {
            return;
        };
        let Some(chosen) = &each.chosen else {
            return;
        };
        let rows = &each.rows;
        let Some(&id) = rows.ids(at..at + 1).first() else {
            return;
        };
        let choice = chosen.choice.clone();
        if choice.is_many() && modifiers.shift {
            let place = |id: RowId| rows.position(id, at);
            let known = chosen.place.map(|p| p.1).filter(|p| *p < rows.len());
            // A start that a filter hides cannot be the start.
            let start = choice.anchor().and_then(place).or(known).unwrap_or(at);
            let range = each.choosables(start.min(at)..start.max(at) + 1);
            choice.select_range(range, id, modifiers.command());
        } else if modifiers.command() && toggles {
            choice.toggle(id);
        } else if modifiers.command() && choice.is_many() {
            choice.move_to(id);
        } else {
            choice.set(Some(id));
        }
        if let Some(each) = self.tree.each_mut(list)
            && let Some(chosen) = &mut each.chosen
        {
            chosen.place = Some((id, at));
        }
        let named = (list, self.tree.heads[list as usize].birth);
        self.reveals.push((named, Some(id)));
    }
    /// The keys of a list with a selection that has the focus.
    pub(crate) fn choice_key(&mut self, list: u32, event: KeyEvent) -> bool {
        let KeyEvent { key, modifiers, .. } = event;
        let Some(each) = self.tree.each(list) else {
            return false;
        };
        let Some(chosen) = &each.chosen else {
            return false;
        };
        let choice = chosen.choice.clone();
        // Control has no meaning here on a Mac, and neither has the key of the system elsewhere.
        let is_other = match modifiers.command() {
            true => modifiers.control && modifiers.meta,
            false => modifiers.control || modifiers.meta,
        };
        let is_known =
            modifiers == Modifiers::default() || choice.is_many() && !modifiers.alt && !is_other;
        let count = each.rows.len();
        if !is_known || count == 0 {
            return false;
        }
        let height = self.tree.one_height(list);
        let page = f64::from(self.tree.view_of(list)[1]);
        let last = count - 1;
        // Another list, or a jump of the application, can have moved it.
        let now = choice.now();
        let known = chosen.place.filter(|p| Some(p.0) == now).map(|p| p.1);
        let now = known.or_else(|| each.rows.position(now?, 0));
        let to = match (key, now) {
            (Key::Char(' '), Some(at)) if choice.is_many() => {
                if !each.rows.can_choose(at) {
                    return true;
                }
                at
            }
            (Key::Char('a'), _) if choice.is_many() && modifiers.command() => {
                let rows = each.choosables(0..count);
                choice.select_all(rows);
                return true;
            }
            (Key::Home, _) | (Key::Down | Key::PageDown, None) => 0,
            (Key::End, _) | (Key::Up | Key::PageUp, None) => last,
            (Key::Down, Some(at)) => (at + 1).min(last),
            (Key::Up, Some(at)) => at.saturating_sub(1),
            (Key::PageDown, Some(at)) => {
                let to = each.row_at(height, each.row_top(height, at) + page);
                to.clamp((at + 1).min(last), last)
            }
            (Key::PageUp, Some(at)) => {
                let y = (each.row_top(height, at) - page).max(0.);
                // The first row that is not more than a page away.
                let to = each.row_at(height, y);
                let is_cut = each.row_top(height, to) < y;
                (to + is_cut as usize).min(at.saturating_sub(1))
            }
            _ => return false,
        };
        let is_down = matches!(key, Key::Down | Key::PageDown | Key::Home);
        let Some(chosen) = each.choosable(to, is_down) else {
            return false;
        };
        if chosen != to {
            // So a heading above the first row can be read.
            let row = each.rows.ids(to..to + 1).first().copied();
            let named = (list, self.tree.heads[list as usize].birth);
            self.reveals.push((named, row));
        }
        self.choose(list, chosen, modifiers, key == Key::Char(' '));
        choice.set_marked(true);
        true
    }
    /// What a key means to the list or the scroll area around the focus. Returns whether it moved
    /// something.
    pub(crate) fn area_key(&mut self, event: KeyEvent) -> bool {
        let Some(focused) = self.focused().filter(|e| !self.tree.is_disabled(*e)) else {
            return false;
        };
        if event.modifiers != Modifiers::default() {
            return false;
        }
        let areas = self.tree.path(focused);
        for (e, _) in areas {
            if self.tree.heads[e as usize].kind.scrolls() && self.scroll_key(e, event.key) {
                return true;
            }
        }
        false
    }
    fn scroll_key(&mut self, e: u32, key: Key) -> bool {
        let scrolls = self.tree.scrolling(e);
        let main = scrolls[1] as usize;
        let page = f64::from(self.tree.view_of(e)[main]);
        let (axis, by) = match key {
            Key::Left => (0, self.tree.line_step(e, -1., 0)),
            Key::Right => (0, self.tree.line_step(e, 1., 0)),
            Key::Up => (1, self.tree.line_step(e, -1., 1)),
            Key::Down => (1, self.tree.line_step(e, 1., 1)),
            Key::PageUp => (main, -page),
            Key::PageDown => (main, page),
            Key::Home => (main, f64::NEG_INFINITY),
            Key::End => (main, f64::INFINITY),
            _ => return false,
        };
        let mut delta = [0.; 2];
        delta[axis] = by;
        scrolls[axis] && self.tree.scroll_by(e, delta)
    }
    /// Adds what the selection of its list says about a row.
    pub(crate) fn add_choice(&self, e: u32, facts: &mut Facts) {
        let Some((list, record, 0)) = self.tree.row_of(e) else {
            return;
        };
        let Some(each) = self.tree.each(list) else {
            return;
        };
        let part = &each.template_of(record).parts[0];
        if let Some(chosen) = &each.chosen
            && part.parent == NO_PARENT
            && each.rows.can_choose_record(record)
        {
            let id = each.records[record as usize].id;
            facts.selected.get_or_insert(chosen.choice.contains(id));
            facts.active |= chosen.choice.is_many() && chosen.choice.now() == Some(id);
        }
    }
    /// Whether the user can choose this row of a list.
    pub(crate) fn can_choose(&self, e: u32) -> bool {
        self.choice_of(e).is_some()
            && self.tree.row_of(e).is_some_and(|(list, record, _)| {
                let each = self.tree.each(list);
                each.is_some_and(|each| each.rows.can_choose_record(record))
            })
    }
    /// The selection of the list that an element is, or is a row of.
    pub(crate) fn choice_of(&self, e: u32) -> Option<&Choice> {
        let list = match self.tree.heads[e as usize].kind {
            Kind::List => e,
            _ => self.tree.links[e as usize].parent,
        };
        let is_row = || self.tree.record(e).is_some();
        (list == e || list != NONE && is_row())
            .then(|| self.tree.each(list)?.chosen.as_ref())
            .flatten()
            .map(|c| &c.choice)
    }
}
