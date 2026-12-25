//! Writes elements into the scene. Only the backend keeps the instances.
//!
//! Each element owns a range of instances. Segments of the buffer, one after the other, give the
//! order of drawing. An element that needs more room moves to the end of the buffer, which cuts
//! its segment. When there are too many segments, or too much unused room, the whole scene is
//! written again.
use crate::{
    scene::{Draw, Instance, Kind as Shape, Paint, Space, VideoId, Write},
    style::{Align, Length},
    text::{Fit, Glyph, TextEngine},
    tree::{Kind, NONE, Room, Tree, flag},
    words::Words,
};
use std::ops::Range;

/// With more segments, one full write is cheaper than drawing them in each frame.
const MOST_SEGMENTS: usize = 24;
/// Up to this many instances of a removed element become empty. More leave the draw list.
const MOST_CLEARED: u32 = 64;

/// Left, top, right and bottom.
type Rect = [f32; 4];
const fn moved(r: Rect, by: [f32; 2]) -> Rect {
    [r[0] + by[0], r[1] + by[1], r[2] + by[0], r[3] + by[1]]
}
fn meets(a: Rect, b: Rect) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}
fn contains(a: Rect, b: Rect) -> bool {
    a[0] <= b[0] && a[1] <= b[1] && a[2] >= b[2] && a[3] >= b[3]
}
fn overlap(a: Rect, b: Rect) -> Rect {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

/// The place of a group of elements in the table of spaces.
#[derive(Clone, Copy)]
struct Entry {
    /// The element, or [`NONE`] for an unused entry.
    owner: u32,
    /// The space has the element too, not only its content.
    group: bool,
    /// What is written to the scene, in the coordinates of the space.
    window: Rect,
    /// Physical pixels per unit of the space.
    raster: f32,
}
const UNUSED: Entry = Entry {
    owner: NONE,
    group: false,
    window: [0.; 4],
    raster: 0.,
};
const NO_SPACE: Space = Space {
    offset: [0.; 2],
    scale: 1.,
    opacity: 1.,
    clip: [0.; 4],
};

/// Where an element is written.
#[derive(Clone, Copy)]
struct Spot {
    space: u32,
    /// Left and top of the element in the space.
    at: [f32; 2],
    window: Rect,
    raster: f32,
}

/// A video in the scene. An instance that draws nothing keeps its place in the order.
struct Video {
    element: u32,
    /// Number of that instance among those of the element.
    slot: u32,
    draw: Draw,
}
/// What the backend has, without the instances themselves.
#[derive(Default)]
pub(crate) struct Scene {
    /// Elements with a flag for painting, and new ones.
    pub queue: Vec<u32>,
    /// Rooms of elements that are gone.
    dead: Vec<Room>,
    pub segments: Vec<Range<u32>>,
    /// End of the used part of the buffer.
    pub end: u32,
    /// Instances in rooms that nothing uses.
    unused: u32,
    pub writes: Vec<Write>,
    pub data: Vec<Instance>,
    /// End of the room that belongs to the last write.
    write_end: u32,
    entries: Vec<Entry>,
    pub spaces: Vec<Space>,
    free: Vec<u32>,
    /// The table of spaces has to be computed again.
    pub spaces_changed: bool,
    /// The table differs from the one that was read last.
    pub send_spaces: bool,
    pub rewrite: bool,
    /// Elements that show a video.
    videos: Vec<Video>,
    /// An input whose caret became visible or hidden, if nothing else changed there.
    pub blinking: Option<u32>,
    /// Canvases with new samples.
    pub grown: Vec<u32>,
    pub size: [f32; 2],
    pub scale_factor: f32,
    glyphs: Vec<Glyph>,
    generation: u32,
}
impl Scene {
    fn new_space(&mut self, owner: u32, group: bool) -> u32 {
        self.spaces_changed = true;
        if self.entries.is_empty() {
            self.entries.push(UNUSED);
            self.spaces.push(NO_SPACE);
        }
        let entry = Entry {
            owner,
            group,
            ..UNUSED
        };
        if let Some(space) = self.free.pop() {
            self.entries[space as usize] = entry;
            return space;
        }
        self.entries.push(entry);
        self.spaces.push(NO_SPACE);
        self.entries.len() as u32 - 1
    }
    pub fn free_space(&mut self, space: u32) {
        if space != NONE {
            self.entries[space as usize] = UNUSED;
            self.spaces[space as usize] = NO_SPACE;
            self.free.push(space);
            self.spaces_changed = true;
        }
    }

    /// Draws the rooms of elements that are gone no more.
    pub fn take_back(&mut self, rooms: Vec<Room>) {
        self.dead.extend(rooms);
    }
    fn is_mostly_unused(&self) -> bool {
        self.unused > self.end / 2 + 1024
    }
    pub fn has_dead(&self) -> bool {
        !self.dead.is_empty()
    }
    pub fn forget_videos(&mut self, is_here: impl Fn(u32) -> bool) {
        self.videos.retain(|v| is_here(v.element));
    }

    /// Starts to write instances to `at`. The data has to follow directly.
    fn start_write(&mut self, at: u32) {
        let start = self.data.len() as u32;
        if let Some(last) = self.writes.last_mut()
            && last.data.end == start
            && self.write_end == at
        {
            // The room between both writes is spare, so it is empty.
            let end = last.at + (last.data.end - last.data.start);
            self.data
                .resize((start + at - end) as usize, Instance::default());
            return;
        }
        self.writes.push(Write {
            at,
            data: start..start,
        });
    }
    /// Ends a write whose room ends at `end`.
    fn finish_write(&mut self, end: u32) {
        if let Some(last) = self.writes.last_mut() {
            last.data.end = self.data.len() as u32;
            self.write_end = end;
        }
    }
    /// A backend may copy the writes in any order.
    #[cfg(debug_assertions)]
    fn check_writes(&self) {
        let end = |w: &Write| w.at + w.data.end - w.data.start;
        let mut writes: Vec<_> = self.writes.iter().collect();
        writes.sort_unstable_by_key(|w| w.at);
        for pair in writes.windows(2) {
            assert!(end(pair[0]) <= pair[1].at, "writes overlap: {pair:?}");
        }
    }
    fn clear_room(&mut self, room: Room) {
        self.start_write(room.at);
        let end = self.data.len() + room.len as usize;
        self.data.resize(end, Instance::default());
        self.finish_write(room.at + room.capacity);
    }
    /// The segment that contains an instance.
    fn segment(&self, at: u32) -> usize {
        self.segments
            .iter()
            .position(|s| s.contains(&at))
            .expect("each room is in a segment")
    }
    /// Takes a room out of the draw list, or empties it.
    fn drop_room(&mut self, room: Room) {
        if room.capacity == 0 {
            return;
        }
        self.unused += room.capacity;
        let at = self.segment(room.at);
        let end = room.at + room.capacity;
        let segment = self.segments[at].clone();
        if segment.start == room.at {
            self.segments[at].start = end;
        } else if segment.end == end {
            self.segments[at].end = room.at;
        } else if room.len <= MOST_CLEARED {
            self.clear_room(room);
            return;
        } else {
            self.segments[at].end = room.at;
            self.segments.insert(at + 1, end..segment.end);
        }
        if self.segments[at].is_empty() {
            self.segments.remove(at);
        }
    }
    /// Draws a new range instead of a room, whose content stays in the buffer.
    fn replace_room(&mut self, old: Room, new: Range<u32>) {
        self.unused += old.capacity;
        let at = self.segment(old.at);
        let segment = self.segments[at].clone();
        let parts = [
            segment.start..old.at,
            new,
            old.at + old.capacity..segment.end,
        ];
        self.segments
            .splice(at..=at, parts.into_iter().filter(|p| !p.is_empty()));
    }
    /// Draws a new range directly after the instance before `after`, or first.
    fn insert_segment(&mut self, after: Option<u32>, new: Range<u32>) {
        if new.is_empty() {
            return;
        }
        let Some(end) = after else {
            self.segments.insert(0, new);
            return;
        };
        let at = self.segment(end - 1);
        let segment = self.segments[at].clone();
        if segment.end == end {
            match end == new.start {
                true => self.segments[at].end = new.end,
                false => self.segments.insert(at + 1, new),
            }
        } else {
            self.segments[at].end = end;
            self.segments.insert(at + 1, new);
            self.segments.insert(at + 2, end..segment.end);
        }
    }
}

/// Spare room for a text, so that a few more glyphs fit.
const fn capacity(len: u32) -> u32 {
    if len < 2 { len } else { len + 2 + len / 8 }
}

impl Tree {
    /// Gives an element the spaces that its kind and style need.
    pub fn update_spaces_of(&mut self, e: u32) {
        let look = self.style(e).look;
        let content = look.clip != 0 || self.heads[e as usize].kind.has_space();
        let extra = self.need_extra(e);
        let (mut group_space, mut content_space) = (extra.group_space, extra.content_space);
        for (space, needed, group) in [
            (&mut group_space, look.grouped != 0, true),
            (&mut content_space, content, false),
        ] {
            if needed && *space == NONE {
                *space = self.scene.new_space(e, group);
            } else if !needed && *space != NONE {
                self.scene.free_space(std::mem::replace(space, NONE));
            }
        }
        let extra = self.need_extra(e);
        (extra.group_space, extra.content_space) = (group_space, content_space);
        if self.has(e, flag::WRITTEN) {
            self.mark_moved(e);
        }
    }
    fn spaces_of(&self, e: u32) -> [u32; 2] {
        self.extra(e)
            .map_or([NONE; 2], |x| [x.group_space, x.content_space])
    }
    /// Notes that an element without a life leaves its room.
    pub fn leave_room(&mut self, e: u32) {
        if self.has(e, flag::WRITTEN) {
            let room = self.rooms[e as usize];
            if room.capacity > 0 {
                self.scene.dead.push(room);
            }
            self.heads[e as usize].flags &= !flag::WRITTEN;
        }
    }
    /// Takes an element with its content out of the scene.
    pub fn leave_scene(&mut self, e: u32) {
        self.leave_room(e);
        let mut child = self.links[e as usize].first;
        while child != NONE {
            if self.has(child, flag::WRITTEN) {
                self.leave_scene(child);
            }
            child = self.links[child as usize].next;
        }
    }
    /// Notes that an element with its content has no rooms any more.
    fn forget_written(&mut self, e: u32) {
        self.heads[e as usize].flags &= !flag::WRITTEN;
        let mut child = self.links[e as usize].first;
        while child != NONE {
            if self.has(child, flag::WRITTEN) {
                self.forget_written(child);
            }
            child = self.links[child as usize].next;
        }
    }
    fn drop_dead(&mut self) {
        let dead = std::mem::take(&mut self.scene.dead);
        for room in &dead {
            self.scene.drop_room(*room);
        }
        self.scene.dead = dead;
        self.scene.dead.clear();
    }

    /// Where the content of an element is, if the element itself is at `spot`.
    fn inside(&self, e: u32, spot: Spot) -> Spot {
        match self.spaces_of(e)[1] {
            NONE => spot,
            space => self.start_of(space),
        }
    }
    fn start_of(&self, space: u32) -> Spot {
        let entry = &self.scene.entries[space as usize];
        Spot {
            space,
            at: [0.; 2],
            window: entry.window,
            raster: entry.raster,
        }
    }
    /// Where a child is, if the content of its parent starts at `spot`.
    fn child_spot(&self, child: u32, spot: Spot) -> Spot {
        match self.spaces_of(child)[0] {
            NONE => {
                let place = self.geometry[child as usize].place;
                Spot {
                    at: [spot.at[0] + place[0], spot.at[1] + place[1]],
                    ..spot
                }
            }
            space => self.start_of(space),
        }
    }
    /// Where an element is without its own group space: the space, and its place there.
    fn outer(&self, e: u32) -> (u32, [f32; 2]) {
        let place = self.geometry[e as usize].place;
        let (space, at) = self.content_of(self.links[e as usize].parent);
        (space, [at[0] + place[0], at[1] + place[1]])
    }
    /// Where the content of an element starts: the space, and the place there.
    fn content_of(&self, mut e: u32) -> (u32, [f32; 2]) {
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
    /// Where the content of an element is. None if the element is not in the scene, or is
    /// written anyway.
    fn content_spot(&self, e: u32) -> Option<Spot> {
        let mut parent = e;
        while parent != NONE {
            let head = &self.heads[parent as usize];
            let shown = head.kind == Kind::Group || head.flags & flag::WRITTEN != 0;
            if !shown || head.flags & (flag::MOVED | flag::FRESH) != 0 {
                return None;
            }
            parent = self.links[parent as usize].parent;
        }
        let (space, at) = self.content_of(e);
        Some(Spot {
            at,
            ..self.start_of(space)
        })
    }

    /// Computes the table of spaces. Returns those whose window changed, with the old window.
    fn update_spaces(&mut self) -> Vec<(u32, Rect)> {
        self.scene.spaces_changed = false;
        if self.scene.entries.is_empty() {
            self.scene.entries.push(UNUSED);
            self.scene.spaces.push(NO_SPACE);
        }
        let [w, h] = self.scene.size;
        let factor = self.scene.scale_factor;
        let mut changed = Vec::new();
        self.set_space(
            0,
            Space {
                clip: [0., 0., w, h],
                ..NO_SPACE
            },
            [0., 0., w, h],
            &mut changed,
        );
        // Parents first, because a space is computed from the one around it.
        let entries = self.scene.entries.iter().enumerate();
        let mut order: Vec<_> = entries
            .filter(|(_, entry)| entry.owner != NONE)
            .map(|(space, entry)| (self.depth_of(entry.owner), !entry.group, space as u32))
            .collect();
        order.sort_unstable();
        for (_, _, space) in order {
            let Entry {
                owner: e,
                group,
                window: old,
                ..
            } = self.scene.entries[space as usize];
            let own_group = self.spaces_of(e)[0];
            let (around, at) = match !group && own_group != NONE {
                true => (own_group, [0.; 2]),
                false => self.outer(e),
            };
            let base = self.scene.spaces[around as usize];
            let window = self.scene.entries[around as usize].window;
            let mut window = moved(window, [-at[0], -at[1]]);
            let shift =
                |by: [f32; 2]| [0, 1].map(|a| base.offset[a] + (at[a] + by[a]) * base.scale);
            let snap = |v: [f32; 2]| v.map(|v| (v * factor).round() / factor);
            if group {
                let look = &self.style(e).look;
                if look.translate != [0.; 2] {
                    // It can come from anywhere, and moving it must not write its content.
                    let all = f32::INFINITY;
                    window = [-all, -all, all, all];
                }
                let new = Space {
                    offset: snap(shift(look.translate)),
                    opacity: base.opacity * look.shown_opacity(),
                    ..base
                };
                self.set_space(space, new, window, &mut changed);
                continue;
            }
            let size = self.geometry[e as usize].size;
            let corner = shift([0.; 2]);
            let area = [
                corner[0],
                corner[1],
                corner[0] + size[0] * base.scale,
                corner[1] + size[1] * base.scale,
            ];
            let clip = overlap(base.clip, area);
            let clip = [clip[0], clip[1], clip[2].max(clip[0]), clip[3].max(clip[1])];
            let kind = self.heads[e as usize].kind;
            if kind.scrolls() {
                let scroll = self.extra(e).map_or([0.; 2], |x| x.scroll);
                let new = Space {
                    offset: snap(shift([-scroll[0], -scroll[1]])),
                    clip,
                    ..base
                };
                let view = moved([0., 0., size[0], size[1]], scroll);
                // The window is larger than the view and stays until the view leaves it, so
                // most frames that scroll write only this entry.
                let fits = old[2] - old[0] == size[0] * 3. && old[3] - old[1] == size[1] * 3.;
                let window = match fits && contains(old, view) && !self.scene.rewrite {
                    true => old,
                    false => [
                        view[0] - size[0],
                        view[1] - size[1],
                        view[0] - size[0] + size[0] * 3.,
                        view[1] - size[1] + size[1] * 3.,
                    ],
                };
                self.set_space(space, new, window, &mut changed);
            } else if kind == Kind::Input {
                let layout = &self.style(e).layout;
                let scroll = self.input(e).map_or(0., |i| i.scroll);
                let top = (size[1] - layout.line()) / 2.;
                // The caret can be directly at the edge.
                let left = (layout.padding[0] - 2.).max(0.);
                let right = size[0] - (layout.padding[2] - 2.).max(0.);
                let from = base.offset[0] + (at[0] + left) * base.scale;
                let to = base.offset[0] + (at[0] + right) * base.scale;
                let new = Space {
                    offset: snap(shift([layout.padding[0] - scroll, top])),
                    clip: [
                        clip[0].max(from),
                        clip[1],
                        clip[2].min(to).max(clip[0].max(from)),
                        clip[3],
                    ],
                    ..base
                };
                self.set_space(space, new, window, &mut changed);
            } else if kind == Kind::Fit {
                let (rest, scale) = self.canvas_place(e, size);
                let new = Space {
                    offset: snap(shift(rest)),
                    scale: base.scale * scale,
                    clip,
                    ..base
                };
                let window = moved(window, [-rest[0], -rest[1]]);
                let window = window.map(|v| if scale > 0. { v / scale } else { 0. });
                self.set_space(space, new, window, &mut changed);
            } else {
                let new = Space {
                    offset: snap(corner),
                    clip,
                    ..base
                };
                self.set_space(space, new, window, &mut changed);
            }
        }
        changed
    }
    /// Where a scaled canvas starts in its element, and its scale.
    pub(crate) fn canvas_place(&self, e: u32, size: [f32; 2]) -> ([f32; 2], f32) {
        let canvas = self.style(e).layout.canvas;
        let scale = (size[0] / canvas[0]).min(size[1] / canvas[1]);
        let scale = if scale.is_finite() { scale.max(0.) } else { 0. };
        let rest = [0, 1].map(|a| (size[a] - canvas[a] * scale) / 2.);
        (rest, scale)
    }
    fn set_space(&mut self, space: u32, new: Space, window: Rect, changed: &mut Vec<(u32, Rect)>) {
        let raster = new.scale * self.scene.scale_factor;
        let entry = &mut self.scene.entries[space as usize];
        let old = std::mem::replace(&mut entry.window, window);
        let old_raster = std::mem::replace(&mut entry.raster, raster);
        let owner = entry.owner;
        if old != window {
            changed.push((space, old));
        }
        if self.scene.spaces[space as usize] != new {
            self.scene.spaces[space as usize] = new;
            self.scene.send_spaces = true;
        }
        if old_raster != raster && owner != NONE {
            // Glyphs are drawn for one scale.
            self.mark_moved(owner);
        }
    }

    /// Brings the scene up to date.
    pub fn paint(&mut self, text: &mut dyn TextEngine) {
        self.scene.writes.clear();
        self.scene.data.clear();
        self.scene.write_end = NONE;
        self.drop_dead();
        // If much content has left, writing the changes first would be for nothing.
        self.scene.rewrite |=
            text.generation() != self.scene.generation || self.scene.is_mostly_unused();
        self.paint_until_stable(text);
        if let Some(e) = self.scene.blinking.take()
            && let Some((at, caret)) = self.blink(e)
        {
            self.scene.start_write(at);
            self.scene.data.push(caret);
            self.scene.finish_write(at + 1);
        }
        // What was written completely has them already.
        for e in std::mem::take(&mut self.scene.grown) {
            self.write_samples(e);
        }
        self.scene.writes.retain(|w| !w.data.is_empty());
        #[cfg(debug_assertions)]
        self.scene.check_writes();
    }
    fn paint_until_stable(&mut self, text: &mut dyn TextEngine) {
        // Glyphs can move in their texture while others are written.
        for _ in 0..3 {
            self.scene.generation = text.generation();
            if !self.scene.rewrite {
                self.paint_changes(text);
            }
            self.scene.rewrite |= text.generation() != self.scene.generation
                || self.scene.segments.len() > MOST_SEGMENTS
                || self.scene.is_mostly_unused();
            if !self.scene.rewrite {
                return;
            }
            self.scene.generation = text.generation();
            self.paint_everything(text);
            if text.generation() == self.scene.generation {
                return;
            }
            self.scene.rewrite = true;
        }
        log::warn!("the glyphs of one frame do not fit into the glyph texture");
        self.scene.rewrite = false;
    }
    fn paint_everything(&mut self, text: &mut dyn TextEngine) {
        self.update_spaces();
        self.scene.queue.clear();
        self.scene.writes.clear();
        self.scene.data.clear();
        self.scene.dead.clear();
        (self.scene.end, self.scene.unused) = (0, 0);
        self.scene.start_write(0);
        self.write_tree(text, self.root, self.start_of(0));
        self.write_tree(text, self.layer, self.start_of(0));
        self.scene.finish_write(self.scene.end);
        self.scene.segments.clear();
        if self.scene.end > 0 {
            self.scene.segments.push(0..self.scene.end);
        } else {
            self.scene.writes.clear();
        }
        self.scene.rewrite = false;
    }
    fn paint_changes(&mut self, text: &mut dyn TextEngine) {
        if self.scene.spaces_changed {
            for (space, old) in self.update_spaces() {
                self.refresh(text, space, old);
            }
        }
        let mut queue = std::mem::take(&mut self.scene.queue);
        // In the order of the buffer, neighbours join into one write.
        let sorted = queue
            .windows(2)
            .all(|w| self.rooms[w[0] as usize].at <= self.rooms[w[1] as usize].at);
        if !sorted {
            queue.sort_by_key(|e| {
                let written = self.has(*e, flag::WRITTEN);
                (
                    !written,
                    if written {
                        self.rooms[*e as usize].at
                    } else {
                        0
                    },
                )
            });
        }
        // Often many neighbours moved, and what is around them stays where it is.
        let mut last = (NONE, None);
        for &e in &queue {
            let flags = self.heads[e as usize].flags;
            if flags & (flag::PAINT | flag::MOVED | flag::FRESH) == 0
                || self.heads[e as usize].birth == 0
            {
                continue;
            }
            let parent = self.links[e as usize].parent;
            if last.0 != parent || parent == NONE {
                last = (parent, self.content_spot(parent));
            }
            let Some(spot) = last.1.map(|around| self.child_spot(e, around)) else {
                // What is not in the scene is written when its parent enters.
                self.heads[e as usize].flags &= !(flag::PAINT | flag::MOVED);
                continue;
            };
            if flags & flag::FRESH != 0 {
                self.insert_tree(text, e, spot);
            } else if flags & flag::MOVED != 0 {
                self.write_moved(text, e, spot);
            } else {
                self.heads[e as usize].flags &= !flag::PAINT;
                // It can have left the window in this frame, and its room is no longer its own.
                if flags & flag::WRITTEN != 0 {
                    self.write_again(text, e, spot);
                }
            }
            if self.scene.segments.len() > MOST_SEGMENTS {
                // All flags are cleared by the full write.
                self.scene.rewrite = true;
                break;
            }
        }
        queue.clear();
        self.scene.queue = queue;
    }

    /// The draw list: all segments, cut where a video is.
    pub fn draws(&mut self, out: &mut Vec<Draw>) {
        out.clear();
        let heads = &self.heads;
        self.scene.videos.retain(|v| {
            let head = &heads[v.element as usize];
            head.kind == Kind::Video && head.flags & flag::WRITTEN != 0
        });
        let place = |v: &Video| self.rooms[v.element as usize].at + v.slot;
        for segment in &self.scene.segments {
            let mut start = segment.start;
            let inside = self
                .scene
                .videos
                .iter()
                .filter(|v| segment.contains(&place(v)));
            let mut inside: Vec<_> = inside.collect();
            inside.sort_unstable_by_key(|v| place(v));
            for video in inside {
                let at = place(video);
                out.push(Draw::Instances(start..at));
                out.push(video.draw.clone());
                start = at + 1;
            }
            out.push(Draw::Instances(start..segment.end));
        }
        out.retain(|d| !matches!(d, Draw::Instances(range) if range.is_empty()));
    }
    /// Whether an element, or something inside it, can be in the window.
    fn is_near(&self, e: u32, spot: Spot) -> bool {
        if self.heads[e as usize].kind == Kind::Group || self.has(e, flag::OVERFLOW) {
            return true;
        }
        let size = self.geometry[e as usize].size;
        // A shadow ends after three standard deviations.
        let more = self.style(e).look.shadow * 3.;
        let rect = [
            spot.at[0] - more,
            spot.at[1] - more,
            spot.at[0] + size[0] + more,
            spot.at[1] + size[1] + more,
        ];
        meets(rect, spot.window)
    }
    /// Writes a tree that has no room yet to the end of the data.
    fn write_tree(&mut self, text: &mut dyn TextEngine, e: u32, spot: Spot) {
        let near = self.is_near(e, spot);
        let flags = &mut self.heads[e as usize].flags;
        *flags &= !(flag::FRESH | flag::PAINT | flag::MOVED);
        if !near {
            // In a full write, the last one can have written it.
            if *flags & flag::WRITTEN != 0 {
                self.forget_written(e);
            }
            return;
        }
        *flags |= flag::WRITTEN;
        let start = self.scene.data.len();
        self.write_element(text, e, spot);
        let len = (self.scene.data.len() - start) as u32;
        let capacity = capacity(len);
        self.scene
            .data
            .resize(start + capacity as usize, Instance::default());
        self.rooms[e as usize] = Room {
            at: self.scene.end,
            len,
            capacity,
        };
        self.scene.end += capacity;
        let inside = self.inside(e, spot);
        let mut child = self.links[e as usize].first;
        while child != NONE {
            self.write_tree(text, child, self.child_spot(child, inside));
            child = self.links[child as usize].next;
        }
    }
    /// Writes a new tree and draws it at its place in the order.
    fn insert_tree(&mut self, text: &mut dyn TextEngine, e: u32, spot: Spot) {
        let start = self.scene.end;
        self.scene.start_write(start);
        self.write_tree(text, e, spot);
        self.scene.finish_write(self.scene.end);
        if self.scene.end > start {
            let after = self.end_before(e);
            self.scene.insert_segment(after, start..self.scene.end);
        }
    }
    /// Writes an element into its room, or into a new one if it needs more.
    fn write_again(&mut self, text: &mut dyn TextEngine, e: u32, spot: Spot) {
        let room = self.rooms[e as usize];
        // Without a room, the next free place may turn out to be its place.
        let at = if room.capacity > 0 {
            room.at
        } else {
            self.scene.end
        };
        self.scene.start_write(at);
        let start = self.scene.data.len();
        self.write_element(text, e, spot);
        let len = (self.scene.data.len() - start) as u32;
        if len <= room.capacity {
            // Glyphs that are no longer needed become empty.
            let end = start + len.max(room.len) as usize;
            self.scene.data.resize(end, Instance::default());
            self.scene.finish_write(at + room.capacity);
            self.rooms[e as usize].len = len;
            return;
        }
        // Take the content out of the last write and give it a write at the end of the buffer.
        let content = self.scene.data.split_off(start);
        self.scene.finish_write(at);
        let new = Room {
            at: self.scene.end,
            len,
            capacity: capacity(len),
        };
        self.scene.start_write(new.at);
        self.scene.data.extend(content);
        let end = self.scene.data.len() + (new.capacity - len) as usize;
        self.scene.data.resize(end, Instance::default());
        self.scene.end += new.capacity;
        self.scene.finish_write(self.scene.end);
        let range = new.at..new.at + new.capacity;
        if room.capacity > 0 {
            self.scene.replace_room(room, range);
        } else {
            let after = self.end_before(e);
            self.scene.insert_segment(after, range);
        }
        self.rooms[e as usize] = new;
    }
    /// Writes an element with its content again after its place changed.
    fn write_moved(&mut self, text: &mut dyn TextEngine, e: u32, spot: Spot) {
        let near = self.is_near(e, spot);
        let written = self.has(e, flag::WRITTEN);
        self.heads[e as usize].flags &= !(flag::PAINT | flag::MOVED);
        match (written, near) {
            (true, true) => {
                self.write_again(text, e, spot);
                let inside = self.inside(e, spot);
                let mut child = self.links[e as usize].first;
                while child != NONE {
                    let spot = self.child_spot(child, inside);
                    match self.has(child, flag::FRESH) {
                        true => self.insert_tree(text, child, spot),
                        false => self.write_moved(text, child, spot),
                    }
                    child = self.links[child as usize].next;
                }
            }
            (true, false) => self.take_out(e),
            (false, true) => self.insert_tree(text, e, spot),
            (false, false) => {}
        }
    }
    fn take_out(&mut self, e: u32) {
        self.leave_scene(e);
        self.drop_dead();
    }
    /// Adds and removes content after the window of a space changed.
    fn refresh(&mut self, text: &mut dyn TextEngine, space: u32, old: Rect) {
        let Entry { owner, group, .. } = self.scene.entries[space as usize];
        let e = if owner == NONE { self.root } else { owner };
        let mut parent = e;
        while parent != NONE {
            let head = &self.heads[parent as usize];
            let shown = head.kind == Kind::Group || head.flags & flag::WRITTEN != 0;
            // If it moved, everything in it is written again anyway.
            if !shown || head.flags & (flag::MOVED | flag::FRESH) != 0 {
                return;
            }
            parent = self.links[parent as usize].parent;
        }
        let spot = self.start_of(space);
        if group && self.spaces_of(e)[1] != NONE {
            return;
        }
        let same = overlap(old, spot.window);
        self.refresh_children(text, e, spot, same);
        if owner == NONE {
            self.refresh_children(text, self.layer, spot, same);
        }
    }
    fn refresh_children(&mut self, text: &mut dyn TextEngine, e: u32, inside: Spot, same: Rect) {
        let mut child = self.links[e as usize].first;
        while child != NONE {
            let next = self.links[child as usize].next;
            // An element with a space of its own is refreshed with that space, but whether it
            // is near depends on this one.
            let [group, content] = self.spaces_of(child);
            let spot = self.child_spot(child, inside);
            let flags = self.heads[child as usize].flags;
            if flags & (flag::MOVED | flag::FRESH) == 0 {
                match (flags & flag::WRITTEN != 0, self.is_near(child, spot)) {
                    (true, false) => self.take_out(child),
                    (false, true) => self.insert_tree(text, child, spot),
                    (true, true) if group == NONE && content == NONE => {
                        let size = self.geometry[child as usize].size;
                        let [x, y] = spot.at;
                        let known = contains(same, [x, y, x + size[0], y + size[1]])
                            && !self.has(child, flag::OVERFLOW)
                            && self.heads[child as usize].kind != Kind::Group;
                        if !known {
                            self.refresh_children(text, child, spot, same);
                        }
                    }
                    _ => {}
                }
            }
            child = next;
        }
    }
    /// End of the room that is drawn directly before an element.
    fn end_before(&self, mut e: u32) -> Option<u32> {
        loop {
            let mut sibling = self.links[e as usize].previous;
            while sibling != NONE {
                if let Some(end) = self.last_end(sibling) {
                    return Some(end);
                }
                sibling = self.links[sibling as usize].previous;
            }
            if e == self.layer {
                return self.last_end(self.root);
            }
            e = self.links[e as usize].parent;
            if e == NONE {
                return None;
            }
            let room = self.rooms[e as usize];
            if self.has(e, flag::WRITTEN) && room.capacity > 0 {
                return Some(room.at + room.capacity);
            }
        }
    }
    /// End of the last room in a tree.
    fn last_end(&self, e: u32) -> Option<u32> {
        if !self.has(e, flag::WRITTEN) {
            return None;
        }
        let mut child = self.links[e as usize].last;
        while child != NONE {
            if let Some(end) = self.last_end(child) {
                return Some(end);
            }
            child = self.links[child as usize].previous;
        }
        let room = self.rooms[e as usize];
        (room.capacity > 0).then_some(room.at + room.capacity)
    }

    fn write_samples(&mut self, e: u32) {
        let room = self.rooms[e as usize];
        // What is not in the scene is written when it enters.
        if !self.has(e, flag::WRITTEN) {
            return;
        }
        let Some(mut drawing) = self.drawing_mut(e).map(std::mem::take) else {
            return;
        };
        drawing.write_samples(|slot, entries| {
            if !entries.is_empty() {
                self.scene.start_write(room.at + slot);
                self.scene.data.extend_from_slice(entries);
                let end = room.at + slot + entries.len() as u32;
                self.scene.finish_write(end);
            }
        });
        if let Some(place) = self.drawing_mut(e) {
            *place = drawing;
        }
    }
    /// Appends the instances of an element without its content.
    fn write_element(&mut self, text: &mut dyn TextEngine, e: u32, spot: Spot) {
        let i = e as usize;
        let head = self.heads[i];
        if head.kind == Kind::Group {
            return;
        }
        let first = self.scene.data.len();
        let style = self.styles.get(head.style);
        let look = &style.look;
        let size = self.geometry[i].size;
        let raster = spot.raster;
        let snap = |v: f32| match raster > 0. {
            true => (v * raster).round() / raster,
            false => v,
        };
        let reacts = head.flags & (flag::PRESSED | flag::HOVER) != 0 && !self.is_disabled(e);
        let background = match () {
            () if !reacts => look.background,
            () if head.flags & flag::PRESSED != 0 && look.pressed_background != Paint::NONE => {
                look.pressed_background
            }
            () if head.flags & flag::HOVER != 0 && look.hover_background != Paint::NONE => {
                look.hover_background
            }
            () => look.background,
        };
        let (border, border_color) = match head.flags & flag::FOCUS != 0 {
            true => (look.border.max(2.), look.focus_border),
            false => (look.border, look.border_color),
        };
        let has_border = border > 0. && border_color != Paint::NONE;
        let has_shadow = look.shadow_color != Paint::NONE;
        if has_shadow || has_border || background != Paint::NONE {
            let [x, y] = spot.at.map(snap);
            let rect = [
                x,
                y,
                snap(spot.at[0] + size[0]) - x,
                snap(spot.at[1] + size[1]) - y,
            ];
            let radius = look.radius.min(rect[2] / 2.).min(rect[3] / 2.).max(0.);
            let shape = Instance {
                rect,
                shape: [radius; 4],
                ..Instance::default()
            };
            if has_shadow {
                self.scene.data.push(Instance {
                    color: look.shadow_color,
                    border: look.shadow,
                    space_kind: Instance::pack(spot.space, Shape::Shadow),
                    ..shape
                });
            }
            if has_border || background != Paint::NONE {
                self.scene.data.push(Instance {
                    color: background,
                    border_color,
                    border: if has_border { border } else { 0. },
                    space_kind: Instance::pack(spot.space, Shape::Box),
                    ..shape
                });
            }
        } else if look.changes != 0
            || look.hover_background != Paint::NONE
            || look.pressed_background != Paint::NONE
            || self.takes_focus(e)
        {
            // An element that gets its box later would need a new room, which cuts the draw list.
            self.scene.data.push(Instance::default());
        }
        if head.kind == Kind::Input {
            return self.write_input(text, e, first);
        }
        if head.kind == Kind::Video {
            let slot = (self.scene.data.len() - first) as u32;
            let [x, y] = spot.at.map(snap);
            let draw = Draw::Video {
                video: VideoId(look.video),
                rect: [
                    x,
                    y,
                    snap(spot.at[0] + size[0]) - x,
                    snap(spot.at[1] + size[1]) - y,
                ],
                space: spot.space,
            };
            self.scene.data.push(Instance::default());
            self.scene.videos.retain(|v| v.element != e);
            self.scene.videos.push(Video {
                element: e,
                slot,
                draw,
            });
            return;
        }
        if head.kind == Kind::Canvas {
            let Some(mut drawing) = self.drawing_mut(e).map(std::mem::take) else {
                return;
            };
            let Spot { space, raster, .. } = self.start_of(self.spaces_of(e)[1]);
            let scene = &mut self.scene;
            let (glyphs, data) = (&mut scene.glyphs, &mut scene.data);
            self.shaped += drawing.write(text, space, raster, first, glyphs, data);
            if let Some(place) = self.drawing_mut(e) {
                *place = drawing;
            }
            return;
        }
        let words = &self.texts[i];
        if !matches!(head.kind, Kind::Label | Kind::Button) || Words::is_empty(words) {
            return;
        }
        let layout = &style.layout;
        let room = (size[0] - layout.padding[0] - layout.padding[2]).max(0.);
        // Room for rounding in the sum of the text and its padding.
        const SLACK: f32 = 0.01;
        let limited = layout.size[0].kind != Length::FIT || layout.max[0].is_finite();
        let fit = match (layout.wrap != 0, limited) {
            (_, false) => Fit::Line,
            (true, true) => Fit::Wrap(room + SLACK),
            (false, true) => Fit::Ellipsis(room + SLACK),
        };
        let mut glyphs = std::mem::take(&mut self.scene.glyphs);
        glyphs.clear();
        self.shaped += 1;
        let (words, font) = (words.as_str(), layout.text());
        // A button without an alignment moves all lines of its text together.
        let aligned = matches!(fit, Fit::Wrap(_)) && layout.align > 1;
        let got = match aligned {
            true => {
                let share = Align::share(layout.align);
                text.aligned_glyphs(words, &font, room, share, raster, &mut glyphs)
            }
            false => text.glyphs(words, &font, fit, raster, &mut glyphs),
        };
        let mut at = [
            spot.at[0] + layout.padding[0],
            spot.at[1] + layout.padding[1],
        ];
        if !aligned && (layout.align > 1 || head.kind == Kind::Button) {
            // Zero means that the kind decides.
            let share = match layout.align {
                0 => 0.5,
                align => Align::share(align),
            };
            at[0] += ((room - got[0]) * share).max(0.);
        }
        if head.kind == Kind::Button {
            let height = size[1] - layout.padding[1] - layout.padding[3];
            at[1] += (height - got[1]) / 2.;
        }
        let [x, y] = at.map(snap);
        let color = look.color;
        self.scene.data.extend(glyphs.iter().map(|g| Instance {
            rect: [x + g.rect[0], y + g.rect[1], g.rect[2], g.rect[3]],
            shape: g.texels,
            color,
            space_kind: Instance::pack(spot.space, g.kind),
            ..Instance::default()
        }));
        self.scene.glyphs = glyphs;
    }
}

#[cfg(test)]
impl Scene {
    pub fn spaces_in_use(&self) -> usize {
        self.entries.len() - self.free.len()
    }
    pub fn videos_in_use(&self) -> usize {
        self.videos.len()
    }
}
#[cfg(test)]
impl Tree {
    /// Checks that the draw list contains the rooms of all elements in the right order.
    pub fn check_scene(&self) {
        fn collect(tree: &Tree, e: u32, all: &mut Vec<Room>) {
            if tree.has(e, flag::WRITTEN) {
                all.push(tree.rooms[e as usize]);
            }
            let mut child = tree.links[e as usize].first;
            while child != NONE {
                collect(tree, child, all);
                child = tree.links[child as usize].next;
            }
        }
        fn check(tree: &Tree, e: u32, spot: Spot) {
            if tree.is_near(e, spot) {
                let (kind, text) = (tree.heads[e as usize].kind, &tree.texts[e as usize]);
                assert!(tree.has(e, flag::WRITTEN), "{kind:?} {text:?} is missing");
                let inside = tree.inside(e, spot);
                let mut child = tree.links[e as usize].first;
                while child != NONE {
                    check(tree, child, tree.child_spot(child, inside));
                    child = tree.links[child as usize].next;
                }
            }
        }
        for root in [self.root, self.layer] {
            check(self, root, self.start_of(0));
        }
        let mut rooms = Vec::new();
        collect(self, self.root, &mut rooms);
        collect(self, self.layer, &mut rooms);
        let mut last = (0, 0);
        for room in rooms.iter().filter(|r| r.capacity > 0) {
            let segments = &self.scene.segments;
            let at = segments.iter().position(|s| s.contains(&room.at));
            let at = at.unwrap_or_else(|| panic!("{room:?} is not in {segments:?}"));
            assert!(room.at + room.capacity <= segments[at].end, "{room:?}");
            assert!(last <= (at, room.at), "{room:?} is drawn too early");
            last = (at, room.at + room.capacity);
        }
    }
}
