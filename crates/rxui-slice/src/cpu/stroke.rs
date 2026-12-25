//! The shapes of a canvas: lines, arcs, paths and series.
//!
//! As in `webgpu.wgsl`, the distance to the nearest line decides how much of a pixel is covered.
//! Only pixels near a line get a distance.
use super::{
    area::Area,
    shape::{Place, pixel},
};
use crate::scene::{GAP, Instance, Kind};
use std::f32::consts::{FRAC_PI_2, PI};

type Point = [f32; 2];

/// Edges with room for smooth pixels.
fn smooth([left, top, right, bottom]: [f32; 4]) -> Area {
    Area::new([
        pixel(left - 1.),
        pixel(top - 1.),
        pixel(right + 1.),
        pixel(bottom + 1.),
    ])
}
/// The pixels that a shape can change.
pub(super) fn area(instance: &Instance, kind: Kind, place: &Place) -> Area {
    let [x, y, w, h] = instance.rect;
    let [left, top] = place.at([x, y]);
    let edges = [left, top, left + w * place.scale, top + h * place.scale];
    // This also leaves out what is not a number.
    if !(edges[2] > left && edges[3] > top) {
        return Area::NONE;
    }
    match kind {
        Kind::Series => Area::new(edges.map(pixel)),
        Kind::Arc => smooth(Arc::new(instance, place).bounds()),
        _ => smooth(edges),
    }
}

/// An arc in pixels.
struct Arc {
    center: Point,
    radius: f32,
    /// Direction of the middle, and of the end as seen from there.
    middle: Point,
    end: Point,
    angles: [f32; 2],
    width: f32,
    is_flat: bool,
}
impl Arc {
    fn new(instance: &Instance, place: &Place) -> Self {
        let [x, y, w, h] = instance.rect;
        let [middle, half, ..] = instance.shape;
        Self {
            center: place.at([x + w * 0.5, y + h * 0.5]),
            radius: (w - instance.border.abs()) * 0.5 * place.scale,
            middle: [middle.cos(), middle.sin()],
            end: match half >= 3.141_592_5 {
                true => [-1., 0.],
                false => [half.cos(), half.sin()],
            },
            angles: [middle, half],
            width: instance.border.abs() * place.scale,
            is_flat: instance.border < 0.,
        }
    }
    /// Left, top, right and bottom of the line.
    fn bounds(&self) -> [f32; 4] {
        let [middle, half] = self.angles;
        let mut bounds = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let mut add = |[x, y]: Point| {
            let [x, y] = [
                self.center[0] + x * self.radius,
                self.center[1] + y * self.radius,
            ];
            let more = self.width * 0.5;
            bounds = [
                bounds[0].min(x - more),
                bounds[1].min(y - more),
                bounds[2].max(x + more),
                bounds[3].max(y + more),
            ];
        };
        for angle in [middle - half, middle + half] {
            add([angle.cos(), angle.sin()]);
        }
        for (quarter, side) in [[1., 0.], [0., 1.], [-1., 0.], [0., -1.]]
            .iter()
            .enumerate()
        {
            let away = (quarter as f32 * FRAC_PI_2 - middle + PI).rem_euclid(2. * PI) - PI;
            if away.abs() <= half + 1e-3 {
                add(*side);
            }
        }
        bounds
    }
    /// `arc_coverage` of the shader, for a place from the center.
    fn coverage(&self, [x, y]: Point) -> f32 {
        let ([mx, my], [ex, ey]) = (self.middle, self.end);
        let q = [x * mx + y * my, (mx * y - my * x).abs()];
        let beyond = ex * q[1] - ey * q[0];
        let ring = ((x * x + y * y).sqrt() - self.radius).abs();
        if !self.is_flat {
            let distance = match beyond <= 0. {
                true => ring,
                false => {
                    let e = [q[0] - ex * self.radius, q[1] - ey * self.radius];
                    (e[0] * e[0] + e[1] * e[1]).sqrt()
                }
            };
            return line_coverage(distance, self.width);
        }
        let inside = match ex * q[0] + ey * q[1] > 0. {
            true => (0.5 - beyond).clamp(0., 1.),
            false => f32::from(u8::from(beyond <= 0.)),
        };
        inside * line_coverage(ring, self.width)
    }
}

/// Share of a pixel inside a line, from the distance to its middle.
#[inline(always)]
fn line_coverage(distance: f32, width: f32) -> f32 {
    let half = width * 0.5;
    (0.5 + half - distance).clamp(0., 1.) - (0.5 - half - distance).clamp(0., 1.)
}

/// The numbers behind an instance, if all are there.
struct Numbers<'a> {
    entries: &'a [Instance],
}
impl<'a> Numbers<'a> {
    fn new(instances: &'a [Instance], index: usize) -> Self {
        Self {
            entries: instances.get(index + 1..).unwrap_or(&[]),
        }
    }
    #[inline(always)]
    fn get(&self, n: usize) -> f32 {
        let entry = self.entries.get(n / Instance::DATA);
        entry.map_or(0., |e| e.numbers()[n % Instance::DATA])
    }
    /// The number of points of a path.
    fn path(&self, instance: &Instance) -> Option<usize> {
        let count = instance.shape[0];
        let fits = count >= 1. && count * 2. <= (self.entries.len() * Instance::DATA) as f32;
        fits.then_some(count as usize)
    }
    fn ring(&self) -> Option<Ring> {
        Ring::of(self.entries.first()?, self.entries.len() - 1)
    }
}
/// The state of a series.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ring {
    size: usize,
    first: usize,
    count: usize,
    /// Place of the oldest sample on the line.
    lead: i64,
}
impl Ring {
    /// Reads the first entry of a series that has `room` others.
    fn of(entry: &Instance, room: usize) -> Option<Self> {
        let [size, first, count, lead, ..] = *entry.numbers();
        let fits = size >= 1.
            && size <= (room * Instance::DATA) as f32
            && first >= 0.
            && (0. ..=size).contains(&count)
            && lead.is_finite();
        fits.then_some(Self {
            size: size as usize,
            first: first as usize,
            count: count as usize,
            lead: lead as i64,
        })
    }
    /// Where the place 0 of the line is in the ring.
    fn shift(&self) -> i64 {
        (self.first as i64)
            .saturating_sub(self.lead)
            .rem_euclid(self.size as i64)
    }
}
/// The part of a series that differs after its entry `at`, which counts from 1, was changed.
pub(super) fn changed_series(
    instances: &[Instance],
    index: usize,
    at: usize,
    before: &Instance,
    place: &Place,
) -> [Area; 2] {
    let instance = &instances[index];
    let whole = area(instance, Kind::Series, place);
    let Some(ring) = Numbers::new(instances, index).ring() else {
        return [whole, Area::NONE];
    };
    let line = SeriesLine::new(instance, place);
    // From the sample before some places to the one after them.
    let columns = |places: std::ops::Range<i64>| {
        if places.is_empty() {
            return Area::NONE;
        }
        let x = |i: i64| line.left + i as f32 * line.step;
        let [from, to] = [x(places.start - 1), x(places.end)];
        let reach = line.width * 0.5 + 0.5;
        let [left, right] = [pixel(from - reach), pixel(to + reach)].map(|v| v.clamp(-1e6, 1e6));
        whole.and(Area([
            left as i32,
            i32::MIN / 2,
            right as i32,
            i32::MAX / 2,
        ]))
    };
    if at == 1 {
        return match Ring::of(before, ring.size.div_ceil(Instance::DATA)) {
            // The samples that are in both have the same place.
            Some(old) if old.size == ring.size && old.shift() == ring.shift() => {
                let [a, b] = [old, ring].map(|r| r.lead..r.lead + r.count as i64);
                // Both ends can change in one frame, and the line between them does not.
                [
                    columns(a.start.min(b.start)..a.start.max(b.start)),
                    columns(a.end.min(b.end)..a.end.max(b.end)),
                ]
            }
            _ => [whole, Area::NONE],
        };
    }
    let start = (at - 2) * Instance::DATA;
    let numbers = before.numbers().iter().zip(instances[index + at].numbers());
    let mut changed = Area::NONE;
    for (n, _) in numbers.enumerate().filter(|(_, (a, b))| a != b) {
        if start + n < ring.size {
            let sample = (start + n + ring.size - ring.first % ring.size) % ring.size;
            if sample < ring.count {
                let place = ring.lead + sample as i64;
                changed = changed.around(columns(place..place + 1));
            }
        }
    }
    [changed, Area::NONE]
}
struct SeriesLine {
    left: f32,
    step: f32,
    top: f32,
    highest: f32,
    unit: f32,
    width: f32,
}
impl SeriesLine {
    fn new(instance: &Instance, place: &Place) -> Self {
        let [x, y, ..] = instance.rect;
        let [first, step, highest, unit] = instance.shape;
        let [left, top] = place.at([x, y]);
        Self {
            left: left + first * place.scale,
            step: step * place.scale,
            top,
            highest,
            unit: unit * place.scale,
            width: instance.border * place.scale,
        }
    }
}

/// A distance that no pixel near a line has.
const FAR: f32 = 1e30;
/// Squared distances of the pixels of an area to the nearest line.
#[derive(Debug, Default)]
pub(super) struct Field {
    area: Area,
    width: usize,
    /// Numbers from one row to the next.
    stride: usize,
    near: Vec<f32>,
    /// Whether a filled path begins or ends at a pixel, from the left.
    turns: Vec<bool>,
    /// First and last changed pixel of each row. All pixels outside are far.
    spans: Vec<[i32; 2]>,
    /// The shares of a row.
    shares: Vec<u32>,
    pairs: Vec<[u32; 2]>,
}
impl Field {
    const NO_SPAN: [i32; 2] = [i32::MAX, i32::MIN];
    /// Room for numbers after the end of a row, because four are written at once.
    const MORE: usize = 3;

    fn start(&mut self, area: Area) {
        let Area([left, top, right, bottom]) = area;
        self.area = area;
        self.width = (right - left) as usize;
        let rows = (bottom - top) as usize;
        self.stride = self.width + Self::MORE;
        if self.near.len() < self.stride * rows {
            self.near.resize(self.stride * rows, FAR);
        }
        self.spans.clear();
        self.spans.resize(rows, Self::NO_SPAN);
    }
    /// Notes the distance to a line for all pixels that are at most `reach` away.
    fn segment(&mut self, a: Point, b: Point, reach: f32) {
        let Area([left, top, right, bottom]) = self.area;
        let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
        let first = (pixel(a[1].min(b[1]) - reach) as i32).max(top);
        let last = (pixel(a[1].max(b[1]) + reach) as i32).min(bottom);
        let share = 1. / (dx * dx + dy * dy).max(1e-12);
        let is_steep = dy.abs() > 1e-6;
        for y in first..last {
            let qy = y as f32 + 0.5 - a[1];
            // The part of the line that is near this row.
            let [from, to] = match is_steep {
                true => {
                    let [s, e] = [(qy - reach) / dy, (qy + reach) / dy];
                    [s.min(e), s.max(e)].map(|v| v.clamp(0., 1.) * dx)
                }
                false => [0., dx],
            };
            let (low, high) = (a[0] + from.min(to) - reach, a[0] + from.max(to) + reach);
            let from = (pixel(low) as i32).max(left);
            let to = (pixel(high) as i32).min(right);
            if from >= to {
                continue;
            }
            let row = (y - top) as usize;
            let span = &mut self.spans[row];
            *span = [span[0].min(from), span[1].max(to)];
            let start = row * self.stride + (from - left) as usize;
            let along = qy * dy;
            #[expect(clippy::manual_clamp, reason = "`max` makes 0 of what is no number")]
            let square = |x: i32| {
                let qx = x as f32 + 0.5 - a[0];
                let t = ((qx * dx + along) * share).max(0.).min(1.);
                let (ex, ey) = (qx - t * dx, qy - t * dy);
                ex * ex + ey * ey
            };
            // Four at once. The distances after the end are right too, but nothing reads them
            // as near, because they are out of reach.
            let count = (to - from) as usize;
            let near = &mut self.near[start..start + count.next_multiple_of(4)];
            for (x, block) in (from..).step_by(4).zip(near.as_chunks_mut::<4>().0) {
                let squares: [f32; 4] = std::array::from_fn(|i| square(x + i as i32));
                for (near, square) in block.iter_mut().zip(squares) {
                    *near = near.min(square);
                }
            }
        }
    }
    /// The distances of the changed pixels of a row, and some more numbers. All have to be far
    /// again afterwards.
    fn take_row(&mut self, y: i32) -> Option<([i32; 2], &mut [f32])> {
        let row = (y - self.area.0[1]) as usize;
        let [from, to] = self.spans[row];
        (from < to).then(|| {
            let [start, end] =
                [from, to].map(|x| (x - self.area.0[0]) as usize + row * self.stride);
            let near = &mut self.near[start..end + Self::MORE];
            ([from, to], near)
        })
    }

    /// Finds the shares of an instance in an area, and gives each row with some to `draw`.
    #[expect(clippy::too_many_arguments, reason = "the locals of one caller")]
    pub fn draw(
        &mut self,
        instances: &[Instance],
        index: usize,
        kind: Kind,
        place: &Place,
        area: Area,
        alphas: [u32; 2],
        mut draw: impl FnMut(i32, i32, Shares<'_>),
    ) {
        let instance = &instances[index];
        let numbers = Numbers::new(instances, index);
        let alpha = alphas[0] as f32;
        let low = place.at([instance.rect[0], instance.rect[1]]);
        let at = |x: f32, y: f32| [low[0] + x * place.scale, low[1] + y * place.scale];
        let width = instance.border.abs() * place.scale;
        let reach = width * 0.5 + 0.5;
        match kind {
            Kind::Arc => return self.arc(&Arc::new(instance, place), area, alpha, draw),
            Kind::Line => {
                let [ax, ay, bx, by] = instance.shape;
                let ends = [at(ax, ay), at(bx, by)];
                if instance.border < 0. {
                    return self.flat_line(ends, width, area, alpha, draw);
                }
                self.start(area);
                self.segment(ends[0], ends[1], reach);
            }
            Kind::Series => {
                // The line goes from left to right, so few pixels of a column are near it. All
                // places are turned, and a row of this field is a column.
                let Area([left, top, right, bottom]) = area;
                self.start(Area([top, left, bottom, right]));
                self.series(&SeriesLine::new(instance, place), &numbers, reach);
                return self.lines(width, alpha, |x, y, shares| {
                    draw(y, x, Shares::Column(shares));
                });
            }
            _ => {
                let Some(count) = numbers.path(instance) else {
                    return;
                };
                self.start(area);
                let is_closed = instance.shape[1] > 0.;
                let point = |i: usize| at(numbers.get(i * 2), numbers.get(i * 2 + 1));
                if is_closed {
                    return self.filled(count, point, width, alphas, draw);
                }
                for i in 1..count {
                    self.segment(point(i - 1), point(i), reach);
                }
                // An open path has only a line.
                return self.lines(width, alphas[1] as f32, |y, x, shares| {
                    draw(y, x, Shares::Line(shares));
                });
            }
        }
        self.lines(width, alpha, |y, x, shares| {
            draw(y, x, Shares::Fill(shares));
        });
    }
    fn lines(&mut self, width: f32, alpha: f32, mut draw: impl FnMut(i32, i32, &[u32])) {
        let mut shares = std::mem::take(&mut self.shares);
        for y in self.area.0[1]..self.area.0[3] {
            let Some(([from, to], near)) = self.take_row(y) else {
                continue;
            };
            shares.clear();
            shares.extend(
                (near[..(to - from) as usize].iter())
                    .map(|d| (line_coverage(d.sqrt(), width) * alpha + 0.5) as u32),
            );
            near.fill(FAR);
            draw(y, from, &shares);
        }
        self.shares = shares;
    }
    fn series(&mut self, line: &SeriesLine, numbers: &Numbers<'_>, reach: f32) {
        let Some(ring) = numbers.ring() else {
            return;
        };
        if ring.count < 2 || line.step.is_nan() || line.step <= 0. {
            return;
        }
        let Area([top, left, bottom, right]) = self.area;
        let last = (ring.count - 1) as f32;
        let place = |x: f32| (x - line.left) / line.step;
        let lead = ring.lead as f32;
        let first = (place(left as f32 - reach).floor() - lead).clamp(0., last) as usize;
        let end = (place(right as f32 + reach).ceil() - lead).clamp(0., last) as usize;
        let (above, below) = (top as f32 - reach, bottom as f32 + reach);
        let mut at = (ring.first + first) % ring.size;
        let mut before = (0., f32::MAX);
        let mut i = first;
        while i <= end {
            // The samples that follow in one entry.
            let entry = numbers.entries[1 + at / Instance::DATA].numbers();
            let start = at % Instance::DATA;
            let count = (Instance::DATA - start)
                .min(end + 1 - i)
                .min(ring.size - at);
            for value in &entry[start..start + count] {
                let y = ((line.highest - value) * line.unit).clamp(-1e4, 1e4) + line.top;
                let (last, sample) = std::mem::replace(&mut before, (y, *value));
                let is_near = last.max(y) > above && last.min(y) < below;
                if is_near && sample < GAP && *value < GAP && i > first {
                    let x = |i: usize| line.left + (lead + i as f32) * line.step;
                    self.segment([last, x(i - 1)], [y, x(i)], reach);
                }
                i += 1;
            }
            at = if at + count == ring.size {
                0
            } else {
                at + count
            };
        }
    }
    /// A closed path with its fill and its line.
    fn filled(
        &mut self,
        count: usize,
        point: impl Fn(usize) -> Point,
        width: f32,
        alphas: [u32; 2],
        mut draw: impl FnMut(i32, i32, Shares<'_>),
    ) {
        let Area([left, top, right, bottom]) = self.area;
        self.turns.clear();
        self.turns
            .resize((self.width + 1) * self.spans.len(), false);
        let mut a = point(count - 1);
        for i in 0..count {
            let b = point(i);
            self.segment(a, b, width * 0.5 + 0.5);
            let first = (pixel(a[1].min(b[1])) as i32).max(top);
            let last = (pixel(a[1].max(b[1])) as i32).min(bottom);
            for y in first..last {
                let cy = y as f32 + 0.5;
                if (a[1] <= cy) == (b[1] <= cy) {
                    continue;
                }
                let x = a[0] + (cy - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
                // The first pixel whose center is on the right of the edge.
                let from = ((x - 0.5).floor() as i32)
                    .saturating_add(1)
                    .clamp(left, right);
                let row = (y - top) as usize * (self.width + 1);
                self.turns[row + (from - left) as usize] ^= true;
            }
            a = b;
        }
        let [fill, line] = alphas.map(|a| a as f32);
        let mut pairs = std::mem::take(&mut self.pairs);
        for y in top..bottom {
            pairs.clear();
            let row = (y - top) as usize;
            let near = &mut self.near[row * self.stride..][..self.stride];
            let turns = &self.turns[row * (self.width + 1)..][..self.width];
            let mut is_inside = false;
            for (distance, turn) in near.iter().zip(turns) {
                is_inside ^= turn;
                pairs.push(match (*distance == FAR, is_inside) {
                    (true, true) => [alphas[0], 0],
                    (true, false) => [0; 2],
                    (false, _) => {
                        let distance = distance.sqrt();
                        let inside = if is_inside { distance } else { -distance };
                        [
                            ((0.5 + inside).clamp(0., 1.) * fill + 0.5) as u32,
                            (line_coverage(distance, width) * line + 0.5) as u32,
                        ]
                    }
                });
            }
            near.fill(FAR);
            draw(y, left, Shares::Both(&pairs));
        }
        self.pairs = pairs;
    }
    fn arc(
        &mut self,
        arc: &Arc,
        area: Area,
        alpha: f32,
        mut draw: impl FnMut(i32, i32, Shares<'_>),
    ) {
        let Area([left, top, right, bottom]) = area;
        let reach = arc.width * 0.5 + 0.5;
        let half = |radius: f32, y: f32| (radius * radius - y * y).max(0.).sqrt();
        for y in top..bottom {
            let cy = y as f32 + 0.5 - arc.center[1];
            let outer = half(arc.radius + reach, cy);
            let inner = half((arc.radius - reach).max(0.), cy);
            // Both sides of the ring in this row, which can be one.
            let sides = match inner >= 1. {
                true => [[-outer, -inner], [inner, outer]],
                false => [[-outer, outer], [0.; 2]],
            };
            for [from, to] in sides {
                let from = (pixel(arc.center[0] + from) as i32).max(left);
                let to = (pixel(arc.center[0] + to) as i32).min(right);
                if from >= to {
                    continue;
                }
                self.shares.clear();
                self.shares.extend((from..to).map(|x| {
                    let place = [x as f32 + 0.5 - arc.center[0], cy];
                    (arc.coverage(place) * alpha + 0.5) as u32
                }));
                draw(y, from, Shares::Fill(&self.shares));
            }
        }
    }
    fn flat_line(
        &mut self,
        [a, b]: [Point; 2],
        width: f32,
        area: Area,
        alpha: f32,
        mut draw: impl FnMut(i32, i32, Shares<'_>),
    ) {
        let Area([left, top, right, bottom]) = area;
        let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
        let size = (dx * dx + dy * dy).sqrt();
        let [ux, uy] = [dx, dy].map(|v| v / size.max(1e-6));
        let reach = width * 0.5 + 0.5;
        for y in top..bottom {
            let qy = y as f32 + 0.5 - a[1];
            // Where the line without its ends crosses this row.
            let (from, to) = match uy.abs() > 1e-3 {
                true => {
                    let (middle, more) = (a[0] + qy * ux / uy, reach / uy.abs() + 1.);
                    (middle - more, middle + more)
                }
                false => (left as f32, right as f32),
            };
            let (from, to) = ((from as i32).max(left), (to.ceil() as i32).min(right));
            if from >= to {
                continue;
            }
            self.shares.clear();
            self.shares.extend((from..to).map(|x| {
                let qx = x as f32 + 0.5 - a[0];
                let along = qx * ux + qy * uy;
                let inside = (size - along + 0.5).clamp(0., 1.) - (0.5 - along).clamp(0., 1.);
                let across = (qx * uy - qy * ux).abs();
                (inside * line_coverage(across, width) * alpha + 0.5) as u32
            }));
            draw(y, from, Shares::Fill(&self.shares));
        }
    }
}
/// How much of each pixel of a row gets a color.
pub(super) enum Shares<'a> {
    /// The color of the instance.
    Fill(&'a [u32]),
    /// The color of the instance, for pixels below each other.
    Column(&'a [u32]),
    /// The color of its border.
    Line(&'a [u32]),
    Both(&'a [[u32; 2]]),
}
