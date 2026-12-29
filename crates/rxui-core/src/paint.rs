//! Writes elements into the scene. Only the backend keeps the instances.
//!
//! Each element owns a range of instances. Segments of the buffer, one after the other, give the
//! order of drawing. An element that needs more room moves to the end of the buffer, which cuts
//! its segment. When there are too many segments, or too much unused room, the whole scene is
//! written again.
use crate::{
    animation::{BACKGROUND, BORDER, TEXT},
    canvas::image_instance,
    icon::Icon,
    image::{Image, ImageFit},
    rich::simplify,
    scene::{Color, Draw, Instance, Kind as Shape, VideoId, Write},
    spaces::{Rect, Table, contains, overlap},
    style::{Align, LayoutStyle, Look},
    text::{Fit, Glyph, RichText, TextEngine},
    theme,
    tree::{Head, Kind, NONE, Room, Tree, flag},
    words::Words,
};
use rustc_hash::FxHashMap;
use std::ops::Range;

/// With more segments, one full write is cheaper than drawing them in each frame.
const MOST_SEGMENTS: usize = 24;
/// Up to this many instances of a removed element become empty. More leave the draw list.
const MOST_CLEARED: u32 = 64;

fn meets(a: Rect, b: Rect) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}
/// Where an element is written.
#[derive(Clone, Copy)]
pub(crate) struct Spot {
    pub space: u32,
    /// Left and top of the element in the space.
    pub at: [f32; 2],
    window: Rect,
    pub raster: f32,
}
impl Spot {
    /// Moves the edges of a rectangle, given as left, top, width and height, to whole pixels.
    pub fn snapped(&self, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
        if self.raster <= 0. {
            return [x, y, w, h];
        }
        let snap = |v: f32| (v * self.raster).round() / self.raster;
        [
            snap(x),
            snap(y),
            snap(x + w) - snap(x),
            snap(y + h) - snap(y),
        ]
    }
}

/// Something of an element that has an entry of its own in the draw list.
struct Cut {
    /// Number of its instance among those of the element. That of a video draws nothing, and only
    /// keeps its place in the order.
    slot: u32,
    what: CutBy,
}
enum CutBy {
    Video(Draw),
    Image {
        image: Image,
        /// Pixels of the image per unit of the space.
        texels: f32,
        space: u32,
    },
}
impl Cut {
    fn image(slot: u32, instance: &Instance, image: &Image) -> Self {
        let [.., w, h] = instance.rect;
        let [width, height] = image.size().map(|v| v as f32);
        let shares = [instance.color, instance.border_color].map(|v| f32::from_bits(v.0));
        Self {
            slot,
            what: CutBy::Image {
                image: image.clone(),
                texels: if instance.space_kind >> 24 == Shape::TexturedTriangle as u32 {
                    1.
                } else {
                    (width * shares[0] / w).max(height * shares[1] / h)
                },
                space: instance.space_kind & 0xff_ffff,
            },
        }
    }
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
    /// Where groups of elements are.
    pub table: Table,
    /// An element has another place or size, so the pointer can be over something else.
    pub moved: bool,
    pub rewrite: bool,
    /// Glyphs had no room in their texture when this was written.
    lacks_glyphs: bool,
    /// The videos and images of each element that has some.
    cuts: FxHashMap<u32, Vec<Cut>>,
    /// An input whose caret became visible or hidden, if nothing else changed there.
    pub blinking: Option<u32>,
    /// Canvases with new samples.
    pub grown: Vec<u32>,
    /// Scroll areas whose bars can differ.
    pub bars: Vec<u32>,
    pub size: [f32; 2],
    pub scale_factor: f32,
    /// The room for a mark of the tools.
    #[cfg(feature = "devtools")]
    pub mark_room: Option<Room>,
    glyphs: Vec<Glyph>,
    generation: u32,
}
impl Scene {
    /// Draws the rooms of elements that are gone no more.
    pub fn take_back(&mut self, rooms: Vec<Room>) {
        self.dead.extend(rooms);
    }
    /// Replaces the content of a room, which has no more than `content`.
    pub fn write(&mut self, room: Room, content: &[Instance]) {
        self.start_write(room.at);
        self.data.extend_from_slice(content);
        self.finish_write(room.at + room.capacity);
    }
    fn is_mostly_unused(&self) -> bool {
        self.unused > self.end / 2 + 1024
    }
    pub fn has_dead(&self) -> bool {
        !self.dead.is_empty()
    }
    pub fn forget_cuts(&mut self, is_here: impl Fn(u32) -> bool) {
        self.cuts.retain(|e, _| is_here(*e));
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
    /// Notes that an element without a life leaves its room.
    pub fn leave_room(&mut self, e: u32) {
        if self.has(e, flag::WRITTEN) {
            let room = self.rooms[e as usize];
            if room.capacity > 0 {
                self.scene.dead.push(room);
            }
            if let Some(room) = self.bars_in_scene(e) {
                self.scene.dead.push(room);
            }
            self.heads[e as usize].flags &= !flag::WRITTEN;
        }
    }
    /// The room of the scroll bars of an element that is in the scene, if it has any.
    pub fn bars_in_scene(&self, e: u32) -> Option<Room> {
        if !self.heads[e as usize].kind.scrolls() {
            return None;
        }
        let room = self.area(e)?.bars.room;
        (room.capacity > 0).then_some(room)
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
        let table = &self.scene.table;
        Spot {
            space,
            at: [0.; 2],
            window: table.window(space),
            raster: table.spaces[space as usize].scale * self.scene.scale_factor,
        }
    }
    /// Where a child is, if the content of its parent starts at `spot`.
    #[inline]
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
    /// Where the content of an element is. None if the element is not in the scene, or is
    /// written anyway.
    #[inline]
    fn content_spot(&self, e: u32) -> Option<Spot> {
        // This is `content_of`, but every binding gets here, so one walk does both.
        let (mut parent, mut space, mut at) = (e, NONE, [0.; 2]);
        while parent != NONE {
            let head = &self.heads[parent as usize];
            let shown = head.kind == Kind::Group || head.flags & flag::WRITTEN != 0;
            if !shown || head.flags & (flag::MOVED | flag::FRESH) != 0 {
                return None;
            }
            if space == NONE {
                let [group, content] = self.spaces_of(parent);
                space = if content != NONE { content } else { group };
                if space == NONE {
                    let place = self.geometry[parent as usize].place;
                    at = [at[0] + place[0], at[1] + place[1]];
                }
            }
            parent = self.links[parent as usize].parent;
        }
        let space = if space == NONE { 0 } else { space };
        Some(Spot {
            at,
            ..self.start_of(space)
        })
    }

    /// Where an element itself is, if it is in the scene and nothing around it moves.
    pub fn spot_of(&self, e: u32) -> Option<Spot> {
        let around = self.content_spot(self.links[e as usize].parent)?;
        Some(self.child_spot(e, around))
    }

    /// Brings the scene up to date.
    pub fn paint(&mut self, text: &mut dyn TextEngine) {
        self.scene.writes.clear();
        self.scene.data.clear();
        self.scene.write_end = NONE;
        self.drop_dead();
        // If much content has left, writing the changes first would be for nothing.
        self.scene.rewrite |= text.generation() != self.scene.generation
            || self.scene.is_mostly_unused()
            || self.scene.lacks_glyphs;
        self.paint_until_stable(text);
        if std::mem::take(&mut self.scene.table.clips_changed) {
            self.update_rounds();
        }
        self.scene.lacks_glyphs |= text.take_missing();
        self.scene.moved = false;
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
        self.paint_bars();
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
            self.scene.lacks_glyphs = false;
            text.take_missing();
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
        #[cfg(feature = "devtools")]
        {
            self.scene.mark_room = None;
        }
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
        if self.scene.table.is_stale {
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
        // Often many neighbours moved, and what is around them stays where it is. Most of those in
        // a long list are not in the window before and after.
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
                if flags & flag::WRITTEN == 0 && !self.is_near(e, spot) {
                    self.heads[e as usize].flags &= !(flag::PAINT | flag::MOVED);
                    continue;
                }
                self.write_moved(text, e, spot);
            } else {
                self.heads[e as usize].flags &= !flag::PAINT;
                // It can have left the window in this frame, and its room is no longer its own.
                if flags & flag::WRITTEN != 0 {
                    self.write_again(text, e, spot);
                    if self.heads[e as usize].kind.scrolls() {
                        // They have the border of the focus.
                        self.queue_bars(e);
                    }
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

    /// The draw list: all segments, cut where a video or an image is.
    pub fn draws(&mut self, out: &mut Vec<Draw>) {
        out.clear();
        if self.scene.cuts.is_empty() {
            let segments = self.scene.segments.iter().filter(|s| !s.is_empty());
            out.extend(segments.map(|s| Draw::Instances(s.clone())));
        } else {
            self.cut_draws(out);
        }
    }
    #[inline(never)]
    fn cut_draws(&mut self, out: &mut Vec<Draw>) {
        let heads = &self.heads;
        self.scene.cuts.retain(|e, _| {
            let head = &heads[*e as usize];
            matches!(head.kind, Kind::Video | Kind::Image | Kind::Canvas)
                && head.flags & flag::WRITTEN != 0
        });
        let scene = &self.scene;
        let mut cuts: Vec<(u32, &Cut)> = Vec::with_capacity(scene.cuts.len());
        for (e, own) in &scene.cuts {
            let at = self.rooms[*e as usize].at;
            cuts.extend(own.iter().map(|cut| (at + cut.slot, cut)));
        }
        cuts.sort_unstable_by_key(|(at, _)| *at);
        for segment in &scene.segments {
            let mut start = segment.start;
            let first = cuts.partition_point(|(at, _)| *at < segment.start);
            for (at, cut) in cuts[first..].iter().take_while(|c| c.0 < segment.end) {
                if start < *at {
                    out.push(Draw::Instances(start..*at));
                }
                let draw = match &cut.what {
                    CutBy::Video(draw) => draw.clone(),
                    CutBy::Image {
                        image,
                        texels,
                        space,
                    } => {
                        let scale = scene.table.spaces[*space as usize].scale * scene.scale_factor;
                        let levels = image.levels_for(texels / scale);
                        if let Some(Draw::Image {
                            image: last,
                            instances,
                            levels: old,
                        }) = out.last_mut()
                            && instances.end == *at
                            && last == image
                            && *old == levels
                        {
                            instances.end += 1;
                            start = at + 1;
                            continue;
                        }
                        Draw::Image {
                            image: image.clone(),
                            instances: *at..*at + 1,
                            levels,
                        }
                    }
                };
                out.push(draw);
                start = at + 1;
            }
            out.push(Draw::Instances(start..segment.end));
        }
        out.retain(|d| !matches!(d, Draw::Instances(range) if range.is_empty()));
    }
    /// Whether an element, or something inside it, can be in the window.
    #[inline]
    fn is_near(&self, e: u32, spot: Spot) -> bool {
        let mut more = 0.;
        if self.heads[e as usize].kind == Kind::Group || self.has(e, flag::OVERFLOW) {
            more = self.outside(e);
            if more == f32::INFINITY {
                return true;
            }
        }
        let size = self.geometry[e as usize].size;
        // A shadow ends after three standard deviations, each half of its blur.
        let look = &self.style(e).look;
        if look.shadow_color != Color::NONE {
            let [x, y] = look.shadow_offset;
            let shadow = (look.shadow * 1.5 + look.shadow_spread).max(0.) + x.abs().max(y.abs());
            more = more.max(shadow);
        }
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
        if self.heads[e as usize].kind.scrolls() {
            self.write_bars(e, spot);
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
                if self.heads[e as usize].kind.scrolls() {
                    self.write_bars_again(e, spot);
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
        let owner = self.scene.table.owner(space);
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
        if matches!(self.spaces_of(e), [group, content] if group == space && content != NONE) {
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
                        let by = self.outside(child);
                        let all = [x - by, y - by, x + size[0] + by, y + size[1] + by];
                        let known = contains(same, all);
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
        if let Some(room) = self.bars_in_scene(e) {
            return Some(room.at + room.capacity);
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
        // Most elements are texts without a box, and a frame can have thousands of them.
        if head.kind == Kind::Label
            && self.styles.get(head.style).look.changes & !Look::TEXT_COLOR == Look::BARE
            && head.flags & flag::FOCUS == 0
            && !self.has_colors_in_motion()
            && !self.texts[i].is_rich()
        {
            if !Words::is_empty(&self.texts[i]) {
                self.write_words::<true>(text, e, head, self.geometry[i].size, spot);
            }
            return;
        }
        self.write_any(text, e, spot);
    }
    #[inline(never)]
    fn write_any(&mut self, text: &mut dyn TextEngine, e: u32, spot: Spot) {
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
        let snap = snap_to(raster);
        let reacts = head.flags & (flag::PRESSED | flag::HOVER) != 0 && !self.is_disabled(e);
        let background = match () {
            () if !reacts => self.shown_color(e, BACKGROUND, look.background),
            () if head.flags & flag::PRESSED != 0 && look.pressed_background != Color::NONE => {
                look.pressed_background
            }
            () if head.flags & flag::HOVER != 0 && look.hover_background != Color::NONE => {
                look.hover_background
            }
            () => self.shown_color(e, BACKGROUND, look.background),
        };
        let background = match background {
            theme::ACCENT if self.looks_disabled(e) => theme::DISABLED_ACCENT,
            // A mark on an accent, such as the knob of a switch.
            theme::ACCENT_TEXT if self.looks_disabled(e) => theme::DISABLED_ACCENT_TEXT,
            background => background,
        };
        let has_focus = head.flags & flag::FOCUS != 0
            && !self.has_links(e)
            && !(head.kind.scrolls() && self.has_ring_above(e));
        let border_color = self.shown_color(e, BORDER, look.border_color);
        let has_box = background != Color::NONE
            || look.changes & (Look::DOWN | Look::RIGHT) != 0
            || look.borders[0] > 0.
            || look.shadow_color != Color::NONE
            || has_focus
            || look.changes & Look::SIDES != 0;
        if has_box
            && push_box(
                &mut self.scene.data,
                look,
                spot,
                size,
                background,
                border_color,
                has_focus,
            )
        {
        } else if look.changes & !(Look::BARE | Look::TEXT_COLOR) != 0
            || look.hover_background != Color::NONE
            || look.pressed_background != Color::NONE
            || self.gets_focus_border(e)
        {
            // An element that gets its box later would need a new room, which cuts the draw list.
            self.scene.data.push(Instance::default());
        }
        if head.kind == Kind::Input {
            let layout = &style.layout;
            if layout.icons != [0; 2] {
                let left = spot.at[0] + layout.padding[0];
                let right = spot.at[0] + size[0] - layout.padding[2] - layout.icon_size;
                let y = snap(spot.at[1] + (size[1] - layout.icon_size) / 2.);
                if right >= left && layout.icon_size <= size[1] {
                    let color = self.shown_color(e, TEXT, look.color);
                    push_icons(
                        &mut self.scene.data,
                        text,
                        spot,
                        layout,
                        [left, right],
                        y,
                        color,
                    );
                }
            }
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
            let what = CutBy::Video(draw);
            self.scene.cuts.insert(e, vec![Cut { slot, what }]);
            return;
        }
        if head.kind == Kind::Image {
            return self.write_image(e, spot, first);
        }
        if head.kind == Kind::Canvas {
            let Some(mut drawing) = self.drawing_mut(e).map(std::mem::take) else {
                return;
            };
            let Spot { space, raster, .. } = self.start_of(self.spaces_of(e)[1]);
            let scene = &mut self.scene;
            let (glyphs, data) = (&mut scene.glyphs, &mut scene.data);
            self.shaped +=
                drawing.write(text, (space, &mut scene.table), raster, first, glyphs, data);
            let images = drawing.images();
            let cuts: Vec<_> = images
                // Only the emitted instance has the final canvas or clip space.
                .map(|(slot, image)| Cut::image(slot, &data[first + slot as usize], image))
                .collect();
            if !cuts.is_empty() {
                self.scene.cuts.insert(e, cuts);
            } else if !self.scene.cuts.is_empty() {
                self.scene.cuts.remove(&e);
            }
            if let Some(place) = self.drawing_mut(e) {
                *place = drawing;
            }
            return;
        }
        if !matches!(head.kind, Kind::Label | Kind::Button) {
            return;
        }
        let words = &self.texts[i];
        let is_plain = style.layout.icons == [0; 2]
            && look.changes & Look::TEXT_SHADOW == 0
            && style.layout.cut().is_none()
            && !words.is_rich();
        if !is_plain {
            self.write_decorated(text, e, spot);
        } else if !Words::is_empty(words) {
            self.write_words::<true>(text, e, head, size, spot);
        }
    }
    /// Appends the image of an element, inside of its border and padding.
    fn write_image(&mut self, e: u32, spot: Spot, first: usize) {
        let slot = (self.scene.data.len() - first) as u32;
        let Some(image) = self.texts[e as usize].image() else {
            // One can come later, and then has its room.
            self.scene.data.push(Instance::default());
            self.scene.cuts.remove(&e);
            return;
        };
        let style = self.style(e);
        let look = &style.look;
        let inset: [f32; 4] = std::array::from_fn(|i| style.layout.padding[i] + look.borders[i]);
        let size = self.geometry[e as usize].size;
        let room = [0, 1].map(|a| (size[a] - inset[a] - inset[a + 2]).max(0.));
        let ([x, y, w, h], shares) = ImageFit::of_code(look.video).place(image.size(), room);
        let [left, top] = [0, 1].map(|a| spot.at[a] + inset[a]);
        let rect = spot.snapped([left + x, top + y, w, h]);
        let least = inset.into_iter().fold(f32::MAX, f32::min);
        let radii = look.radii.map(|r| (r - least).max(0.));
        let instance = image_instance(rect, radii, shares, spot.space);
        let cut = Cut::image(slot, &instance, image);
        self.scene.data.push(instance);
        self.scene.cuts.insert(e, vec![cut]);
    }
    /// The text of an element with icons, several styles or a shadow.
    #[cold]
    #[inline(never)]
    fn write_decorated(&mut self, text: &mut dyn TextEngine, e: u32, spot: Spot) {
        if self.has_links(e) {
            // Room for the mark of the link that has the focus.
            self.scene.data.push(Instance::default());
        }
        let i = e as usize;
        self.write_words::<false>(text, e, self.heads[i], self.geometry[i].size, spot);
    }
    /// Appends the text of an element. A plain one skips all code for others, because a frame can
    /// have thousands of them.
    #[inline(always)]
    fn write_words<const PLAIN: bool>(
        &mut self,
        text: &mut dyn TextEngine,
        e: u32,
        head: Head,
        size: [f32; 2],
        spot: Spot,
    ) {
        let style = self.styles.get(head.style);
        let (look, layout) = (&style.look, &style.layout);
        let words = &self.texts[e as usize];
        let has_icons = !PLAIN && layout.icons != [0; 2];
        if !PLAIN && Words::is_empty(words) && !has_icons {
            return;
        }
        let raster = spot.raster;
        let snap = snap_to(raster);
        let icons = match has_icons {
            true => layout.icon_room(!Words::is_empty(words)),
            false => [0.; 2],
        };
        let (room, fit, aligned) = Self::text_fit(layout, size[0] - icons[0] - icons[1]);
        let text_shadow = (!PLAIN && look.changes & Look::TEXT_SHADOW != 0).then_some((
            look.shadow_color,
            look.shadow_offset,
            [look.shadow, look.shadow_spread],
        ));
        let letters = self.scene.data.len();
        let mut glyphs = std::mem::take(&mut self.scene.glyphs);
        glyphs.clear();
        self.shaped += 1;
        let words = words.as_str();
        let (spans, font, own_color) = match PLAIN {
            true => (&[][..], layout.text(), Color::NONE),
            false => simplify(words, self.texts[e as usize].spans(), layout.text()),
        };
        let mut parts = Vec::new();
        // A button without an alignment moves all lines of its text together.
        let mut got = match aligned {
            _ if !PLAIN && words.is_empty() => [0.; 2],
            _ if !PLAIN && (!spans.is_empty() || matches!(fit, Fit::Lines { .. })) => {
                let rich = RichText {
                    text: words,
                    spans,
                    style: font,
                    fit,
                    share: aligned.then(|| Align::share(layout.align)),
                };
                let size = text.rich_glyphs(&rich, raster, &mut glyphs, &mut parts);
                if spans.is_empty() {
                    parts.clear();
                }
                size
            }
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
        // How much higher than the first line an icon is.
        let mut higher = 0.;
        if has_icons {
            higher = layout.icon_size - got[1].min(font.line_height);
            got[1] += higher.max(0.);
        }
        if head.kind == Kind::Button {
            let height = size[1] - layout.padding[1] - layout.padding[3];
            at[1] += (height - got[1]) / 2.;
        }
        let color = match self.text_color(e, look) {
            theme::ACCENT_TEXT if self.looks_disabled(e) => theme::DISABLED_ACCENT_TEXT,
            color => color,
        };
        if has_icons {
            if aligned {
                got[0] = room;
            }
            let lefts = [
                at[0],
                at[0] + icons[0] + got[0] + icons[1] - layout.icon_size,
            ];
            let y = snap(at[1] + (-higher).max(0.) / 2.);
            push_icons(&mut self.scene.data, text, spot, layout, lefts, y, color);
            at = [at[0] + icons[0], at[1] + higher.max(0.) / 2.];
        }
        let [x, y] = at.map(snap);
        let bars = match self.selected.is_empty() || head.kind != Kind::Label {
            true => 0..0,
            false => {
                // The places of the letters contain the alignment.
                let left = snap(spot.at[0] + layout.padding[0]);
                let first = self.scene.data.len();
                let mut data = std::mem::take(&mut self.scene.data);
                self.write_selected(text, e, [left, y], spot.space, &mut data);
                self.scene.data = data;
                first..self.scene.data.len()
            }
        };
        let color = match own_color {
            Color::NONE => color,
            own => own,
        };
        if !PLAIN && !parts.is_empty() {
            self.write_rich(e, &glyphs, &parts, spot, [x, y]);
        } else {
            self.scene.data.extend(glyphs.iter().map(|g| Instance {
                rect: [x + g.rect[0], y + g.rect[1], g.rect[2], g.rect[3]],
                shape: g.texels,
                color,
                space_kind: Instance::pack(spot.space, g.kind),
                ..Instance::default()
            }));
        }
        if !bars.is_empty() {
            let (before, letters) = self.scene.data.split_at_mut(bars.end);
            color_selected(letters, &before[bars.start..]);
        }
        self.scene.glyphs = glyphs;
        if let Some((color, offset, size)) = text_shadow {
            self.add_text_shadow(text, letters, spot, color, offset.map(snap), size);
        }
    }
    /// Puts the shadows of all letters, icons and lines below them. They start at `first`.
    #[cold]
    fn add_text_shadow(
        &mut self,
        text: &mut dyn TextEngine,
        first: usize,
        spot: Spot,
        color: Color,
        [x, y]: [f32; 2],
        [blur, spread]: [f32; 2],
    ) {
        let mut shadows = Vec::new();
        for letter in &self.scene.data[first..] {
            let kind = letter.space_kind >> 24;
            let [left, top, width, height] = letter.rect;
            if kind == Shape::Box as u32 && letter.color != Color::NONE {
                shadows.push(Instance {
                    rect: [
                        left + x - spread,
                        top + y - spread,
                        width + spread * 2.,
                        height + spread * 2.,
                    ],
                    shape: [spread.max(0.); 4],
                    color,
                    border: blur / 2.,
                    space_kind: Instance::pack(spot.space, Shape::Shadow),
                    ..Instance::default()
                });
            }
            let glyph = Glyph {
                rect: letter.rect,
                texels: letter.shape,
                kind: match kind {
                    kind if kind == Shape::Glyph as u32 => Shape::Glyph,
                    kind if kind == Shape::ColorGlyph as u32 => Shape::ColorGlyph,
                    _ => continue,
                },
            };
            if let Some(shadow) = text.shadow(&glyph, blur, spread) {
                let [left, top, width, height] = shadow.rect;
                shadows.push(Instance {
                    rect: [left + x, top + y, width, height],
                    shape: shadow.texels,
                    color,
                    space_kind: Instance::pack(spot.space, shadow.kind),
                    ..Instance::default()
                });
            }
        }
        self.scene.data.splice(first..first, shadows);
    }
}
fn push_icons(
    data: &mut Vec<Instance>,
    text: &mut dyn TextEngine,
    spot: Spot,
    layout: &LayoutStyle,
    lefts: [f32; 2],
    y: f32,
    color: Color,
) {
    let raster = spot.raster;
    let snap = snap_to(raster);
    for (code, left) in layout.icons.into_iter().zip(lefts) {
        let icon = Icon::from_code(code);
        if let Some(g) = icon.and_then(|icon| text.icon(icon, layout.icon_size, raster)) {
            data.push(Instance {
                rect: [snap(left) + g.rect[0], y + g.rect[1], g.rect[2], g.rect[3]],
                shape: g.texels,
                color,
                space_kind: Instance::pack(spot.space, g.kind),
                ..Instance::default()
            });
        }
    }
}
/// Appends the shadow, the fill and the border of an element. Returns whether it has any.
#[inline(never)]
fn push_box(
    data: &mut Vec<Instance>,
    look: &Look,
    spot: Spot,
    size: [f32; 2],
    background: Color,
    border_color: Color,
    has_focus: bool,
) -> bool {
    let snap = snap_to(spot.raster);
    let gradient = match look.changes & (Look::DOWN | Look::RIGHT) {
        direction if direction != 0 && background == look.background => direction,
        _ => 0,
    };
    let (border, border_color) = match has_focus {
        true => (look.borders[0].max(2.), look.focus_border),
        false if look.changes & Look::SIDES != 0 => (0., border_color),
        false => (look.borders[0], border_color),
    };
    let has_border = border > 0. && border_color != Color::NONE;
    let has_sides = look.changes & Look::SIDES != 0 && !has_border;
    let has_shadow = look.shadow_color != Color::NONE && look.changes & Look::TEXT_SHADOW == 0;
    if !(has_shadow || has_sides || has_border || background != Color::NONE || gradient != 0) {
        return false;
    }
    let [x, y] = spot.at.map(snap);
    let rect = [
        x,
        y,
        snap(spot.at[0] + size[0]) - x,
        snap(spot.at[1] + size[1]) - y,
    ];
    let most = (rect[2] / 2.).min(rect[3] / 2.);
    let shape = Instance {
        rect,
        shape: look.radii.map(|r| r.min(most).max(0.)),
        ..Instance::default()
    };
    if has_shadow {
        let by = look.shadow_spread;
        let [left, top] = [0, 1].map(|a| rect[a] + look.shadow_offset[a] - by);
        let [width, height] = [2, 3].map(|a| (rect[a] + by * 2.).max(0.));
        data.push(Instance {
            rect: [left, top, width, height],
            // Square corners stay square.
            shape: shape
                .shape
                .map(|r| if r > 0. { (r + by).max(0.) } else { 0. }),
            color: look.shadow_color,
            border: look.shadow / 2.,
            space_kind: Instance::pack(spot.space, Shape::Shadow),
            ..Instance::default()
        });
    }
    if gradient != 0 {
        data.push(Instance {
            color: background,
            border_color: look.background_end,
            border: crate::Gradient::code(gradient),
            space_kind: Instance::pack(spot.space, Shape::Gradient),
            ..shape
        });
    }
    let background = if gradient != 0 {
        Color::NONE
    } else {
        background
    };
    if has_border || background != Color::NONE {
        data.push(Instance {
            color: background,
            border_color,
            border: if has_border { border } else { 0. },
            space_kind: Instance::pack(spot.space, Shape::Box),
            ..shape
        });
    }
    if has_sides {
        push_sides(data, look, &shape, spot, snap);
    }
    true
}
/// Gives the letters above the marks of a selection the color for selected text.
pub(crate) fn color_selected(letters: &mut [Instance], marks: &[Instance]) {
    if marks.is_empty() {
        return;
    }
    let glyphs = letters.iter_mut();
    for glyph in glyphs.filter(|g| g.space_kind >> 24 == Shape::Glyph as u32) {
        let [x, y] = [0, 1].map(|a| glyph.rect[a] + glyph.rect[a + 2] / 2.);
        let is_over = |mark: &Instance| {
            let [left, top, width, height] = mark.rect;
            x >= left && x < left + width && y >= top && y < top + height
        };
        if marks.iter().any(is_over) {
            glyph.color = theme::SELECTION_TEXT;
        }
    }
}
/// Puts a place on a whole pixel.
fn snap_to(raster: f32) -> impl Fn(f32) -> f32 + Copy {
    move |v| match raster > 0. {
        true => (v * raster).round() / raster,
        false => v,
    }
}
/// Adds a thin box for each side with a border. It ends where a round corner starts.
#[cold]
fn push_sides(
    data: &mut Vec<Instance>,
    look: &Look,
    shape: &Instance,
    spot: Spot,
    snap: impl Fn(f32) -> f32,
) {
    let [x, y, width, height] = shape.rect;
    let [left, top, right, bottom] = look.borders.map(|b| snap(b).max(0.));
    for (side, wide) in [left, top, right, bottom].into_iter().enumerate() {
        if wide <= 0. {
            continue;
        }
        let [mut start, mut end] = Look::ends(side).map(|corner| shape.shape[corner]);
        let is_upright = side % 2 == 0;
        if is_upright {
            // A corner belongs to the other side, so a border that is half transparent is even.
            (start, end) = (start.max(top), end.max(bottom));
        }
        let rect = match side {
            0 => [x, y + start, wide, height - start - end],
            1 => [x + start, y, width - start - end, wide],
            2 => [x + width - wide, y + start, wide, height - start - end],
            _ => [x + start, y + height - wide, width - start - end, wide],
        };
        data.push(Instance {
            rect,
            color: look.border_color,
            space_kind: Instance::pack(spot.space, Shape::Box),
            ..Instance::default()
        });
    }
}

#[cfg(test)]
impl Scene {
    pub fn spaces_in_use(&self) -> usize {
        self.table.in_use()
    }
    pub fn cuts_in_use(&self) -> usize {
        self.cuts.len()
    }
}
#[cfg(test)]
impl Tree {
    /// Checks that the draw list contains the rooms of all elements in the right order.
    pub fn check_scene(&self) {
        self.check_spaces();
        fn collect(tree: &Tree, e: u32, all: &mut Vec<Room>) {
            if tree.has(e, flag::WRITTEN) {
                all.push(tree.rooms[e as usize]);
            }
            let mut child = tree.links[e as usize].first;
            while child != NONE {
                collect(tree, child, all);
                child = tree.links[child as usize].next;
            }
            if tree.has(e, flag::WRITTEN) {
                all.extend(tree.bars_in_scene(e));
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
        /// Left, top, right and bottom of what an element and its content can cover, from its place
        /// on. None if a space moves some of it.
        fn check_outside(tree: &Tree, e: u32) -> Option<Rect> {
            let head = &tree.heads[e as usize];
            let mut all = match head.kind {
                Kind::Group => [f32::INFINITY, f32::INFINITY, 0., 0.],
                _ => {
                    let [w, h] = tree.geometry[e as usize].size;
                    [0., 0., w, h]
                }
            };
            let mut is_known = tree.style(e).look.grouped == 0;
            let mut child = tree.links[e as usize].first;
            while child != NONE {
                match check_outside(tree, child) {
                    Some(own) => {
                        let own = crate::spaces::moved(own, tree.geometry[child as usize].place);
                        all = [
                            all[0].min(own[0]),
                            all[1].min(own[1]),
                            all[2].max(own[2]),
                            all[3].max(own[3]),
                        ];
                    }
                    None => is_known = false,
                }
                child = tree.links[child as usize].next;
            }
            let [w, h] = tree.geometry[e as usize].size;
            if tree.style(e).look.clip != 0 || head.kind.has_space() {
                return (tree.style(e).look.grouped == 0).then_some([0., 0., w, h]);
            }
            // Rounding in sums of sizes does not count. Nothing outside of the window is visible.
            let by = tree.outside(e) + 0.02;
            let is_free = by == f32::INFINITY || e == tree.root || e == tree.layer;
            let is_right = is_free || contains([-by, -by, w + by, h + by], all);
            let text = &tree.texts[e as usize];
            assert!(
                is_right,
                "{:?} {text:?}: {all:?} in {w}x{h}, {by}",
                head.kind
            );
            is_known.then_some(all)
        }
        for root in [self.root, self.layer] {
            check(self, root, self.start_of(0));
            check_outside(self, root);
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
