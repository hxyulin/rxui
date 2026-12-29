//! Round corners that cut what is inside of an element.
//!
//! A [`Space`](crate::scene::Space) cuts at a rectangle. Few windows need more, so the round corners are
//! apart from it: a window without one has no table, and its backend runs the same code as before.
use crate::{
    spaces::Rect,
    tree::{NONE, Tree},
};
use std::{
    ops::Range,
    sync::atomic::{AtomicU64, Ordering},
};

/// A rectangle with round corners that cuts what is inside of an element.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct RoundClip {
    /// Left, top, right and bottom in physical pixels of the window. These are whole numbers.
    pub rect: [f32; 4],
    /// The radii from the top left, clockwise, in physical pixels. None is more than half of the
    /// shorter side. For a [path clip](Self::is_path), use [`Rounds::coverage`] instead.
    pub radii: [f32; 4],
}
impl RoundClip {
    /// A negative first radius marks a contour range in [`Rounds`].
    pub fn is_path(&self) -> bool {
        self.radii[0] < 0.
    }
    /// The squares of pixels that the round corners touch, as left, top, right and bottom. One is
    /// empty if its corner is not round.
    pub(crate) fn corners(&self) -> [Rect; 4] {
        if self.is_path() {
            return [self.rect, [0.; 4], [0.; 4], [0.; 4]];
        }
        let [l, t, r, b] = self.rect;
        let [a, c, d, e] = self.radii.map(f32::ceil);
        [
            [l, t, l + a, t + a],
            [r - c, t, r, t + c],
            [r - d, b - d, r, b],
            [l, b - e, l + e, b],
        ]
    }
    /// The share of a pixel that is inside, as the box of a corner has it. The shaders have the
    /// same.
    pub(crate) fn cover(&self, x: i32, y: i32) -> f32 {
        let [l, t, r, b] = self.rect;
        let p = [
            x as f32 + 0.5 - (l + r) * 0.5,
            y as f32 + 0.5 - (t + b) * 0.5,
        ];
        let radius = self.radii[match (p[0] > 0., p[1] > 0.) {
            (false, false) => 0,
            (true, false) => 1,
            (true, true) => 2,
            (false, true) => 3,
        }];
        let q = [
            p[0].abs() - (r - l) * 0.5 + radius,
            p[1].abs() - (b - t) * 0.5 + radius,
        ];
        if q[0] <= 0. || q[1] <= 0. {
            return 1.;
        }
        let long = (q[0] * q[0] + q[1] * q[1]).sqrt();
        // How much the distance differs between two pixels, as the edge of a box has it.
        let edge = (q[0] + q[1]) / long;
        (0.5 - (long - radius) / edge).clamp(0., 1.)
    }
    /// Whether a round corner touches an area in physical pixels.
    fn touches(&self, area: Rect) -> bool {
        self.corners()
            .iter()
            .any(|c| c[0].max(area[0]) < c[2].min(area[2]) && c[1].max(area[1]) < c[3].min(area[3]))
    }
}

/// The round clips of a window, and which of them cut the content of each space.
#[derive(Clone, Debug, PartialEq)]
pub struct Rounds {
    /// A header with a count followed by that many physical edges for each
    /// contour. A path clip references a sequence of contours by range.
    edges: Vec<[f32; 4]>,
    // Shared with the CPU scene. A nonzero fourth path field is the byte offset plus one.
    masks: std::sync::Arc<[u8]>,
    clips: Vec<RoundClip>,
    /// For each space, the first clip times [`Self::MOST`], and their number.
    lists: Vec<u32>,
    version: u64,
}
static VERSION: AtomicU64 = AtomicU64::new(1);
impl Rounds {
    /// One more than the round clips that can cut the same content. Of more, the innermost count.
    const MOST: u32 = 16;
    /// The most clips. The shaders get the lists as floats, which are exact up to here.
    const CLIPS: u32 = (1 << 24) / Self::MOST;

    /// Clips, and for each space the range of those that cut it.
    ///
    /// # Panics
    ///
    /// If a range is not inside the clips, has more than 15 entries, or a clip uses a reserved path marker.
    pub fn new(clips: Vec<RoundClip>, spaces: &[Range<u32>]) -> Self {
        assert!(!clips.iter().any(RoundClip::is_path));
        let list = |range: &Range<u32>| {
            let count = range.end - range.start;
            assert!(range.end as usize <= clips.len() && count < Self::MOST);
            range.start * Self::MOST + count
        };
        let lists = spaces.iter().map(list).collect();
        Self::with(clips, lists)
    }
    fn with(clips: Vec<RoundClip>, lists: Vec<u32>) -> Self {
        Self {
            clips,
            lists,
            edges: Vec::new(),
            masks: Default::default(),
            version: VERSION.fetch_add(1, Ordering::Relaxed),
        }
    }
    /// The clips that cut the content of a space.
    pub fn of(&self, space: usize) -> &[RoundClip] {
        let list = self.lists.get(space).copied().unwrap_or(0);
        let start = (list / Self::MOST) as usize;
        &self.clips[start..start + (list % Self::MOST) as usize]
    }
    /// Coverage of a window pixel by one of the clips in [`Self::of`].
    pub fn coverage(&self, clip: &RoundClip, x: i32, y: i32) -> f32 {
        if !clip.is_path() {
            return clip.cover(x, y);
        }
        if clip.radii[3] > 0. {
            let [l, t, r, b] = clip.rect.map(|v| v as i64);
            let (x, y) = (i64::from(x), i64::from(y));
            if x < l || x >= r || y < t || y >= b {
                return 0.;
            }
            let offset = clip.radii[3] as usize - 1;
            let index = (y - t) as usize * (r - l) as usize + (x - l) as usize;
            return self.masks.get(offset + index).copied().unwrap_or(0) as f32 / 255.;
        }
        let Some(mut edges) = self
            .edges
            .get(clip.radii[1] as usize..clip.radii[2] as usize)
        else {
            return 0.;
        };
        let point = [x as f32 + 0.5, y as f32 + 0.5];
        let mut cover = 1.;
        while let Some((header, rest)) = edges.split_first() {
            let Some((contour, next)) = rest.split_at_checked(header[0] as usize) else {
                return 0.;
            };
            let mut inside = false;
            let mut nearest = 0.5f32;
            for &[ax, ay, bx, by] in contour {
                let (a, b) = ([ax, ay], [bx, by]);
                inside ^= crate::canvas::crosses(point, a, b);
                nearest = nearest.min(crate::canvas::distance(point, a, b));
            }
            cover *= if inside { 0.5 + nearest } else { 0.5 - nearest };
            if cover == 0. {
                break;
            }
            edges = next;
        }
        cover
    }
    /// The number of spaces.
    pub fn spaces(&self) -> usize {
        self.lists.len()
    }
    /// Differs from that of all others with another content.
    pub fn version(&self) -> u64 {
        self.version
    }
    /// What the shaders read: the row with the first list, two rows for each clip, and four lists
    /// in each other row. The second header component points to the contour edge data.
    #[cfg(any(target_os = "macos", feature = "wgpu"))]
    pub(crate) fn table(&self) -> Vec<[f32; 4]> {
        let first = 1 + self.clips.len() * 2;
        let mut table = Vec::with_capacity(first + self.lists.len().div_ceil(4));
        table.push([first as f32, 0., 0., 0.]);
        table.extend(self.clips.iter().flat_map(|c| [c.rect, c.radii]));
        table.extend(
            self.lists
                .chunks(4)
                .map(|lists| std::array::from_fn(|i| lists.get(i).copied().unwrap_or(0) as f32)),
        );
        table[0][1] = table.len() as f32;
        table.extend_from_slice(&self.edges);
        table[0][2] = table.len() as f32;
        // Two bytes per float are exact even through a WebGL texture.
        table.extend(self.masks.chunks(8).map(|chunk| {
            let mut row = [0.; 4];
            for (v, pair) in row.iter_mut().zip(chunk.chunks(2)) {
                *v = u16::from_le_bytes([pair[0], pair.get(1).copied().unwrap_or(0)]) as f32;
            }
            row
        }));
        table
    }
}

// Keep simple clips analytic. Bound memory per window, including when a path
// has huge coordinates or the view is zoomed far beyond the screen.
fn reserve_mask([l, t, r, b]: Rect, entries: usize, bytes: &mut usize) -> f32 {
    const LIMIT: usize = 4 * 1024 * 1024;
    let area = ((r - l) as usize).saturating_mul((b - t) as usize);
    if entries < 9 || area == 0 || area > LIMIT - *bytes {
        return 0.;
    }
    let offset = *bytes;
    *bytes += area;
    (offset + 1) as f32
}

/// Scan-convert one intersection of contours. Only pixels within half a pixel
/// of an edge need distance calculations. A row of crossings gives parity.
fn raster_mask([l, t, r, b]: Rect, mut edges: &[[f32; 4]], mask: &mut [u8]) {
    let width = (r - l) as usize;
    let mut nearest = vec![0.5f32; width];
    let mut crossings = Vec::new();
    while let Some((header, rest)) = edges.split_first() {
        let (contour, next) = rest.split_at(header[0] as usize);
        edges = next;
        for (row, output) in mask
            .chunks_exact_mut(width)
            .take((b - t) as usize)
            .enumerate()
        {
            let y = t + row as f32 + 0.5;
            crossings.clear();
            nearest.fill(0.5);
            for &[ax, ay, bx, by] in contour {
                if y + 0.5 < ay.min(by) || y - 0.5 > ay.max(by) {
                    continue;
                }
                if (ay <= y) != (by <= y) {
                    crossings.push(ax + (y - ay) * (bx - ax) / (by - ay));
                }
                // Restrict long diagonal segments to the part crossing this row.
                let at = |v: f32| ax + ((v - ay) / (by - ay)).clamp(0., 1.) * (bx - ax);
                let (a, b) = if ay == by {
                    (ax, bx)
                } else {
                    (at(y - 0.5), at(y + 0.5))
                };
                let start = ((a.min(b) - l - 1.) as usize).min(width);
                let end = ((a.max(b) - l + 1.) as usize).min(width);
                for (x, d) in nearest.iter_mut().enumerate().take(end).skip(start) {
                    *d = d.min(crate::canvas::distance(
                        [l + x as f32 + 0.5, y],
                        [ax, ay],
                        [bx, by],
                    ));
                }
            }
            crossings.sort_unstable_by(f32::total_cmp);
            let mut crossed = 0;
            for (x, (alpha, d)) in output.iter_mut().zip(&nearest).enumerate() {
                while crossed < crossings.len() && crossings[crossed] < l + x as f32 + 0.5 {
                    crossed += 1;
                }
                let cover = if crossed % 2 == 0 { 0.5 - d } else { 0.5 + d };
                *alpha = (*alpha as f32 * cover).round() as u8;
            }
        }
    }
}

impl Tree {
    /// The rectangle in which an element shows its content, if a corner of it is round. It is
    /// inside of the border. `low` and `high` are its corners in the window.
    pub(crate) fn round_clip(
        &self,
        e: u32,
        low: [f32; 2],
        high: [f32; 2],
        scale: f32,
    ) -> RoundClip {
        let look = &self.style(e).look;
        let pixels = |v: f32| (v * self.scene.scale_factor).round();
        let borders = match look.changes & crate::style::Look::SIDES {
            0 => [look.borders[0]; 4],
            _ => look.borders,
        }
        .map(|b| pixels(b.max(0.) * scale));
        let [left, top] = low.map(pixels);
        let [right, bottom] = high.map(pixels);
        let most = ((right - left) / 2.).min((bottom - top) / 2.).max(0.);
        let rect = [
            left + borders[0],
            top + borders[1],
            right - borders[2],
            bottom - borders[3],
        ];
        let rect = [rect[0], rect[1], rect[2].max(rect[0]), rect[3].max(rect[1])];
        let inner = ((rect[2] - rect[0]) / 2.).min((rect[3] - rect[1]) / 2.);
        let radii = std::array::from_fn(|corner| {
            let [x, y] = [[0, 1], [2, 1], [2, 3], [0, 3]][corner];
            let radius = (look.radii[corner] * scale * self.scene.scale_factor).clamp(0., most);
            (radius - borders[x].max(borders[y])).clamp(0., inner)
        });
        RoundClip { rect, radii }
    }
    /// Collects the round clips of all spaces again, if there are any.
    #[inline]
    pub(crate) fn update_rounds(&mut self) {
        let table = &self.scene.table;
        if !table.round.is_empty()
            || table.rounds.is_some()
            || table
                .canvas
                .values()
                .flatten()
                .any(|(_, c)| !c.paths.is_empty())
        {
            self.collect_rounds();
        }
    }
    #[cold]
    fn collect_rounds(&mut self) {
        let factor = self.scene.scale_factor;
        let mut edges = Vec::new();
        let mut bytes = 0;
        let table = &self.scene.table;
        let mut clips: Vec<RoundClip> = Vec::new();
        let mut lists = vec![0; table.spaces.len()];
        let mut waiting = vec![(0u32, 0u32)];
        while let Some((space, around)) = waiting.pop() {
            // Whole pixels, as the backends cut.
            let low = |v: f32| (v * factor + 1. / 256.).floor();
            let high = |v: f32| (v * factor - 1. / 256.).ceil();
            let [l, t, r, b] = table.spaces[space as usize].clip;
            let area = [low(l), low(t), high(r), high(b)];
            let start = (around / Rounds::MOST) as usize;
            let outer = start..start + (around % Rounds::MOST) as usize;
            let own = table.round.get(&space);
            let first = clips.len();
            for i in outer.clone() {
                if clips[i].touches(area) {
                    clips.push(clips[i]);
                }
            }
            clips.extend(own.filter(|c| c.touches(area)));
            let most = Rounds::MOST as usize - 1;
            if clips.len() - first > most {
                let more = clips.len() - first - most;
                clips.drain(first..first + more);
            }
            let count = clips.len() - first;
            let list = if clips[outer] == clips[first..] {
                clips.truncate(first);
                around
            } else if count == 0 || clips.len() > Rounds::CLIPS as usize {
                clips.truncate(first);
                0
            } else {
                first as u32 * Rounds::MOST + count as u32
            };
            lists[space as usize] = list;
            if let Some(entries) = table.canvas.get(&space) {
                for &(id, ref region) in entries {
                    if region.paths.is_empty() {
                        lists[id as usize] = list;
                        continue;
                    }
                    let base = table.spaces[id as usize];
                    let physical =
                        |p: [f32; 2]| [0, 1].map(|i| (base.offset[i] + base.scale * p[i]) * factor);
                    let begin = edges.len();
                    for path in &region.paths {
                        edges.push([path.len() as f32, 0., 0., 0.]);
                        let mut a = physical(path[path.len() - 1]);
                        for &p in path.iter() {
                            let b = physical(p);
                            edges.push([a[0], a[1], b[0], b[1]]);
                            a = b;
                        }
                    }
                    let [l, t, r, b] = base.clip;
                    let start = clips.len();
                    let from = (list / Rounds::MOST) as usize;
                    let count = (list % Rounds::MOST) as usize;
                    clips.extend_from_within(from + count.saturating_sub(most - 1)..from + count);
                    let rect = [low(l), low(t), high(r), high(b)];
                    let mask = reserve_mask(rect, edges.len() - begin, &mut bytes);
                    clips.push(RoundClip {
                        rect,
                        radii: [-1., begin as f32, edges.len() as f32, mask],
                    });
                    lists[id as usize] = start as u32 * Rounds::MOST + (clips.len() - start) as u32;
                }
            }
            // Only the outer one of two spaces of an element is inside of the one around it.
            let owner = table.owner(space);
            if owner != NONE
                && let [group, content] = self.spaces_of(owner)
                && group == space
                && content != NONE
            {
                waiting.push((content, list));
            }
            let mut inside = table.first_inside(space);
            while inside != NONE {
                waiting.push((inside, list));
                inside = table.next_beside(inside);
            }
        }
        let table = &mut self.scene.table;
        let is_same = (table.rounds.as_ref())
            .is_some_and(|r| r.clips == clips && r.lists == lists && r.edges == edges);
        if clips.is_empty() {
            table.rounds = None;
        } else if !is_same {
            let mut rounds = Rounds::with(clips, lists);
            if bytes > 0 {
                let mut masks = vec![255; bytes];
                for clip in rounds
                    .clips
                    .iter()
                    .filter(|c| c.is_path() && c.radii[3] > 0.)
                {
                    let offset = clip.radii[3] as usize - 1;
                    let contours = &edges[clip.radii[1] as usize..clip.radii[2] as usize];
                    raster_mask(clip.rect, contours, &mut masks[offset..]);
                }
                rounds.masks = masks.into();
            }
            rounds.edges = edges;
            table.rounds = Some(Box::new(rounds));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_intersection_agrees_with_analytic_edges() {
        let rect = [-7., -1., 94., 86.];
        let mut edges = Vec::new();
        for points in [
            [[-5.3, 0.7], [81., 81.2], [30.7, 80.8], [56., 1.], [-2., 1.]],
            [[-2., 6.5], [80., 6.5], [79., 79.], [50., 75.5], [0., 65.]],
        ] {
            edges.push([points.len() as f32, 0., 0., 0.]);
            let mut prev = points[points.len() - 1];
            for p in points {
                edges.push([prev[0], prev[1], p[0], p[1]]);
                prev = p;
            }
        }
        let mut bytes = 0;
        let offset = reserve_mask(rect, edges.len(), &mut bytes);
        assert_eq!(offset, 1.);
        assert_eq!(
            reserve_mask([0., 0., 1e30, 1e30], edges.len(), &mut bytes),
            0.
        );
        let mut mask = vec![255; bytes];
        raster_mask(rect, &edges, &mut mask);
        let mut rounds = Rounds::with(vec![], vec![]);
        rounds.masks = mask.into();
        let mut clip = RoundClip {
            rect,
            radii: [-1., 0., edges.len() as f32, 0.],
        };
        rounds.edges = edges;
        let direct = clip;
        clip.radii[3] = offset;
        for y in -1..86 {
            for x in -7..94 {
                let error = (rounds.coverage(&clip, x, y) - rounds.coverage(&direct, x, y)).abs();
                assert!(error <= 1. / 255., "{x} {y} error {error}");
            }
        }
    }
}
