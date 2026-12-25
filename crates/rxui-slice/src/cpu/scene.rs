//! What the backend keeps of one window, and which pixels a frame changes.
use super::{
    CpuError,
    area::{Area, Damage},
    light::{Ink, Light},
    shape::{Image, Place, Shape, kind, space},
    stroke,
    video::{Picture, VideoPlace},
};
use crate::scene::{Draw, Frame, Instance, Kind, Space, VideoId};
use rustc_hash::FxHashMap;
use std::ops::Range;

/// Instances that share an entry for looking them up. One look reads all entries and the
/// instances of a few, so this is near the root of the largest numbers of instances.
const CHUNK: usize = 256;
/// Frames whose damage is kept. A window has at most one image more.
const HISTORY: usize = 3;

/// The area of some neighbors in the buffer, and the spaces they are in.
#[derive(Clone, Copy, Debug)]
struct Chunk {
    area: Area,
    spaces: [u32; 2],
}
/// One entry of the draw list with all that decides how it looks.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Item {
    Instances(Range<u32>),
    Video {
        id: VideoId,
        /// The version of its picture.
        version: u64,
        place: VideoPlace,
    },
}
/// Pixels that only moved: those that `area` has now were there before, `by` earlier.
#[derive(Clone, Debug)]
pub(super) struct Shift {
    pub area: Area,
    pub by: [i32; 2],
    /// Whether a space moves with it.
    spaces: Vec<bool>,
}
impl Shift {
    /// Where moved pixels are.
    pub fn target(&self) -> Area {
        self.area.and(self.area.moved(self.by))
    }
    fn has(&self, space: usize) -> bool {
        self.spaces.get(space).is_some_and(|m| *m)
    }
}

/// What the CPU backend keeps of one window.
#[derive(Clone, Debug, Default)]
pub struct CpuScene {
    /// Whether this is what the core believes. Not at the start and after an error.
    pub(super) valid: bool,
    pub(super) size: [u32; 2],
    pub(super) factor: f32,
    pub(super) background: [f32; 4],
    pub(super) instances: Vec<Instance>,
    /// The pixels that each instance can change.
    pub(super) areas: Vec<Area>,
    chunks: Vec<Chunk>,
    spaces: Vec<Space>,
    pub(super) places: Vec<Place>,
    colors: Vec<[f32; 4]>,
    pub(super) inks: Vec<Ink>,
    pub(super) items: Vec<Item>,
    /// Counts the uploads of glyphs before the last frame.
    glyphs: u64,
    /// What has to be drawn, after pixels were moved.
    pub(super) damage: Damage,
    pub(super) shift: Option<Shift>,
    /// What differs from the frame before, for the last frames. The newest one is first.
    pub(super) history: Vec<Vec<Area>>,
}

impl CpuScene {
    /// The areas in which the last frame differs from the one before it.
    pub fn damage(&self) -> &[Area] {
        self.history.first().map_or(&[], Vec::as_slice)
    }

    /// Takes the changes of a frame, and finds the pixels that differ.
    pub(super) fn update(
        &mut self,
        frame: &Frame<'_>,
        glyphs: u64,
        videos: &FxHashMap<VideoId, Picture>,
    ) -> Result<(), CpuError> {
        let is_first = !self.valid;
        if is_first {
            if frame.spaces.is_none() || frame.colors.is_none() {
                return Err(CpuError::IncompleteFrame);
            }
            *self = Self::default();
        }
        self.damage.clear();
        self.shift = None;
        let mut full = is_first
            || self.size != frame.size
            || self.factor != frame.scale_factor
            || self.background != frame.background;
        (self.size, self.factor) = (frame.size, frame.scale_factor);
        self.background = frame.background;
        if let Some(colors) = frame.colors
            && (self.colors != colors || is_first)
        {
            full = true;
            self.colors = colors.to_vec();
            self.inks = colors.iter().map(|c| Light::of_theme(*c)).collect();
        }
        let old = std::mem::take(&mut self.places);
        self.places = match frame.spaces {
            Some(spaces) => {
                self.spaces = spaces.to_vec();
                (spaces.iter())
                    .map(|s| Place::new(s, frame.scale_factor, frame.size))
                    .collect()
            }
            None if full => (self.spaces.iter())
                .map(|s| Place::new(s, frame.scale_factor, frame.size))
                .collect(),
            None => old.clone(),
        };
        let items = self.new_items(frame.draws, videos);
        let order = Order::new(&self.items, &items);
        self.items = items;
        if full || !order.is_kept {
            self.replace(frame);
            self.damage.add(Area::of_size(self.size));
        } else {
            self.change(frame, &old, &order, self.glyphs != glyphs);
        }
        self.glyphs = glyphs;
        let mut damage = self.damage.clone();
        if let Some(shift) = &self.shift {
            damage.add(shift.area);
        }
        self.history.truncate(HISTORY - 1);
        self.history.insert(0, damage.areas);
        Ok(())
    }
    /// The pixels of a video in the last frame, if it had a picture. Some can be outside of the
    /// frame, or in a part that an element clips.
    pub fn video_area(&self, video: VideoId) -> Option<Area> {
        self.items.iter().find_map(|item| match item {
            Item::Video { id, place, .. } if *id == video => Some(place.whole()),
            _ => None,
        })
    }
    fn new_items(&self, draws: &[Draw], videos: &FxHashMap<VideoId, Picture>) -> Vec<Item> {
        let item = |draw: &Draw| match draw {
            Draw::Instances(range) => (!range.is_empty()).then(|| Item::Instances(range.clone())),
            Draw::Video { video, rect, space } => {
                let picture = videos.get(video)?;
                let place = self.places.get(*space as usize)?;
                Some(Item::Video {
                    id: *video,
                    version: picture.version,
                    place: VideoPlace::new(*rect, picture.size, place)?,
                })
            }
        };
        draws.iter().filter_map(item).collect()
    }
    fn area_of(&self, instance: &Instance) -> Area {
        self.area_after(instance, [0; 2]).0
    }
    /// The pixels that an instance can change, and whether its picture only moved if its space
    /// moved by whole pixels.
    #[inline]
    fn area_after(&self, instance: &Instance, by: [i32; 2]) -> (Area, bool) {
        let Some(place) = self.places.get(space(instance)) else {
            return (Area::NONE, true);
        };
        let (area, is_exact) = match kind(instance) {
            Kind::Empty => return (Area::NONE, true),
            Kind::Box | Kind::Shadow => match Shape::new(instance, place) {
                Some(shape) => (shape.area(), by == [0; 2] || shape.moves_exactly(by)),
                None => return (Area::NONE, true),
            },
            Kind::Glyph | Kind::ColorGlyph => {
                let image = Image::new(instance, place);
                (image.area(), image.is_steady)
            }
            // Its edges are between pixels, so it is drawn again at each other place.
            kind @ (Kind::Line | Kind::Arc | Kind::Path | Kind::Series) => {
                (stroke::area(instance, kind, place), by == [0; 2])
            }
        };
        (area.and(place.clip), is_exact)
    }
    /// Takes a frame of which no pixel is known.
    fn replace(&mut self, frame: &Frame<'_>) {
        self.instances
            .resize(frame.instances as usize, Instance::default());
        for write in frame.writes {
            let data = &frame.data[write.data.start as usize..write.data.end as usize];
            self.instances[write.at as usize..][..data.len()].copy_from_slice(data);
        }
        let mut areas = std::mem::take(&mut self.areas);
        areas.clear();
        areas.extend(self.instances.iter().map(|i| self.area_of(i)));
        self.areas = areas;
        self.chunks.clear();
        self.update_chunks(0..self.instances.len());
    }
    fn update_chunks(&mut self, instances: Range<usize>) {
        let count = self.instances.len().div_ceil(CHUNK);
        let none = Chunk {
            area: Area::NONE,
            spaces: [0; 2],
        };
        self.chunks.resize(count, none);
        if instances.is_empty() {
            return;
        }
        for at in instances.start / CHUNK..=(instances.end - 1) / CHUNK {
            let range = at * CHUNK..((at + 1) * CHUNK).min(self.instances.len());
            let mut chunk = Chunk {
                area: Area::NONE,
                spaces: [u32::MAX, 0],
            };
            for (instance, area) in self.instances[range.clone()].iter().zip(&self.areas[range]) {
                if kind(instance) != Kind::Empty {
                    let space = space(instance) as u32;
                    chunk.spaces = [chunk.spaces[0].min(space), chunk.spaces[1].max(space)];
                    chunk.area = chunk.area.around(*area);
                }
            }
            self.chunks[at] = chunk;
        }
    }
    /// Takes a frame, and collects where it differs from the last one.
    fn change(&mut self, frame: &Frame<'_>, old: &[Place], order: &Order, new_glyphs: bool) {
        if frame.spaces.is_some() {
            self.shift = find_shift(old, &self.places).filter(|s| self.is_worth(s, old));
        }
        let mut shift = self.shift.take();
        let mut damage = std::mem::take(&mut self.damage);
        // What looked different at a place. If it moved, its pixels are now at another one.
        let left = |damage: &mut Damage, area: Area, moves: bool| {
            if let Some(shift) = &shift {
                let ghost = area.and(shift.area).moved(shift.by).and(shift.area);
                damage.add(ghost);
                if moves {
                    return;
                }
            }
            damage.add(area);
        };
        let moves = |instance: &Instance| shift.as_ref().is_some_and(|s| s.has(space(instance)));

        for item in &order.removed {
            match item {
                Item::Instances(range) => {
                    let range = range.start as usize..range.end as usize;
                    for (area, instance) in
                        self.areas[range.clone()].iter().zip(&self.instances[range])
                    {
                        if !area.is_empty() {
                            left(&mut damage, *area, moves(instance));
                        }
                    }
                }
                Item::Video { place, .. } => left(&mut damage, place.area, false),
            }
        }
        let count = frame.instances as usize;
        let resized = self.instances.len() != count;
        self.instances.resize(count, Instance::default());
        self.areas.resize(count, Area::NONE);
        if resized {
            // The last chunk can have lost instances.
            self.update_chunks(count.saturating_sub(1)..count);
        }
        for write in frame.writes {
            let data = &frame.data[write.data.start as usize..write.data.end as usize];
            let mut any = false;
            // Neighbors are often near each other, as the glyphs of a text.
            let (mut gone, mut come) = (Area::NONE, Area::NONE);
            let mut gone_moves = false;
            let mut numbers = Vec::new();
            for (i, new) in (write.at as usize..).zip(data) {
                let old = self.instances[i];
                let is_glyph = matches!(kind(new), Kind::Glyph | Kind::ColorGlyph);
                // The same texels can have another image after an upload.
                if old == *new && !(is_glyph && new_glyphs) {
                    continue;
                }
                any = true;
                if kind(new) == Kind::Empty && kind(&old) == Kind::Empty {
                    // Unused, or numbers for the shape before it.
                    self.instances[i] = *new;
                    numbers.push((i, old));
                    continue;
                }
                let area = self.area_of(new);
                let before = std::mem::replace(&mut self.areas[i], area);
                self.instances[i] = *new;
                let moves = moves(&old);
                if moves != gone_moves || !is_near(gone, before) {
                    left(&mut damage, gone, gone_moves);
                    (gone, gone_moves) = (Area::NONE, moves);
                }
                gone = gone.around(before);
                if !is_near(come, area) {
                    damage.add(std::mem::take(&mut come));
                }
                come = come.around(area);
            }
            if any {
                left(&mut damage, gone, gone_moves);
                damage.add(come);
                self.update_chunks(write.at as usize..write.at as usize + data.len());
            }
            self.change_numbers(&numbers, &mut damage);
        }
        if frame.spaces.is_some() {
            let changed: Vec<bool> = (0..old.len().max(self.places.len()))
                .map(|i| old.get(i) != self.places.get(i))
                .collect();
            self.change_spaces(&changed, &shift, &mut damage);
        }
        for item in &order.added {
            match item {
                Item::Instances(range) => {
                    for area in &self.areas[range.start as usize..range.end as usize] {
                        damage.add(*area);
                    }
                }
                Item::Video { place, .. } => damage.add(place.area),
            }
        }
        if let Some(moved) = &shift {
            for item in &self.items {
                if let Item::Video { place, .. } = item
                    && place.area.meets(moved.area)
                {
                    left(&mut damage, place.area, false);
                }
            }
            for area in moved.area.without(moved.target()) {
                damage.add(area);
            }
            let inside: usize = (damage.areas.iter())
                .map(|a| a.and(moved.area).pixels())
                .sum();
            if inside > moved.area.pixels() / 2 {
                damage.add(moved.area);
                shift = None;
            }
        }
        (self.damage, self.shift) = (damage, shift);
    }
    /// Finds what differs because of numbers that follow a shape. If the shape itself changed,
    /// it is in the damage already.
    fn change_numbers(&self, numbers: &[(usize, Instance)], damage: &mut Damage) {
        let mut owner = None;
        let mut last = 0;
        let mut changed = Area::NONE;
        for (i, before) in numbers {
            // Between two entries can be another shape.
            let known = owner.filter(|_| *i == last + 1);
            last = *i;
            owner = known.or_else(|| {
                (self.instances[..*i].iter()).rposition(|other| kind(other) != Kind::Empty)
            });
            let Some(at) = owner else { continue };
            let areas = match kind(&self.instances[at]) {
                Kind::Path => [self.areas[at], Area::NONE],
                Kind::Series => {
                    let place = &self.places[space(&self.instances[at])];
                    stroke::changed_series(&self.instances, at, i - at, before, place)
                        .map(|area| area.and(self.areas[at]))
                }
                _ => continue,
            };
            for area in areas {
                if !is_near(changed, area) {
                    damage.add(std::mem::take(&mut changed));
                }
                changed = changed.around(area);
            }
        }
        damage.add(changed);
    }
    /// Whether moving pixels saves more than it costs. All that stays at its place in the area
    /// has to be drawn again, and the area of an element without a clip is the whole window.
    fn is_worth(&self, shift: &Shift, old: &[Place]) -> bool {
        let mut moving = Area::NONE;
        let mut staying = Damage::default();
        for chunk in (0..self.chunks.len()).filter(|&c| self.chunks[c].area.meets(shift.area)) {
            for i in chunk * CHUNK..((chunk + 1) * CHUNK).min(self.instances.len()) {
                let (area, space) = (self.areas[i].and(shift.area), space(&self.instances[i]));
                if area.is_empty() {
                } else if shift.has(space) {
                    moving = moving.around(area);
                } else if !is_flat(&self.instances[i], &old[space], shift.area) {
                    staying.add(area);
                    staying.add(area.moved(shift.by).and(shift.area));
                }
            }
        }
        let moving = moving.around(moving.moved(shift.by)).and(shift.area);
        let uncovered = shift.area.pixels() - shift.target().pixels();
        let cost = staying.areas.iter().map(|a| a.pixels()).sum::<usize>() + uncovered;
        cost < moving.pixels()
    }
    /// Moves the areas of instances in changed spaces, and finds what does not move with them.
    fn change_spaces(&mut self, changed: &[bool], shift: &Option<Shift>, damage: &mut Damage) {
        for at in 0..self.chunks.len() {
            let Chunk { area, spaces } = self.chunks[at];
            let [first, last] = spaces.map(|s| s as usize);
            let all = first..(last + 1).min(changed.len()).max(first);
            let has_changed = changed.get(all).is_some_and(|c| c.contains(&true));
            // Something above or below what moves, which has to stay where it is.
            let is_near = shift.as_ref().is_some_and(|s| s.area.meets(area));
            if !has_changed && !is_near {
                continue;
            }
            let range = at * CHUNK..((at + 1) * CHUNK).min(self.instances.len());
            for i in range.clone() {
                let instance = self.instances[i];
                if kind(&instance) == Kind::Empty {
                    continue;
                }
                let space = space(&instance);
                let before = self.areas[i];
                let is_changed = changed.get(space).is_some_and(|c| *c);
                let by = shift.as_ref().map_or([0; 2], |s| s.by);
                let (after, is_exact) = match is_changed {
                    true => self.area_after(&instance, by),
                    false => (before, true),
                };
                self.areas[i] = after;
                let Some(shift) = shift else {
                    if is_changed {
                        damage.add(before);
                        damage.add(after);
                    }
                    continue;
                };
                let moves = shift.has(space);
                let stays_right = match moves {
                    true => is_exact,
                    false => {
                        !is_changed
                            && (!before.meets(shift.area)
                                || is_flat(&instance, &self.places[space], shift.area))
                    }
                };
                if !stays_right {
                    damage.add(before.and(shift.area).moved(shift.by).and(shift.area));
                    damage.add(after);
                    if !moves {
                        damage.add(before);
                    }
                }
            }
            if has_changed {
                self.update_chunks(range);
            }
        }
    }
    /// Gives all entries of the draw list that touch an area, from back to front.
    pub(super) fn look_up(&self, area: Area, mut found: impl FnMut(Found<'_>)) {
        for item in &self.items {
            let range = match item {
                Item::Instances(range) => range.start as usize..range.end as usize,
                Item::Video { id, place, .. } => {
                    if place.area.meets(area) {
                        found(Found::Video(*id, place));
                    }
                    continue;
                }
            };
            for at in range.start / CHUNK..range.end.div_ceil(CHUNK) {
                if !self.chunks[at].area.meets(area) {
                    continue;
                }
                let start = range.start.max(at * CHUNK);
                let areas = &self.areas[start..range.end.min((at + 1) * CHUNK)];
                for (i, own) in (start..).zip(areas) {
                    if own.meets(area) {
                        found(Found::Instance(i, *own));
                    }
                }
            }
        }
    }
}
/// An entry of the draw list, and its area.
pub(super) enum Found<'a> {
    Instance(usize, Area),
    Video(VideoId, &'a VideoPlace),
}

fn is_near(a: Area, b: Area) -> bool {
    a.around(b).pixels() <= a.pixels() + b.pixels() + 200
}
/// Whether all pixels of an area get the same from an instance.
fn is_flat(instance: &Instance, place: &Place, area: Area) -> bool {
    matches!(kind(instance), Kind::Box | Kind::Shadow)
        && place.clip.contains(area)
        && Shape::new(instance, place).is_none_or(|shape| shape.is_flat_in(area))
}
/// Finds the largest space that only moved by whole pixels, and all that move with it.
fn find_shift(old: &[Place], new: &[Place]) -> Option<Shift> {
    let moved = |old: &Place, new: &Place| -> Option<[i32; 2]> {
        let by = [0, 1].map(|i| new.offset[i] - old.offset[i]);
        let whole = by.map(f32::round);
        let is_whole = (0..2).all(|i| (by[i] - whole[i]).abs() < 1. / 16.);
        let same = old.scale == new.scale && old.opacity == new.opacity;
        (is_whole && same && whole != [0.; 2]).then_some(whole.map(|v| v as i32))
    };
    let candidate = |(old, new): (&Place, &Place)| {
        let by = moved(old, new)?;
        (old.clip == new.clip && !new.clip.is_empty()).then_some((new.clip, by))
    };
    let (area, by) = (old.iter().zip(new))
        .filter_map(candidate)
        .max_by_key(|(area, _)| area.pixels())?;
    let mut shift = Shift {
        area,
        by,
        spaces: Vec::new(),
    };
    let target = shift.target();
    if target.is_empty() {
        return None;
    }
    let follows = |(old, new): (&Place, &Place)| {
        moved(old, new) == Some(by)
            && area.contains(new.clip)
            && area.contains(old.clip)
            && old.clip.moved(by).and(target) == new.clip.and(target)
    };
    shift.spaces = old.iter().zip(new).map(follows).collect();
    Some(shift)
}

/// The difference between two draw lists.
struct Order {
    removed: Vec<Item>,
    added: Vec<Item>,
    /// Whether what is in both has the same order.
    is_kept: bool,
}
impl Order {
    fn new(old: &[Item], new: &[Item]) -> Self {
        if old == new {
            return Self {
                removed: Vec::new(),
                added: Vec::new(),
                is_kept: true,
            };
        }
        let (kept_old, removed) = split(old, new);
        let (kept_new, added) = split(new, old);
        Self {
            removed,
            added,
            is_kept: kept_old == kept_new,
        }
    }
}
/// The parts of a list that another list has too, with neighbors joined, and all others.
fn split(list: &[Item], other: &[Item]) -> (Vec<Item>, Vec<Item>) {
    let mut others: Vec<_> = (other.iter())
        .filter_map(|item| match item {
            Item::Instances(range) => Some(range.clone()),
            Item::Video { .. } => None,
        })
        .collect();
    others.sort_unstable_by_key(|r| r.start);
    let (mut kept, mut rest) = (Vec::new(), Vec::new());
    for item in list {
        let Item::Instances(range) = item else {
            match other.contains(item) {
                true => kept.push(item.clone()),
                false => rest.push(item.clone()),
            }
            continue;
        };
        let mut start = range.start;
        for part in &others {
            let both = part.start.max(start)..part.end.min(range.end);
            if both.is_empty() {
                continue;
            }
            if start < both.start {
                rest.push(Item::Instances(start..both.start));
            }
            start = both.end;
            match kept.last_mut() {
                Some(Item::Instances(last)) if last.end == both.start => last.end = both.end,
                _ => kept.push(Item::Instances(both)),
            }
        }
        if start < range.end {
            rest.push(Item::Instances(start..range.end));
        }
    }
    (kept, rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Paint, Write};

    const SIZE: [u32; 2] = [200, 200];
    fn space_at(y: f32) -> Space {
        Space {
            offset: [0., y],
            scale: 1.,
            opacity: 1.,
            clip: [20., 20., 180., 180.],
        }
    }
    fn boxed(rect: [f32; 4], space: u32) -> Instance {
        Instance {
            rect,
            color: Paint::rgba(9, 9, 9, 255),
            space_kind: Instance::pack(space, Kind::Box),
            ..Instance::default()
        }
    }
    /// A background, 100 rows that scroll, and a box above them.
    fn scene() -> (CpuScene, Vec<Space>) {
        let mut data = vec![boxed([0., 0., 200., 200.], 0)];
        data.extend((0..100).map(|i| boxed([30., i as f32 * 10., 100., 8.], 1)));
        data.push(boxed([150., 30., 20., 20.], 0));
        let everything = Space {
            clip: [0., 0., 200., 200.],
            ..space_at(0.)
        };
        let spaces = vec![everything, space_at(0.)];
        let mut scene = CpuScene::default();
        let count = data.len() as u32;
        let draws = [Draw::Instances(0..count)];
        let frame = Frame {
            writes: &[Write {
                at: 0,
                data: 0..count,
            }],
            data: &data,
            spaces: Some(&spaces),
            colors: Some(&[]),
            ..unchanged(&draws)
        };
        scene.update(&frame, 0, &FxHashMap::default()).unwrap();
        scene.valid = true;
        (scene, spaces)
    }
    fn unchanged(draws: &[Draw]) -> Frame<'_> {
        Frame {
            size: SIZE,
            scale_factor: 1.,
            background: [0., 0., 0., 1.],
            instances: 102,
            writes: &[],
            data: &[],
            spaces: None,
            colors: None,
            draws,
        }
    }
    fn next(scene: &mut CpuScene, frame: Frame<'_>) {
        scene.update(&frame, 0, &FxHashMap::default()).unwrap();
    }

    #[test]
    fn a_change_damages_the_old_and_the_new_place() {
        let (mut scene, _) = scene();
        let draws = [Draw::Instances(0..102)];
        next(&mut scene, unchanged(&draws));
        assert!(scene.damage().is_empty());
        let frame = Frame {
            writes: &[Write {
                at: 101,
                data: 0..1,
            }],
            data: &[boxed([30., 150., 20., 20.], 0)],
            ..unchanged(&draws)
        };
        next(&mut scene, frame);
        let around = |x, y| Area([x - 1, y - 1, x + 21, y + 21]);
        assert_eq!(scene.damage(), [around(150, 30), around(30, 150)]);
        // An instance can leave the draw list without a write.
        next(&mut scene, unchanged(&[Draw::Instances(0..101)]));
        assert_eq!(scene.damage(), [around(30, 150)]);
        next(&mut scene, unchanged(&draws));
        assert_eq!(scene.damage(), [around(30, 150)]);
    }
    #[test]
    fn scrolling_moves_pixels() {
        let (mut scene, mut spaces) = scene();
        spaces[1] = space_at(-10.);
        let draws = [Draw::Instances(0..102)];
        let frame = Frame {
            spaces: Some(&spaces),
            ..unchanged(&draws)
        };
        next(&mut scene, frame);
        let shift = scene.shift.as_ref().unwrap();
        assert_eq!(shift.target(), Area([20, 20, 180, 170]));
        assert_eq!(shift.by, [0, -10]);
        assert_eq!(scene.damage(), [Area([20, 20, 180, 180])]);
        // The new rows, and the box that did not move with the others.
        let pixels: usize = scene.damage.areas.iter().map(|a| a.pixels()).sum();
        assert!(pixels < 160 * 10 + 1500, "{:?}", scene.damage);
        assert!((scene.damage.areas.iter()).any(|a| a.contains(Area([150, 20, 170, 50]))));
        // A part of a pixel does not move pixels.
        spaces[1] = space_at(-10.5);
        let frame = Frame {
            spaces: Some(&spaces),
            ..unchanged(&draws)
        };
        next(&mut scene, frame);
        assert!(scene.shift.is_none());
    }
}
