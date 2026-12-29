//! What the backend keeps of one window, and which pixels a frame changes.
use super::{
    CpuError,
    area::{Area, Damage},
    image::{Copies, Shown},
    light::{Ink, Light},
    shape::{Image, Place, Plain, Shape, kind, space},
    stroke,
    video::{Picture, VideoPlace},
};
use crate::{
    scene::{Draw, Frame, Instance, Kind, RoundClip, Rounds, Space, VideoId},
    spaces::moved,
    valid::tables_are_complete,
};
use rustc_hash::FxHashMap;
use std::ops::Range;

/// Instances that share an entry for looking them up. One look reads all entries and the
/// instances of a few, so this is near the root of the largest numbers of instances.
const CHUNK: usize = 64;
/// Frames whose damage is kept. A window has at most one image more.
const HISTORY: usize = 3;

/// One entry of the draw list with all that decides how it looks.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Item {
    Instances(Range<u32>),
    Video {
        id: VideoId,
        /// The version of its picture.
        version: u64,
        place: VideoPlace,
        space: u32,
    },
}
/// Pixels that only moved: those that `area` has now were there before, `by` earlier.
#[derive(Clone, Debug)]
pub(super) struct Shift {
    pub area: Area,
    pub by: [i32; 2],
}
impl Shift {
    /// Where moved pixels are.
    pub fn target(&self) -> Area {
        self.area.and(self.area.moved(self.by))
    }
}

/// The round corners of the last frame.
enum OldRounds {
    /// They are those of this frame.
    Same,
    Other(Option<Rounds>),
}

/// Bits of [`CpuScene::marks`].
mod mark {
    /// The space has another place.
    pub const CHANGED: u8 = 1;
    /// It moves with [`super::Shift`].
    pub const MOVES: u8 = 1 << 1;
}
/// No chunk.
const NOWHERE: [u32; 2] = [u32::MAX, 0];
/// No space and no chunk.
const NO_HOME: (usize, usize) = (usize::MAX, 0);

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
    /// The area of each [`CHUNK`] of instances.
    chunks: Vec<Area>,
    pub(super) places: Vec<Place>,
    /// The round corners that cut what is in the spaces, if there are any.
    pub(super) rounds: Option<Rounds>,
    /// For each space, the first and the last chunk that can have an instance in it.
    homes: Vec<[u32; 2]>,
    /// What this frame does to each space, see [`mark`].
    marks: Vec<u8>,
    /// The spaces that this frame changes, with their old places, in order.
    old: Vec<(u32, Place)>,
    colors: Vec<[f32; 4]>,
    pub(super) inks: Vec<Ink>,
    pub(super) items: Vec<Item>,
    /// In the order of their instances.
    images: Vec<Shown>,
    pub(super) copies: Copies,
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
            if !tables_are_complete(frame) {
                return Err(CpuError::IncompleteFrame);
            }
            *self = Self::default();
        }
        self.damage.clear();
        self.shift = None;
        let mut full = is_first
            || self.size != frame.size
            || self.factor != frame.scale_factor
            || self.background != frame.background
            || self.places.len() > frame.spaces.len();
        (self.size, self.factor) = (frame.size, frame.scale_factor);
        self.background = frame.background;
        if let Some(colors) = frame.colors
            && (self.colors != colors || is_first)
        {
            full = true;
            self.colors = colors.to_vec();
            self.inks = colors.iter().map(|c| Light::of_theme(*c)).collect();
        }
        self.take_spaces(frame, full);
        let old_rounds = self.take_rounds(frame);
        let items = self.new_items(frame.draws, videos);
        let images = self.take_images(frame.draws);
        let order = Order::new(&self.items, &items);
        self.items = items;
        if full || !order.is_kept {
            self.replace(frame);
            self.damage.add(Area::of_size(self.size));
        } else {
            self.change(frame, &order, &images, self.glyphs != glyphs, &old_rounds);
        }
        self.glyphs = glyphs;
        (self.copies).follow(&self.images, &self.instances, &self.places, self.size);
        let mut damage = self.damage.clone();
        if let Some(shift) = &self.shift {
            damage.add(shift.area);
        }
        self.history.truncate(HISTORY - 1);
        self.history.insert(0, damage.areas);
        Ok(())
    }
    /// Computes the places of the changed spaces, or of all.
    fn take_spaces(&mut self, frame: &Frame<'_>, all: bool) {
        for (space, _) in self.old.drain(..) {
            self.marks[space as usize] = 0;
        }
        let count = frame.spaces.len();
        self.marks.resize(count, 0);
        self.homes.resize(count, NOWHERE);
        let place = |space: &Space| Place::new(space, frame.scale_factor, frame.size);
        if all {
            self.places.clear();
            self.places.extend(frame.spaces.iter().map(place));
            return;
        }
        // Nothing was in a space that is new, so any place is right as the old one.
        let first_new = self.places.len();
        self.places
            .extend(frame.spaces.iter().skip(first_new).map(place));
        self.places.truncate(count);
        for space in frame.changed_spaces.iter().flat_map(Range::clone) {
            let new = place(&frame.spaces[space as usize]);
            let old = std::mem::replace(&mut self.places[space as usize], new);
            if old != new {
                self.old.push((space, old));
                self.marks[space as usize] = mark::CHANGED;
            }
        }
    }
    /// Takes the round corners. Gives those of the last frame if they differ.
    fn take_rounds(&mut self, frame: &Frame<'_>) -> OldRounds {
        let version = |rounds: Option<&Rounds>| rounds.map_or(0, Rounds::version);
        if version(self.rounds.as_ref()) == version(frame.rounds) {
            return OldRounds::Same;
        }
        OldRounds::Other(std::mem::replace(&mut self.rounds, frame.rounds.cloned()))
    }
    /// The corners in which something can differ because of the round clips, and whether the
    /// corner itself is as before.
    fn changed_corners(&self, old: &OldRounds, shift: &Option<Shift>) -> Vec<(Area, bool)> {
        let mut found: Vec<(RoundClip, bool)> = Vec::new();
        let mut add = |clip: &RoundClip, stays: bool| {
            if !found.contains(&(*clip, stays)) {
                found.push((*clip, stays));
            }
        };
        let old = match old {
            OldRounds::Same if shift.is_none() => return Vec::new(),
            OldRounds::Same => self.rounds.as_ref(),
            OldRounds::Other(old) => old.as_ref(),
        };
        if old.is_none() && self.rounds.is_none() {
            return Vec::new();
        }
        fn of(rounds: Option<&Rounds>, space: usize) -> &[RoundClip] {
            rounds.map_or(&[], |r| r.of(space))
        }
        let mut last: (&[_], &[_]) = (&[], &[]);
        for space in 0..self.places.len() {
            let both = (of(old, space), of(self.rounds.as_ref(), space));
            let moves = self.moves(space);
            if both == last && !moves {
                continue;
            }
            let (before, after) = both;
            if before.len() != after.len() {
                before.iter().chain(after).for_each(|clip| add(clip, false));
            } else {
                for (a, b) in before.iter().zip(after) {
                    let by = shift.as_ref().map_or([0; 2], |s| s.by).map(|v| v as f32);
                    let at = moved(a.rect, by);
                    if a.is_path() || b.is_path() {
                        // The contours can change while their bounds and point counts stay fixed.
                        add(a, false);
                        add(b, false);
                    } else if a == b {
                        add(a, true);
                    } else if !(moves && at == b.rect && a.radii == b.radii) {
                        add(a, false);
                        add(b, false);
                    }
                }
            }
            last = both;
        }
        let window = Area::of_size(self.size);
        let corners = |(clip, stays): &(RoundClip, bool)| {
            let stays = *stays;
            clip.corners().map(|c| (Area::new(c).and(window), stays))
        };
        found
            .iter()
            .flat_map(corners)
            .filter(|(a, _)| !a.is_empty())
            .collect()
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
        let mut items: Vec<Item> = Vec::with_capacity(draws.len());
        let add = |items: &mut Vec<Item>, range: Range<u32>| match items.last_mut() {
            // An image is one of the instances here.
            Some(Item::Instances(last)) if last.end == range.start => last.end = range.end,
            _ if range.is_empty() => {}
            _ => items.push(Item::Instances(range)),
        };
        for draw in draws {
            match draw {
                Draw::Instances(range) => add(&mut items, range.clone()),
                Draw::Image {
                    instances: range, ..
                } => add(&mut items, range.clone()),
                Draw::Video { video, rect, space } => {
                    let item = || {
                        let picture = videos.get(video)?;
                        let place = self.places.get(*space as usize)?;
                        Some(Item::Video {
                            id: *video,
                            version: picture.version,
                            place: VideoPlace::new(*rect, picture.size, place)?,
                            space: *space,
                        })
                    };
                    items.extend(item());
                }
            }
        }
        items
    }
    /// Takes the images of a frame. Returns the instances that show another one than before.
    fn take_images(&mut self, draws: &[Draw]) -> Vec<u32> {
        let mut images = Vec::new();
        for draw in draws {
            if let Draw::Image {
                image,
                instances,
                levels,
            } = draw
            {
                images.extend(instances.clone().map(|at| Shown {
                    at,
                    image: image.clone(),
                    levels: levels.clone(),
                }));
            }
        }
        images.sort_unstable_by_key(|shown| shown.at);
        if images == self.images {
            return Vec::new();
        }
        let old = std::mem::replace(&mut self.images, images);
        let is_new = |shown: &&Shown| {
            let before = old.binary_search_by_key(&shown.at, |old| old.at);
            before.is_ok_and(|at| old[at] != **shown)
        };
        self.images.iter().filter(is_new).map(|s| s.at).collect()
    }
    /// The image of an instance.
    pub(super) fn image(&self, index: usize) -> Option<&Shown> {
        let at = (self.images).binary_search_by_key(&(index as u32), |shown| shown.at);
        at.ok().map(|at| &self.images[at])
    }
    #[inline(always)]
    fn area_of(&self, instance: &Instance) -> Area {
        if kind(instance) == Kind::Glyph
            && let Some(place) = self.places.get(space(instance))
        {
            return Image::new(instance, place).area().and(place.clip);
        }
        self.area_after(instance, [0; 2]).0
    }
    /// The pixels that an instance can change, and whether its picture only moved if its space
    /// moved by whole pixels.
    #[inline(always)]
    fn area_after(&self, instance: &Instance, by: [i32; 2]) -> (Area, bool) {
        let Some(place) = self.places.get(space(instance)) else {
            return (Area::NONE, true);
        };
        if let Some(area) = Plain::new(instance, place).and_then(|p| p.area_after(by)) {
            return (area.and(place.clip), true);
        }
        self.area_of_any(instance, place, by)
    }
    fn area_of_any(&self, instance: &Instance, place: &Place, by: [i32; 2]) -> (Area, bool) {
        let kind = kind(instance);
        let (area, is_exact) = match kind {
            Kind::Empty => return (Area::NONE, true),
            Kind::Triangle | Kind::TexturedTriangle => {
                let [a, b, c] = instance.triangle_positions().map(|p| place.at(p));
                let low = |i: usize| a[i].min(b[i]).min(c[i]).floor();
                let high = |i: usize| a[i].max(b[i]).max(c[i]).ceil();
                (Area::new([low(0), low(1), high(0), high(1)]), by == [0; 2])
            }
            Kind::Box | Kind::Shadow | Kind::Gradient | Kind::Image => {
                match Shape::new(instance, place) {
                    Some(shape) => {
                        let old = || {
                            let old = self.old_place(space(instance));
                            (kind != Kind::Image).then(|| Shape::new(instance, old))?
                        };
                        let is_exact = by == [0; 2] || shape.moves_exactly(by, old);
                        (shape.area(), is_exact)
                    }
                    None => return (Area::NONE, true),
                }
            }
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
        self.find_homes();
    }
    /// Finds the chunks of each space again, because they can have become too many.
    fn find_homes(&mut self) {
        self.homes.fill(NOWHERE);
        let mut known = NO_HOME;
        for i in 0..self.instances.len() {
            self.note_home(i, &mut known);
        }
    }
    /// Notes the chunk of an instance for its space. Neighbors often have the same as `known`.
    #[inline]
    fn note_home(&mut self, i: usize, known: &mut (usize, usize)) {
        let instance = &self.instances[i];
        let home = (space(instance), i / CHUNK);
        // Numbers for a shape have no space.
        if home == *known || kind(instance) == Kind::Empty {
            return;
        }
        *known = home;
        if let Some([first, last]) = self.homes.get_mut(home.0) {
            let chunk = home.1 as u32;
            (*first, *last) = ((*first).min(chunk), (*last).max(chunk));
        }
    }
    fn update_chunks(&mut self, instances: Range<usize>) {
        let count = self.instances.len().div_ceil(CHUNK);
        self.chunks.resize(count, Area::NONE);
        if instances.is_empty() {
            return;
        }
        for at in instances.start / CHUNK..=(instances.end - 1) / CHUNK {
            let range = at * CHUNK..((at + 1) * CHUNK).min(self.instances.len());
            let mut all = Bounds::NONE;
            self.areas[range].iter().for_each(|area| all.add(area));
            self.chunks[at] = all.area();
        }
    }
    /// Takes a frame, and collects where it differs from the last one.
    fn change(
        &mut self,
        frame: &Frame<'_>,
        order: &Order,
        images: &[u32],
        new_glyphs: bool,
        old_rounds: &OldRounds,
    ) {
        let mut shift = self.find_shift().filter(|shift| self.is_worth(shift));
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
        let moves =
            |scene: &Self, instance: &Instance| shift.is_some() && scene.moves(space(instance));

        for at in images {
            if let Some(area) = self.areas.get(*at as usize) {
                left(&mut damage, *area, false);
            }
        }
        for item in &order.removed {
            match item {
                Item::Instances(range) => {
                    let range = range.start as usize..range.end as usize;
                    for (area, instance) in
                        self.areas[range.clone()].iter().zip(&self.instances[range])
                    {
                        if !area.is_empty() {
                            left(&mut damage, *area, moves(self, instance));
                        }
                    }
                }
                Item::Video { place, .. } => left(&mut damage, place.area, false),
            }
        }
        let mut known = NO_HOME;
        let count = frame.instances as usize;
        let resized = self.instances.len() != count;
        self.instances.resize(count, Instance::default());
        self.areas.resize(count, Area::NONE);
        if resized {
            // The last chunk can have lost instances.
            self.update_chunks(count.saturating_sub(1)..count);
        }
        let mut changed_space = false;
        let mut touched = None::<Range<usize>>;
        for write in frame.writes {
            let data = &frame.data[write.data.start as usize..write.data.end as usize];
            let mut any = false;
            // Neighbors are often near each other, as the glyphs of a text.
            let (mut gone, mut come) = (Area::NONE, Area::NONE);
            let mut gone_moves = false;
            let mut numbers = Vec::new();
            for (i, new) in (write.at as usize..).zip(data) {
                let old = &self.instances[i];
                let is_glyph = matches!(kind(new), Kind::Glyph | Kind::ColorGlyph);
                // The same texels can have another image after an upload.
                if is_same(old, new) && !(is_glyph && new_glyphs) {
                    continue;
                }
                let old = *old;
                any = true;
                if kind(new) == Kind::Empty && kind(&old) == Kind::Empty {
                    // Unused, or numbers for the shape before it.
                    self.instances[i] = *new;
                    numbers.push((i, old));
                    continue;
                }
                let mut area = self.area_of(new);
                let before = std::mem::replace(&mut self.areas[i], area);
                self.instances[i] = *new;
                if old.space_kind != new.space_kind {
                    changed_space |= space(&old) != space(new);
                    self.note_home(i, &mut known);
                }
                if is_glyph && shift.is_none() && before.meets(area) {
                    // Often another letter at the same place.
                    area = area.around(before);
                    if !join(&mut come, area) {
                        damage.add(std::mem::replace(&mut come, area));
                    }
                    continue;
                }
                let moves = moves(self, &old);
                if moves != gone_moves || !join(&mut gone, before) {
                    left(&mut damage, gone, gone_moves);
                    (gone, gone_moves) = (before, moves);
                }
                if !join(&mut come, area) {
                    damage.add(std::mem::replace(&mut come, area));
                }
            }
            if any {
                left(&mut damage, gone, gone_moves);
                damage.add(come);
                let start = write.at as usize;
                let end = start + data.len();
                // Several small writes often land in the same chunk.
                if let Some(run) = &mut touched
                    && start >= run.start
                    && start / CHUNK <= run.end / CHUNK
                {
                    run.end = run.end.max(end);
                } else if let Some(run) = touched.replace(start..end) {
                    self.update_chunks(run);
                }
            }
            self.change_numbers(&numbers, &mut damage);
        }
        if let Some(run) = touched {
            self.update_chunks(run);
        }
        if frame.data.len() >= count && (changed_space || resized) {
            // A full write puts most instances at another place.
            self.find_homes();
        }
        if !self.old.is_empty() {
            self.change_spaces(&shift, &mut damage);
        }
        for at in images {
            damage.add(self.areas[*at as usize]);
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
        for (corner, stays) in self.changed_corners(old_rounds, &shift) {
            // One that stays differs only where pixels moved.
            if !stays || shift.as_ref().is_some_and(|s| s.area.meets(corner)) {
                left(&mut damage, corner, false);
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
        #[cfg(test)]
        self.check_homes();
    }
    /// Checks that the chunks of each space contain all of its instances.
    #[cfg(test)]
    fn check_homes(&self) {
        for (i, instance) in self.instances.iter().enumerate() {
            if kind(instance) != Kind::Empty
                && let Some([first, last]) = self.homes.get(space(instance))
            {
                let chunk = (i / CHUNK) as u32;
                assert!((*first..=*last).contains(&chunk), "instance {i}");
            }
        }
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
                if !join(&mut changed, area) {
                    damage.add(std::mem::replace(&mut changed, area));
                }
            }
        }
        damage.add(changed);
    }
    fn moves(&self, space: usize) -> bool {
        self.marks.get(space).is_some_and(|m| m & mark::MOVES != 0)
    }
    /// The place of a space in the last frame.
    fn old_place(&self, space: usize) -> &Place {
        match self.marks[space] & mark::CHANGED {
            0 => &self.places[space],
            _ => {
                let at = self.old.binary_search_by_key(&(space as u32), |o| o.0);
                &self.old[at.expect("it has changed")].1
            }
        }
    }
    /// Finds the largest space that only moved by whole pixels, and marks all that move with it.
    fn find_shift(&mut self) -> Option<Shift> {
        let candidate = |(space, old): &(u32, Place)| {
            let new = &self.places[*space as usize];
            let by = moved_by(old, new)?;
            (old.clip == new.clip && !new.clip.is_empty()).then_some((new.clip, by))
        };
        let candidates = self.old.iter().filter_map(candidate);
        let (area, by) = candidates.max_by_key(|(area, _)| area.pixels())?;
        let shift = Shift { area, by };
        let target = shift.target();
        if target.is_empty() {
            return None;
        }
        for (space, old) in &self.old {
            let new = &self.places[*space as usize];
            let follows = moved_by(old, new) == Some(by)
                && area.contains(new.clip)
                && area.contains(old.clip)
                && old.clip.moved(by).and(target) == new.clip.and(target);
            if follows {
                self.marks[*space as usize] |= mark::MOVES;
            }
        }
        Some(shift)
    }
    /// Whether moving pixels saves more than it costs. All that stays at its place in the area
    /// has to be drawn again, and the area of an element without a clip is the whole window.
    fn is_worth(&self, shift: &Shift) -> bool {
        let instances = |chunk: usize| {
            let range = chunk * CHUNK..((chunk + 1) * CHUNK).min(self.instances.len());
            self.areas[range.clone()].iter().zip(&self.instances[range])
        };
        let mut moving = Bounds::NONE;
        for [first, last] in self.changed_chunks() {
            for chunk in first as usize..=last as usize {
                for (area, instance) in instances(chunk) {
                    if self.moves(space(instance)) {
                        moving.add(area);
                    }
                }
            }
        }
        let moving = moving.area().and(shift.area);
        let moving = moving.around(moving.moved(shift.by)).and(shift.area);
        let uncovered = shift.area.pixels() - shift.target().pixels();
        let mut staying = Damage::default();
        let is_worth = |staying: &Damage| {
            let cost = staying.areas.iter().map(|a| a.pixels()).sum::<usize>() + uncovered;
            cost < moving.pixels()
        };
        for chunk in (0..self.chunks.len()).filter(|&c| self.chunks[c].meets(shift.area)) {
            // A page can have very many instances below a small popup that moves.
            if !is_worth(&staying) {
                return false;
            }
            for (area, instance) in instances(chunk) {
                let space = space(instance);
                if self.moves(space) {
                    continue;
                }
                let area = area.and(shift.area);
                // What is flat looks the same after a move.
                if !area.is_empty()
                    && (kind(instance) == Kind::Glyph
                        || !is_flat(instance, self.old_place(space), shift.area))
                {
                    staying.add(area);
                    staying.add(area.moved(shift.by).and(shift.area));
                }
            }
        }
        is_worth(&staying)
    }
    /// The chunks that can have an instance in a changed space, as ranges in order.
    fn changed_chunks(&self) -> Vec<[u32; 2]> {
        let homes = self
            .old
            .iter()
            .map(|(space, _)| self.homes[*space as usize]);
        let mut all: Vec<_> = homes.filter(|home| *home != NOWHERE).collect();
        all.sort_unstable();
        all.dedup_by(|next, last| {
            let joins = next[0] <= last[1] + 1;
            if joins {
                last[1] = last[1].max(next[1]);
            }
            joins
        });
        all
    }
    /// Moves the areas of instances in changed spaces, and finds what does not move with them.
    fn change_spaces(&mut self, shift: &Option<Shift>, damage: &mut Damage) {
        let changed = self.changed_chunks();
        let mut changed = changed.into_iter().peekable();
        // All their instances are visited now, which makes the ranges exact again.
        for (space, _) in &self.old {
            self.homes[*space as usize] = NOWHERE;
        }
        let by = shift.as_ref().map_or([0; 2], |s| s.by);
        // Without a shift, nothing else matters. The buffer can have become shorter.
        let mut at = 0;
        while at < self.chunks.len() {
            while changed.next_if(|c| (c[1] as usize) < at).is_some() {}
            let next = changed.peek().map(|c| c[0] as usize);
            if shift.is_none() {
                let Some(next) = next else { break };
                at = at.max(next);
                if at >= self.chunks.len() {
                    break;
                }
            }
            let has_changed = next.is_some_and(|next| next <= at);
            // Something above or below what moves, which has to stay where it is.
            let is_near = (shift.as_ref()).is_some_and(|s| s.area.meets(self.chunks[at]));
            if !has_changed && !is_near {
                at += 1;
                continue;
            }
            let range = at * CHUNK..((at + 1) * CHUNK).min(self.instances.len());
            // Neighbors often have the same space.
            let (mut last, mut mark) = (usize::MAX, 0);
            for i in range.clone() {
                let instance = &self.instances[i];
                let kind = kind(instance);
                if kind == Kind::Empty {
                    continue;
                }
                let space = space(instance);
                if space != last {
                    last = space;
                    mark = self.marks.get(space).copied().unwrap_or(0);
                    if mark & mark::CHANGED != 0 {
                        let [first, last] = &mut self.homes[space];
                        (*first, *last) = ((*first).min(at as u32), (*last).max(at as u32));
                    }
                }
                let before = self.areas[i];
                if mark & mark::CHANGED == 0 {
                    if let Some(shift) = shift
                        && before.meets(shift.area)
                        && !is_flat(instance, &self.places[space], shift.area)
                    {
                        damage.add(before.and(shift.area).moved(shift.by).and(shift.area));
                        damage.add(before);
                    }
                    continue;
                }
                let (after, is_exact) = self.area_after(instance, by);
                self.areas[i] = after;
                let Some(shift) = shift else {
                    damage.add(before);
                    damage.add(after);
                    continue;
                };
                let moves = mark & mark::MOVES != 0;
                if !(moves && is_exact) {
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
            at += 1;
        }
    }
    /// Gives all entries of the draw list that touch an area, from back to front.
    pub(super) fn look_up(&self, area: Area, mut found: impl FnMut(Found<'_>)) {
        for item in &self.items {
            let range = match item {
                Item::Instances(range) => range.start as usize..range.end as usize,
                Item::Video {
                    id, place, space, ..
                } => {
                    if place.area.meets(area) {
                        found(Found::Video(*id, place, *space));
                    }
                    continue;
                }
            };
            for at in range.start / CHUNK..range.end.div_ceil(CHUNK) {
                if !self.chunks[at].meets(area) {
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
/// Whether a round corner cuts something in an area.
#[inline]
pub(super) fn is_cut(clips: &[RoundClip], area: Area) -> bool {
    !clips.is_empty() && corners(clips, area).next().is_some()
}
/// The parts of an area that are in the squares of round corners, with their clip.
pub(super) fn corners(clips: &[RoundClip], area: Area) -> impl Iterator<Item = (&RoundClip, Area)> {
    clips.iter().flat_map(move |clip| {
        let parts = clip.corners().map(|c| (clip, Area::new(c).and(area)));
        parts.into_iter().filter(|(_, part)| !part.is_empty())
    })
}
/// An entry of the draw list, and its area.
pub(super) enum Found<'a> {
    Instance(usize, Area),
    /// With its space.
    Video(VideoId, &'a VideoPlace, u32),
}

/// The smallest area around many others.
struct Bounds([i32; 4]);
impl Bounds {
    const NONE: Self = Self([i32::MAX, i32::MAX, i32::MIN, i32::MIN]);
    #[inline(always)]
    fn add(&mut self, Area([l, t, r, b]): &Area) {
        // What draws nothing has no area.
        if r > l {
            let [left, top, right, bottom] = self.0;
            self.0 = [left.min(*l), top.min(*t), right.max(*r), bottom.max(*b)];
        }
    }
    fn area(self) -> Area {
        Area(self.0).checked()
    }
}
/// Makes an area larger by another one, if that adds few pixels. Returns whether it did.
#[inline]
fn join(area: &mut Area, other: Area) -> bool {
    let both = area.around(other);
    let is_near = both.pixels() <= area.pixels() + other.pixels() + Damage::EXTRA;
    if is_near {
        *area = both;
    }
    is_near
}
/// Whether two instances have the same bytes, which is faster than to compare the numbers.
#[inline]
fn is_same(a: &Instance, b: &Instance) -> bool {
    bytemuck::bytes_of(a) == bytemuck::bytes_of(b)
}
/// Whether all pixels of an area get the same from an instance.
fn is_flat(instance: &Instance, place: &Place, area: Area) -> bool {
    matches!(kind(instance), Kind::Box | Kind::Shadow)
        && place.clip.contains(area)
        && Shape::new(instance, place).is_none_or(|shape| shape.is_flat_in(area))
}
/// How far a space moved, if it only moved, by whole pixels.
fn moved_by(old: &Place, new: &Place) -> Option<[i32; 2]> {
    let by = [0, 1].map(|i| new.offset[i] - old.offset[i]);
    let whole = by.map(f32::round);
    let is_whole = (0..2).all(|i| (by[i] - whole[i]).abs() < 1. / 16.);
    let same = old.scale == new.scale && old.opacity == new.opacity;
    let is_near = whole.iter().all(|v| v.abs() <= Area::FAR);
    (is_whole && is_near && same && whole != [0.; 2]).then_some(whole.map(|v| v as i32))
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
    use crate::scene::{Color, Write};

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
            color: Color::rgba(9, 9, 9, 255),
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
            spaces: &spaces,
            changed_spaces: &[0..2],
            colors: Some(&[]),
            ..unchanged(&draws, &spaces)
        };
        scene.update(&frame, 0, &FxHashMap::default()).unwrap();
        scene.valid = true;
        (scene, spaces)
    }
    fn unchanged<'a>(draws: &'a [Draw], spaces: &'a [Space]) -> Frame<'a> {
        Frame {
            size: SIZE,
            scale_factor: 1.,
            background: [0., 0., 0., 1.],
            instances: 102,
            writes: &[],
            data: &[],
            spaces,
            changed_spaces: &[],
            colors: None,
            rounds: None,
            draws,
        }
    }
    fn next(scene: &mut CpuScene, frame: Frame<'_>) {
        scene.update(&frame, 0, &FxHashMap::default()).unwrap();
    }

    #[test]
    fn a_change_damages_the_old_and_the_new_place() {
        let (mut scene, spaces) = scene();
        let draws = [Draw::Instances(0..102)];
        next(&mut scene, unchanged(&draws, &spaces));
        assert!(scene.damage().is_empty());
        let frame = Frame {
            writes: &[Write {
                at: 101,
                data: 0..1,
            }],
            data: &[boxed([30., 150., 20., 20.], 0)],
            ..unchanged(&draws, &spaces)
        };
        next(&mut scene, frame);
        let around = |x, y| Area([x, y, x + 20, y + 20]);
        assert_eq!(scene.damage(), [around(150, 30), around(30, 150)]);
        // An instance can leave the draw list without a write.
        next(&mut scene, unchanged(&[Draw::Instances(0..101)], &spaces));
        assert_eq!(scene.damage(), [around(30, 150)]);
        next(&mut scene, unchanged(&draws, &spaces));
        assert_eq!(scene.damage(), [around(30, 150)]);
    }
    #[test]
    fn scrolling_moves_pixels() {
        let (mut scene, mut spaces) = scene();
        spaces[1] = space_at(-10.);
        let draws = [Draw::Instances(0..102)];
        let frame = Frame {
            spaces: &spaces,
            changed_spaces: &[1..2],
            ..unchanged(&draws, &spaces)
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
            spaces: &spaces,
            changed_spaces: &[1..2],
            ..unchanged(&draws, &spaces)
        };
        next(&mut scene, frame);
        assert!(scene.shift.is_none());
    }
}
