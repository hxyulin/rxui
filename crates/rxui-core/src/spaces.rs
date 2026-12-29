//! The table of spaces: where scroll areas, clips, moved and faded groups, scaled canvases and
//! texts of inputs are.
//!
//! An entry depends on the entry around it, on the places of the elements between both, and on
//! its own element. The entries know what is directly inside of them, so a change reaches those
//! that depend on it and no others. For an element without an entry that moves,
//! [`space_flag::INSIDE`] tells whether there is one inside. Without it, nothing is searched.
use crate::{
    canvas::Clip,
    rounds::{RoundClip, Rounds},
    scene::Space,
    tree::{Kind, NONE, Tree, flag},
};
use rustc_hash::FxHashMap;
use std::ops::Range;

/// Left, top, right and bottom.
pub(crate) type Rect = [f32; 4];
pub(crate) const fn moved(r: Rect, by: [f32; 2]) -> Rect {
    [r[0] + by[0], r[1] + by[1], r[2] + by[0], r[3] + by[1]]
}
pub(crate) fn contains(a: Rect, b: Rect) -> bool {
    a[0] <= b[0] && a[1] <= b[1] && a[2] >= b[2] && a[3] >= b[3]
}
pub(crate) fn overlap(a: Rect, b: Rect) -> Rect {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

/// Flags of [`crate::tree::Head::spaces`].
pub(crate) mod space_flag {
    /// The element, or something inside it, may have a space. All elements around it have the
    /// flag too. The update sets it for new spaces, which are in the queue until then. It can stay
    /// for a while after the last space inside is gone.
    pub const INSIDE: u8 = 1;
    /// In the queue, because the entries of the element, or of what is inside it, can differ.
    pub const QUEUED: u8 = 1 << 1;
    /// What is directly inside its space was computed in this update.
    pub const DONE: u8 = 1 << 2;
    /// Something inside is further outside of the element than [`crate::tree::NEAR`]. This belongs to
    /// [`crate::tree::flag::OVERFLOW`], where no bit is free.
    pub const FAR_OUT: u8 = 1 << 3;
}

struct Entry {
    /// The element, or [`NONE`] for the window and for an unused entry.
    owner: u32,
    /// What is written to the scene, in the coordinates of the space.
    window: Rect,
    /// The first entry directly inside, or [`NONE`].
    first: u32,
    next: u32,
    /// The entry before this one. For the first one, [`AROUND`] and the entry around both.
    /// [`NONE`] if the entry around this one is not known yet.
    previous: u32,
}
/// An index has 24 bits.
const AROUND: u32 = 1 << 31;
const UNUSED: Entry = Entry {
    owner: NONE,
    window: [0.; 4],
    first: NONE,
    next: NONE,
    previous: NONE,
};
const NO_SPACE: Space = Space {
    offset: [0.; 2],
    scale: 1.,
    opacity: 1.,
    clip: [0.; 4],
};
/// Ranges of changed entries with at most this many others between them become one.
const GAP: u32 = 4;
/// A longer list gives its memory back after its use.
const KEPT: usize = 256;

/// The entries, of which the first one is the window itself.
pub(crate) struct Table {
    entries: Vec<Entry>,
    /// What the backends get.
    pub spaces: Vec<Space>,
    free: Vec<u32>,
    /// Elements with [`space_flag::QUEUED`].
    queue: Vec<u32>,
    /// The size of the window or its scale factor changed.
    pub all_changed: bool,
    /// The next frame has to update the table.
    pub is_stale: bool,
    /// Entries that differ from what [`Self::changes`] gave last.
    changed: Vec<u32>,
    pub send_all: bool,
    ranges: Vec<Range<u32>>,
    /// The content spaces that cut at round corners. Most windows have none.
    pub round: FxHashMap<u32, RoundClip>,
    /// Per-canvas clip spaces with rectangles in canvas coordinates.
    pub canvas: FxHashMap<u32, Vec<(u32, Clip)>>,
    pub clips_changed: bool,
    /// What the backends get of them.
    pub rounds: Option<Box<Rounds>>,
    /// Kept for its memory.
    update: Update,
}
impl Default for Table {
    fn default() -> Self {
        Self {
            entries: vec![UNUSED],
            spaces: vec![NO_SPACE],
            free: Vec::new(),
            queue: Vec::new(),
            all_changed: true,
            is_stale: true,
            changed: Vec::new(),
            send_all: true,
            ranges: Vec::new(),
            round: FxHashMap::default(),
            rounds: None,
            canvas: FxHashMap::default(),
            clips_changed: false,
            update: Update::default(),
        }
    }
}
impl Table {
    fn new_space(&mut self, owner: u32) -> u32 {
        let entry = Entry { owner, ..UNUSED };
        let space = match self.free.pop() {
            Some(space) => {
                self.entries[space as usize] = entry;
                space
            }
            None => {
                self.entries.push(entry);
                self.spaces.push(NO_SPACE);
                self.entries.len() as u32 - 1
            }
        };
        self.changed.push(space);
        space
    }
    pub fn canvas_clips(&mut self, parent: u32, rects: &[Clip]) -> &[(u32, Clip)] {
        if rects.is_empty() && !self.canvas.contains_key(&parent) {
            return &[];
        }
        let mut entries = self.canvas.remove(&parent).unwrap_or_default();
        self.clips_changed |= entries.len() != rects.len();
        while entries.len() > rects.len() {
            self.free_space(entries.pop().unwrap().0);
        }
        if rects.is_empty() {
            return &[];
        }
        for (i, rect) in rects.iter().enumerate() {
            if let Some(entry) = entries.get_mut(i) {
                if entry.1 != *rect {
                    self.clips_changed |= !entry.1.paths.is_empty() || !rect.paths.is_empty();
                    entry.1.clone_from(rect);
                }
            } else {
                entries.push((self.new_space(NONE), rect.clone()));
            }
        }
        self.canvas.insert(parent, entries);
        self.sync_clips(parent);
        &self.canvas[&parent]
    }
    fn sync_clips(&mut self, parent: u32) {
        let Some(entries) = self.canvas.get(&parent) else {
            return;
        };
        let base = self.spaces[parent as usize];
        for &(id, ref region) in entries {
            let rect = region.rect;
            let window = std::array::from_fn(|i| base.offset[i % 2] + rect[i] * base.scale);
            let mut clip = overlap(base.clip, window);
            if clip[0] >= clip[2] || clip[1] >= clip[3] {
                clip = [0.; 4];
            }
            let next = Space { clip, ..base };
            if self.spaces[id as usize] != next {
                self.spaces[id as usize] = next;
                self.changed.push(id);
            }
        }
    }
    pub fn free_space(&mut self, space: u32) {
        if space == NONE {
            return;
        }
        if let Some(entries) = self.canvas.remove(&space) {
            for (id, _) in entries {
                self.free_space(id);
            }
        }
        // Usually they are freed too.
        let mut inside = self.entries[space as usize].first;
        while inside != NONE {
            let entry = &mut self.entries[inside as usize];
            inside = entry.next;
            (entry.next, entry.previous) = (NONE, NONE);
        }
        self.unlink(space);
        self.entries[space as usize] = UNUSED;
        self.spaces[space as usize] = NO_SPACE;
        self.free.push(space);
        self.changed.push(space);
        self.round.remove(&space);
        self.is_stale = true;
    }
    fn is_linked(&self, space: u32) -> bool {
        self.entries[space as usize].previous != NONE
    }
    fn link(&mut self, space: u32, around: u32) {
        let next = std::mem::replace(&mut self.entries[around as usize].first, space);
        if next != NONE {
            self.entries[next as usize].previous = space;
        }
        let entry = &mut self.entries[space as usize];
        (entry.next, entry.previous) = (next, AROUND | around);
    }
    fn unlink(&mut self, space: u32) {
        if space == NONE || !self.is_linked(space) {
            return;
        }
        let entry = &mut self.entries[space as usize];
        let (next, previous) = (entry.next, entry.previous);
        (entry.next, entry.previous) = (NONE, NONE);
        match previous & AROUND {
            0 => self.entries[previous as usize].next = next,
            _ => self.entries[(previous & !AROUND) as usize].first = next,
        }
        if next != NONE {
            self.entries[next as usize].previous = previous;
        }
    }
    /// The first entry directly inside of another one, or [`NONE`].
    pub fn first_inside(&self, space: u32) -> u32 {
        self.entries[space as usize].first
    }
    /// The next entry with the same one around it, or [`NONE`].
    pub fn next_beside(&self, space: u32) -> u32 {
        self.entries[space as usize].next
    }
    pub fn owner(&self, space: u32) -> u32 {
        self.entries[space as usize].owner
    }
    pub fn window(&self, space: u32) -> Rect {
        self.entries[space as usize].window
    }
    /// Forgets elements that are not in the window.
    pub fn forget(&mut self, is_here: impl Fn(u32) -> bool) {
        self.queue.retain(|e| is_here(*e));
    }
    /// Finds the ranges that differ since the last call. [`Self::ranges`] has them.
    pub fn collect_changes(&mut self) {
        self.ranges.clear();
        if std::mem::take(&mut self.send_all) {
            self.ranges.push(0..self.spaces.len() as u32);
        } else {
            self.changed.sort_unstable();
            for &space in &self.changed {
                match self.ranges.last_mut() {
                    Some(last) if space <= last.end + GAP => last.end = last.end.max(space + 1),
                    _ => self.ranges.push(space..space + 1),
                }
            }
        }
        give_back(&mut self.changed);
    }
    pub fn ranges(&self) -> &[Range<u32>] {
        &self.ranges
    }
}
/// Empties a list, and frees its memory if one large change needed it.
fn give_back<T>(list: &mut Vec<T>) {
    match list.capacity() > KEPT {
        true => *list = Vec::new(),
        false => list.clear(),
    }
}

/// What one update found.
#[derive(Default)]
struct Update {
    /// Entries whose window changed, and the old window. An entry comes before those inside.
    windows: Vec<(u32, Rect)>,
    /// Elements from the queue, with their depth.
    order: Vec<(u32, u32)>,
    /// Elements with [`space_flag::DONE`].
    done: Vec<u32>,
    /// Everything is computed, also where nothing seems to differ.
    is_full: bool,
}

impl Tree {
    /// Gives an element the spaces that its kind and style need. If it had content before, that
    /// needs [`Self::loosen_spaces`] first.
    pub fn update_spaces_of(&mut self, e: u32) {
        let look = self.style(e).look;
        let content = look.clip != 0 || self.heads[e as usize].kind.has_space();
        let needed = [look.grouped != 0, content];
        let old = self.spaces_of(e);
        if old.map(|space| space != NONE) != needed {
            let table = &mut self.scene.table;
            // The next update links the outer one.
            old.into_iter().for_each(|space| table.unlink(space));
            let mut new = old;
            for (space, needed) in new.iter_mut().zip(needed) {
                if needed && *space == NONE {
                    *space = table.new_space(e);
                } else if !needed {
                    table.free_space(std::mem::replace(space, NONE));
                }
            }
            let extra = self.need_extra(e);
            [extra.group_space, extra.content_space] = new;
            self.queue_spaces(e);
            // It can be near the window now.
            self.mark_moved(e);
        } else if self.has(e, flag::WRITTEN) {
            self.mark_moved(e);
        }
    }
    /// The space of an element with its content, and the space of only the content.
    pub(crate) fn spaces_of(&self, e: u32) -> [u32; 2] {
        self.extra(e)
            .map_or([NONE; 2], |x| [x.group_space, x.content_space])
    }
    /// The space that has the place of an element, if it has one.
    fn outer_space(&self, e: u32) -> u32 {
        match self.spaces_of(e) {
            [NONE, content] => content,
            [group, _] => group,
        }
    }
    /// Notes that an element, and so all around it, has a space inside.
    fn note_space(&mut self, mut e: u32) {
        while e != NONE && self.heads[e as usize].spaces & space_flag::INSIDE == 0 {
            self.heads[e as usize].spaces |= space_flag::INSIDE;
            e = self.links[e as usize].parent;
        }
    }
    /// Whether an element, or something inside it, can have a space.
    #[inline]
    pub fn may_have_spaces(&self, e: u32) -> bool {
        self.heads[e as usize].spaces & space_flag::INSIDE != 0
    }
    /// A scheme change can affect the opacity of disabled groups. Only a group
    /// has a space for that opacity, so a window with many labels stays cheap.
    pub(crate) fn queue_disabled_groups(&mut self) {
        for at in 1..self.scene.table.entries.len() {
            let e = self.scene.table.entries[at].owner;
            if e != NONE && self.style(e).look.disabled != 0 {
                self.queue_spaces(e);
            }
        }
    }
    /// The next update computes the entries of an element, or those inside it.
    #[inline(never)]
    pub fn queue_spaces(&mut self, e: u32) {
        self.marks.paint();
        self.scene.table.is_stale = true;
        let flags = &mut self.heads[e as usize].spaces;
        if *flags & space_flag::QUEUED == 0 {
            *flags |= space_flag::QUEUED;
            self.scene.table.queue.push(e);
        }
    }
    /// The next update finds the entry around each entry directly inside an element again,
    /// because the element gets a space or loses one.
    pub fn loosen_spaces(&mut self, e: u32) {
        let mut child = self.links[e as usize].first;
        while child != NONE {
            if self.may_have_spaces(child) {
                match self.outer_space(child) {
                    NONE => self.loosen_spaces(child),
                    space => {
                        self.scene.table.unlink(space);
                        self.queue_spaces(child);
                    }
                }
            }
            child = self.links[child as usize].next;
        }
    }
    /// The depth of an element, or none if it is not in this window.
    fn depth_here(&self, mut e: u32) -> Option<u32> {
        let mut depth = 0;
        loop {
            let parent = self.links[e as usize].parent;
            if parent == NONE {
                return (e == self.root || e == self.layer).then_some(depth);
            }
            e = parent;
            depth += 1;
        }
    }
    /// Where an element is without its own group space: the space, and its place there.
    pub(crate) fn outer(&self, e: u32) -> (u32, [f32; 2]) {
        let place = self.geometry[e as usize].place;
        let (space, at) = self.content_of(self.links[e as usize].parent);
        (space, [at[0] + place[0], at[1] + place[1]])
    }
    /// Where the content of an element starts: the space, and the place there.
    pub(crate) fn content_of(&self, mut e: u32) -> (u32, [f32; 2]) {
        let mut at = [0.; 2];
        while e != NONE {
            let [group, content] = self.spaces_of(e);
            if content != NONE {
                return (content, at);
            }
            if group != NONE {
                return (group, at);
            }
            let place = self.geometry[e as usize].place;
            at = [at[0] + place[0], at[1] + place[1]];
            e = self.links[e as usize].parent;
        }
        (0, at)
    }

    /// Brings the table up to date. Returns the entries whose window changed, with the old
    /// window. An entry comes before those inside it.
    pub(crate) fn update_spaces(&mut self) -> Vec<(u32, Rect)> {
        let table = &mut self.scene.table;
        table.is_stale = false;
        let mut update = std::mem::take(&mut table.update);
        update.is_full = std::mem::take(&mut table.all_changed) || self.scene.rewrite;
        let mut queue = std::mem::take(&mut table.queue);
        let mut order = std::mem::take(&mut update.order);
        for &e in &queue {
            // It can be gone, or be another element now.
            if self.heads[e as usize].spaces & space_flag::QUEUED == 0 {
                continue;
            }
            let Some(depth) = self.depth_here(e) else {
                self.heads[e as usize].spaces &= !space_flag::QUEUED;
                continue;
            };
            order.push((depth, e));
        }
        give_back(&mut queue);
        self.scene.table.queue = queue;

        if update.is_full {
            for &(_, e) in &order {
                self.heads[e as usize].spaces &= !space_flag::QUEUED;
                let own = self.outer_space(e);
                if own != NONE && !self.scene.table.is_linked(own) {
                    self.note_space(e);
                    self.scene.table.link(own, self.outer(e).0);
                }
            }
            let [w, h] = self.scene.size;
            let window = [0., 0., w, h];
            let space = Space {
                clip: window,
                ..NO_SPACE
            };
            self.set_space(0, space, window, &mut update);
            self.compute_inside(0, &mut update);
        } else {
            // From outside to inside, so that each entry is computed once.
            if !order.is_sorted_by_key(|o| o.0) {
                order.sort_unstable_by_key(|o| o.0);
            }
            for &(_, e) in &order {
                if self.heads[e as usize].spaces & space_flag::QUEUED == 0 {
                    // It was inside of another one.
                    continue;
                }
                let (around, at) = self.outer(e);
                let own = self.outer_space(e);
                if own != NONE && !self.scene.table.is_linked(own) {
                    self.note_space(e);
                    self.scene.table.link(own, around);
                    self.compute_spaces(e, around, at, &mut update);
                    continue;
                }
                let owner = self.scene.table.owner(around);
                if owner != NONE && self.heads[owner as usize].spaces & space_flag::DONE != 0 {
                    self.heads[e as usize].spaces &= !space_flag::QUEUED;
                } else {
                    self.compute_near(e, around, at, &mut update);
                }
            }
        }
        for &e in &update.done {
            self.heads[e as usize].spaces &= !space_flag::DONE;
        }
        let windows = std::mem::take(&mut update.windows);
        give_back(&mut order);
        give_back(&mut update.done);
        update.order = order;
        self.scene.table.update = update;
        self.update_rounds();
        windows
    }
    /// Computes the entries of an element that is at `at` in the space `around`. If it has none,
    /// computes those inside it.
    fn compute_near(&mut self, e: u32, around: u32, at: [f32; 2], update: &mut Update) {
        let own = self.outer_space(e);
        if own != NONE {
            // A new one is in the queue too, and is linked in its turn.
            if self.scene.table.is_linked(own) {
                self.compute_spaces(e, around, at, update);
            }
            return;
        }
        self.heads[e as usize].spaces &= !space_flag::QUEUED;
        let mut has_any = false;
        let mut child = self.links[e as usize].first;
        while child != NONE {
            if self.may_have_spaces(child) {
                has_any = true;
                // Adding the places on the way down would round in another order.
                let at = match self.outer_space(child) {
                    NONE => at,
                    _ => self.outer(child).1,
                };
                self.compute_near(child, around, at, update);
            }
            child = self.links[child as usize].next;
        }
        if !has_any {
            self.heads[e as usize].spaces &= !space_flag::INSIDE;
        }
    }
    /// Computes the entries of an element that has some, and those inside if they depend on a
    /// change.
    fn compute_spaces(&mut self, e: u32, around: u32, at: [f32; 2], update: &mut Update) {
        let flags = &mut self.heads[e as usize].spaces;
        let is_queued = *flags & space_flag::QUEUED != 0;
        *flags &= !space_flag::QUEUED;
        let [group, content] = self.spaces_of(e);
        let (mut last, mut at, mut differs) = (around, at, true);
        if group != NONE {
            let (new, window) = self.group_space(e, last, at);
            differs = self.set_space(group, new, window, update);
            (last, at) = (group, [0.; 2]);
        }
        if content != NONE {
            if differs || is_queued || update.is_full {
                let (new, window, round) = self.content_space(e, last, at, content, update.is_full);
                self.set_round(content, round);
                differs = self.set_space(content, new, window, update);
            }
            last = content;
        }
        if differs || update.is_full {
            self.heads[e as usize].spaces |= space_flag::DONE;
            update.done.push(e);
            self.compute_inside(last, update);
        }
    }
    fn compute_inside(&mut self, space: u32, update: &mut Update) {
        let mut inside = self.scene.table.entries[space as usize].first;
        while inside != NONE {
            let Entry { owner, next, .. } = self.scene.table.entries[inside as usize];
            let (_, at) = self.outer(owner);
            self.compute_spaces(owner, space, at, update);
            inside = next;
        }
    }
    /// Notes whether a space cuts at round corners.
    #[inline]
    fn set_round(&mut self, space: u32, round: Option<RoundClip>) {
        let all = &mut self.scene.table.round;
        if let Some(round) = round {
            all.insert(space, round);
        } else if !all.is_empty() {
            all.remove(&space);
        }
    }
    /// Returns whether something differs that the entries inside depend on.
    fn set_space(&mut self, space: u32, new: Space, window: Rect, update: &mut Update) -> bool {
        let table = &mut self.scene.table;
        let entry = &mut table.entries[space as usize];
        let old_window = std::mem::replace(&mut entry.window, window);
        if old_window != window {
            update.windows.push((space, old_window));
        }
        let owner = entry.owner;
        let old = std::mem::replace(&mut table.spaces[space as usize], new);
        if old != new {
            table.changed.push(space);
            table.sync_clips(space);
        }
        // Glyphs are drawn for one scale.
        let scales = old.scale != new.scale;
        // What a translation can bring into the window is written, wherever it was before.
        let comes = window[0] == f32::NEG_INFINITY && old_window[0] != window[0];
        if owner != NONE && (scales || comes && !self.has(owner, flag::WRITTEN)) {
            self.mark_moved(owner);
        }
        old != new || old_window != window
    }
    fn snap(&self, v: [f32; 2]) -> [f32; 2] {
        let factor = self.scene.scale_factor;
        v.map(|v| (v * factor).round() / factor)
    }
    /// The space of an element with its content, and what is written of it.
    fn group_space(&self, e: u32, around: u32, at: [f32; 2]) -> (Space, Rect) {
        let base = self.scene.table.spaces[around as usize];
        let (base, at) = self.left_at(e).unwrap_or((base, at));
        let (opacity, by, is_free) = self.shown_pose(e, &self.style(e).look);
        let window = match is_free {
            false => moved(self.scene.table.window(around), [-at[0], -at[1]]),
            // It can come from anywhere, and moving it must not write its content.
            true => [
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
                f32::INFINITY,
                f32::INFINITY,
            ],
        };
        let offset = [0, 1].map(|a| base.offset[a] + (at[a] + by[a]) * base.scale);
        let new = Space {
            offset: self.snap(offset),
            opacity: base.opacity * opacity,
            ..base
        };
        (new, window)
    }
    /// The space of the content of an element, what is written of it, and the round corners at
    /// which it cuts.
    fn content_space(
        &self,
        e: u32,
        around: u32,
        at: [f32; 2],
        space: u32,
        is_full: bool,
    ) -> (Space, Rect, Option<RoundClip>) {
        let base = self.scene.table.spaces[around as usize];
        let window = moved(self.scene.table.window(around), [-at[0], -at[1]]);
        let shift = |by: [f32; 2]| [0, 1].map(|a| base.offset[a] + (at[a] + by[a]) * base.scale);
        let size = match self.heads[e as usize].kind.scrolls() {
            true => self.view_of(e),
            false => self.geometry[e as usize].size,
        };
        let corner = shift([0.; 2]);
        let area = [
            corner[0],
            corner[1],
            corner[0] + size[0] * base.scale,
            corner[1] + size[1] * base.scale,
        ];
        let mut clip = overlap(base.clip, area);
        let mut round = None;
        let kind = self.heads[e as usize].kind;
        // An input cuts its text at its padding.
        if self.style(e).look.radii != [0.; 4] && kind != Kind::Input {
            let high = shift(self.geometry[e as usize].size);
            let own = self.round_clip(e, corner, high, base.scale);
            clip = overlap(clip, own.rect.map(|v| v / self.scene.scale_factor));
            round = (own.radii != [0.; 4]).then_some(own);
        }
        let clip = [clip[0], clip[1], clip[2].max(clip[0]), clip[3].max(clip[1])];
        let (new, window) = match kind {
            kind if kind.scrolls() => {
                let scroll = self.extra(e).map_or([0.; 2], |x| x.scroll);
                let new = Space {
                    offset: self.snap(shift([-scroll[0], -scroll[1]])),
                    clip,
                    ..base
                };
                // The offset is rounded, so a part of a pixel outside of the view can show.
                let pixel = 1. / (base.scale * self.scene.scale_factor);
                let near = [
                    scroll[0] - pixel,
                    scroll[1] - pixel,
                    scroll[0] + size[0] + pixel,
                    scroll[1] + size[1] + pixel,
                ];
                // The window is larger than the view and stays until the view leaves it, so
                // most frames that scroll write only this entry.
                let old = self.scene.table.window(space);
                let new_window = [
                    near[0] - size[0],
                    near[1] - size[1],
                    near[2] + size[0],
                    near[3] + size[1],
                ];
                let extent = |r: Rect, a: usize| r[a + 2] - r[a];
                let fits = [0, 1].map(|a| (extent(old, a) - extent(new_window, a)).abs() < pixel);
                let window = match fits == [true; 2] && contains(old, near) && !is_full {
                    true => old,
                    false => new_window,
                };
                (new, window)
            }
            Kind::Input => {
                let layout = &self.style(e).layout;
                let scroll = self.input(e).map_or(0., |i| i.scroll);
                let is_area = self.input(e).is_some_and(|i| i.spec.area.is_some());
                let (scroll, top) = match is_area {
                    true => (0., layout.padding[1] - scroll),
                    false => (scroll, (size[1] - layout.line()) / 2.),
                };
                // Lines of an area scroll below its edges.
                let [low, high] = match is_area {
                    true => [layout.padding[1], size[1] - layout.padding[3]]
                        .map(|y| base.offset[1] + (at[1] + y) * base.scale),
                    false => [clip[1], clip[3]],
                };
                // The caret can be directly at the edge.
                let padding = layout.input_padding();
                let left = (padding[0] - 2.).max(0.);
                let right = size[0] - (padding[2] - 2.).max(0.);
                let from = base.offset[0] + (at[0] + left) * base.scale;
                let to = base.offset[0] + (at[0] + right) * base.scale;
                let new = Space {
                    offset: self.snap(shift([padding[0] - scroll, top])),
                    clip: [
                        clip[0].max(from),
                        clip[1].max(low),
                        clip[2].min(to).max(clip[0].max(from)),
                        clip[3].min(high).max(clip[1].max(low)),
                    ],
                    ..base
                };
                (new, window)
            }
            Kind::Fit => {
                let (rest, scale) = self.canvas_place(e, size);
                let new = Space {
                    offset: self.snap(shift(rest)),
                    scale: base.scale * scale,
                    clip,
                    ..base
                };
                let window = moved(window, [-rest[0], -rest[1]]);
                let window = window.map(|v| if scale > 0. { v / scale } else { 0. });
                (new, window)
            }
            _ => {
                let new = Space {
                    offset: self.snap(corner),
                    clip,
                    ..base
                };
                (new, window)
            }
        };
        (new, window, round)
    }
    /// Where a scaled canvas starts in its element, and its scale.
    pub(crate) fn canvas_place(&self, e: u32, size: [f32; 2]) -> ([f32; 2], f32) {
        let canvas = self.style(e).layout.canvas;
        let scale = (size[0] / canvas[0]).min(size[1] / canvas[1]);
        let scale = if scale.is_finite() { scale.max(0.) } else { 0. };
        let rest = [0, 1].map(|a| (size[a] - canvas[a] * scale) / 2.);
        (rest, scale)
    }
}

#[cfg(test)]
impl Table {
    pub fn places(&self) -> usize {
        self.entries.len()
    }
    pub fn in_use(&self) -> usize {
        self.entries.len() - self.free.len()
    }
}
#[cfg(test)]
impl Tree {
    /// Computes the complete table from the elements, and compares it with the one that only
    /// got the changes. Also checks what the entries and elements know of each other.
    pub fn check_spaces(&self) {
        fn check(tree: &Tree, e: u32, around: u32, count: &mut usize) -> bool {
            let table = &tree.scene.table;
            let what = (tree.heads[e as usize].kind, tree.texts[e as usize].as_str());
            let same = |space: u32, (new, window): (Space, Rect)| {
                assert_eq!(table.spaces[space as usize], new, "{space} of {what:?}");
                assert_eq!(table.window(space), window, "{space} of {what:?}");
                assert_eq!(table.owner(space), e, "{space} of {what:?}");
            };
            let [group, content] = tree.spaces_of(e);
            let outer = tree.outer_space(e);
            if outer != NONE {
                let mut inside = table.entries[around as usize].first;
                while inside != outer {
                    assert_ne!(inside, NONE, "{what:?} is not in {around}");
                    inside = table.entries[inside as usize].next;
                }
            }
            let (mut last, mut at) = tree.outer(e);
            assert_eq!(last, around, "{what:?}");
            if group != NONE {
                same(group, tree.group_space(e, last, at));
                (last, at) = (group, [0.; 2]);
                *count += 1;
            }
            if content != NONE {
                let (new, window, round) = tree.content_space(e, last, at, content, false);
                same(content, (new, window));
                assert_eq!(table.round.get(&content), round.as_ref(), "{what:?}");
                last = content;
                *count += 1;
            }
            let mut has_any = outer != NONE;
            let mut child = tree.links[e as usize].first;
            while child != NONE {
                has_any |= check(tree, child, last, count);
                child = tree.links[child as usize].next;
            }
            let flags = tree.heads[e as usize].spaces;
            assert!(!has_any || flags & space_flag::INSIDE != 0, "{what:?}");
            let others = !(space_flag::INSIDE | space_flag::FAR_OUT);
            assert_eq!(flags & others, 0, "{what:?}");
            has_any
        }
        let [w, h] = self.scene.size;
        assert_eq!(self.scene.table.spaces[0].clip, [0., 0., w, h]);
        let mut count = 1;
        for root in [self.root, self.layer] {
            check(self, root, 0, &mut count);
        }
        count += self
            .scene
            .table
            .canvas
            .values()
            .map(Vec::len)
            .sum::<usize>();
        assert_eq!(count, self.scene.table.in_use());
        let table = &self.scene.table;
        if let Some(rounds) = &table.rounds {
            assert_eq!(rounds.spaces(), table.places());
        }
    }
}
