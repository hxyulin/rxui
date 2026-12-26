//! A series, drawn column by column.
//!
//! The line goes from left to right. So each column of pixels has a few samples near it, and the
//! line covers one run of pixels there. Most of the run is solid, which needs no distance. Only
//! the pixels at its two ends get the distance to the nearest part of the line, as in
//! `webgpu.wgsl`.
use super::{
    area::Area,
    light::{Ink, Light, ONE, Over},
    paint::Canvas,
    shape::{Place, pixel},
    stroke::{Numbers, SeriesLine, line_coverage},
};
use crate::scene::{GAP, Instance};
use std::sync::Arc;

/// Rows that get their shares together.
const ROWS: usize = 4;
/// The part of a line between two samples.
#[derive(Clone, Copy, Debug)]
struct Part {
    start: f32,
    /// The height from there to the end.
    rise: f32,
    /// The step and the rise, divided by the squared length.
    shares: [f32; 2],
}
/// A part near a column, with the horizontal distance to its start, and how far along the part
/// this is.
#[derive(Debug)]
pub(super) struct Near {
    side: f32,
    along: f32,
    /// What is above or below this is out of reach.
    rows: [f32; 2],
    part: Part,
}
/// Neighboring columns whose rows are known together.
const GROUP: usize = 16;

/// What the line does near a column.
#[derive(Clone, Copy, Debug, Default)]
struct Column {
    /// The first part, and the one after the last.
    parts: [u32; 2],
    /// The rows that are completely inside of the line, or all that it can touch.
    rows: [i32; 2],
    is_solid: bool,
}
/// The part of a series in some columns, in pixels.
#[derive(Debug, Default)]
pub(super) struct Line {
    index: usize,
    left: i32,
    right: i32,
    width: f32,
    /// Place of the first sample that is needed, and the distance between two.
    first: f32,
    start: f32,
    step: f32,
    /// Where each sample is, or no number at a gap.
    heights: Vec<f32>,
    /// One less than samples. At a gap, the rise is no number.
    parts: Vec<Part>,
    columns: Vec<Column>,
    groups: Vec<[i32; 2]>,
}
/// The lines of a frame, for all threads. The first one that needs a line finds its columns.
#[derive(Debug, Default)]
pub(super) struct SeriesLines {
    lines: Vec<Arc<Line>>,
    /// How many of the lines belong to this frame. The others only have memory.
    used: usize,
}
impl SeriesLines {
    /// Has to come before each frame, because the samples can differ.
    pub fn forget(&mut self) {
        self.lines.truncate(self.used);
        self.used = 0;
    }
    /// Finds a series in some columns.
    pub fn get(
        &mut self,
        instances: &[Instance],
        index: usize,
        place: &Place,
        [left, right]: [i32; 2],
    ) -> Arc<Line> {
        let is_known = |l: &Arc<Line>| (l.index, l.left, l.right) == (index, left, right);
        if let Some(line) = self.lines[..self.used].iter().find(|l| is_known(l)) {
            return line.clone();
        }
        if self.used == self.lines.len() {
            self.lines.push(Arc::default());
        }
        let line = &mut self.lines[self.used];
        self.used += 1;
        if Arc::get_mut(line).is_none() {
            *line = Arc::default();
        }
        let new = Arc::get_mut(line).expect("nobody else has it");
        (new.index, new.left, new.right) = (index, left, right);
        new.width = instances[index].border * place.scale;
        new.find(instances, index, place);
        line.clone()
    }
}

impl Line {
    /// Draws the line in an area with its columns. The compiler makes slower code of it as a part of
    /// its caller.
    #[inline(never)]
    pub fn draw(
        &self,
        area: Area,
        light: &Light,
        ink: &Ink,
        near: &mut Vec<Near>,
        canvas: &mut Canvas<'_>,
    ) {
        let Area([left, top, _, bottom]) = area;
        let mut over = Over::new(light, ink, u32::MAX);
        // What a full share leaves of the pixel below, which is nothing.
        let hidden = light.mix(0, &ink.light, ONE);
        let stride = canvas.stride;
        for (group, rows) in self.groups.iter().enumerate() {
            if rows[0] >= bottom || rows[1] <= top {
                continue;
            }
            let start = group * GROUP;
            let columns = self.columns[start..].iter().take(GROUP);
            for (column, x) in columns.zip(left + start as i32..) {
                let [from, to] = column.rows.map(|y| y.clamp(top, bottom));
                if from >= to && !column.is_solid {
                    continue;
                }
                self.collect(column, x, near);
                let pixels = canvas.column(x, top);
                let row = |y: i32| (y - top) as usize * stride;
                // Rows from one on, up or down. The line is connected, so the rows that it
                // touches above and below the solid ones are too, and the first other one ends it.
                let walks = match column.is_solid {
                    true => [(from - 1, -1, from - top), (to, 1, bottom - to)],
                    false => [(from, 1, to - from), (to, 1, 0)],
                };
                for (mut y, step, count) in walks {
                    for left in (1..=count).rev().step_by(ROWS) {
                        let shares = self.shares(near, y, step, ink.alpha);
                        for share in &shares[..ROWS.min(left as usize)] {
                            if *share > 0 {
                                let pixel = &mut pixels[row(y)];
                                *pixel = over.mix(light, ink, *pixel, *share as u32);
                            }
                            y += step;
                        }
                        if column.is_solid && shares[ROWS - 1] < 0 {
                            break;
                        }
                    }
                }
                if !column.is_solid {
                    continue;
                }
                if from >= to {
                    continue;
                }
                let solid = pixels[row(from)..].iter_mut().step_by(stride);
                let solid = solid.take((to - from) as usize);
                match ink.alpha {
                    ONE => solid.for_each(|pixel| *pixel = hidden),
                    alpha => solid.for_each(|pixel| *pixel = over.mix(light, ink, *pixel, alpha)),
                }
            }
        }
    }
    /// Finds the samples and rows of all columns.
    fn find(&mut self, instances: &[Instance], index: usize, place: &Place) {
        self.heights.clear();
        self.parts.clear();
        self.columns.clear();
        self.groups.clear();
        let line = SeriesLine::new(&instances[index], place);
        let numbers = Numbers::new(instances, index);
        let Some(ring) = numbers.ring() else {
            return;
        };
        if ring.count < 2 || line.step.is_nan() || line.step <= 0. {
            return;
        }
        let last = (ring.count - 1) as f32;
        let lead = ring.lead as f32;
        let reach = self.width * 0.5 + 0.5;
        let sample = |x: f32| (x - line.left) / line.step - lead;
        let first = sample(self.left as f32 - reach).floor().clamp(0., last);
        let end = sample(self.right as f32 + reach).ceil().clamp(0., last);
        (self.first, self.start, self.step) = (first, line.left + lead * line.step, line.step);

        let mut at = (ring.first + first as usize) % ring.size;
        let mut count = (end - first) as usize + 1;
        while count > 0 {
            // The samples that follow in one entry.
            let entry = numbers.entry(1 + at / Instance::DATA);
            let from = at % Instance::DATA;
            let more = (Instance::DATA - from).min(count).min(ring.size - at);
            self.heights
                .extend(entry[from..from + more].iter().map(|v| match *v < GAP {
                    true => ((line.highest - v) * line.unit).clamp(-1e4, 1e4) + line.top,
                    false => f32::NAN,
                }));
            count -= more;
            at = if at + more == ring.size { 0 } else { at + more };
        }
        let square = line.step * line.step;
        self.parts.extend(self.heights.windows(2).map(|pair| {
            let rise = pair[1] - pair[0];
            let share = 1. / (square + rise * rise).max(1e-12);
            Part {
                start: pair[0],
                rise,
                shares: [line.step * share, rise * share],
            }
        }));
        // One for a step, so that no column needs a division.
        let share = 1. / line.step;
        let mut columns = std::mem::take(&mut self.columns);
        columns.extend((self.left..self.right).map(|x| {
            let x = x as f32 + 0.5;
            self.column(x, last, reach, share)
        }));
        for group in columns.chunks(GROUP) {
            let [first, end] = group.iter().fold([u32::MAX, 0], |[first, end], c| {
                [first.min(c.parts[0]), end.max(c.parts[1])]
            });
            let heights = &self.heights[(first.min(end)) as usize..=end as usize];
            let [low, high] = (heights.iter()).fold([f32::MAX, f32::MIN], |[low, high], v| {
                [low.min(*v), high.max(*v)]
            });
            (self.groups).push([pixel(low - reach) as i32, pixel(high + reach) as i32]);
        }
        self.columns = columns;
    }
    /// The heights of the line between two places, which count samples from the first one.
    #[inline(always)]
    fn range(&self, from: f32, to: f32) -> [f32; 2] {
        let at = |place: f32| {
            let i = place as usize;
            // Behind the last sample is nothing, but the place can be exactly there.
            let more = if place > i as f32 {
                self.parts[i].rise * (place - i as f32)
            } else {
                0.
            };
            self.heights[i] + more
        };
        let [a, b] = [at(from), at(to)];
        let mut range = if a < b { [a, b] } else { [b, a] };
        for v in &self.heights[from as usize + 1..(to.ceil() as usize).max(from as usize + 1)] {
            range = [range[0].min(*v), range[1].max(*v)];
        }
        range
    }
    #[inline(always)]
    fn column(&self, x: f32, last: f32, reach: f32, share: f32) -> Column {
        let sample = |x: f32| (x - self.start) * share;
        let place = |x: f32| sample(x).clamp(0., last) - self.first;
        let [from, to] = [place(x - reach), place(x + reach)];
        let [first, end] = [from as u32, to.ceil() as u32];
        if first >= end {
            return Column {
                parts: [first; 2],
                ..Column::default()
            };
        }
        let mut column = Column {
            parts: [first, end],
            rows: [0; 2],
            is_solid: false,
        };
        // What is as far to the side and as far above or below is still inside.
        let side = (reach - 1.) * std::f32::consts::FRAC_1_SQRT_2 - 1e-3;
        let [low, high] = [sample(x - side), sample(x + side)];
        let has_gap = || {
            let heights = &self.heights[first as usize..=end as usize];
            heights.iter().any(|v| v.is_nan())
        };
        column.is_solid = side > 0. && low >= 0. && high <= last && !has_gap();
        let ([low, high], more) = match column.is_solid {
            true => (self.range(low - self.first, high - self.first), side),
            false => (self.range(from, to), reach),
        };
        // At a gap, this can be no number.
        if low <= high {
            column.rows = [pixel(low - more) as i32, pixel(high + more) as i32];
        }
        column
    }
    /// Finds what is the same for all rows of a column.
    #[inline(always)]
    fn collect(&self, column: &Column, x: i32, near: &mut Vec<Near>) {
        let x = x as f32 + 0.5 - self.start - self.first * self.step;
        let reach = self.width * 0.5 + 0.5;
        let [first, end] = column.parts;
        near.clear();
        // As one `extend` it is a call for each column.
        for (part, i) in self.parts[first as usize..end as usize].iter().zip(first..) {
            let side = x - i as f32 * self.step;
            let end = part.start + part.rise;
            let (low, high) = if part.rise < 0. {
                (end, part.start)
            } else {
                (part.start, end)
            };
            near.push(Near {
                rows: [low - reach, high + reach],
                side,
                along: side * part.shares[0],
                part: *part,
            });
        }
    }
    /// The shares of some rows of a column, from one on up or down. They are less than 0 where
    /// the line is out of reach.
    #[inline(always)]
    fn shares(&self, near: &[Near], y: i32, step: i32, alpha: u32) -> [i32; ROWS] {
        let ys: [f32; ROWS] = std::array::from_fn(|row| (y + row as i32 * step) as f32 + 0.5);
        // `[f32::MAX; ROWS]` becomes a call into the system, which costs more than a part.
        let mut squares = [f32::MAX, f32::MAX, f32::MAX, f32::MAX];
        let (first, last) = (ys[0].min(ys[ROWS - 1]), ys[0].max(ys[ROWS - 1]));
        for near in near {
            let Near {
                side, along, part, ..
            } = near;
            if near.rows[0] > last || near.rows[1] < first {
                continue;
            }
            for (square, y) in squares.iter_mut().zip(ys) {
                let below = y - part.start;
                let t = (along + below * part.shares[1]).clamp(0., 1.);
                let (ex, ey) = (side - t * self.step, below - t * part.rise);
                let new = ex * ex + ey * ey;
                // This is false at a gap.
                *square = if new < *square { new } else { *square };
            }
        }
        // Each step does all rows, so that the compiler uses vectors.
        let distances = squares.map(f32::sqrt);
        let half = self.width * 0.5;
        let alpha = alpha as f32;
        let covers = distances.map(|d| line_coverage(d, self.width) * alpha + 0.5);
        // A bit further, so that a row in the middle never counts as out of reach.
        let reach = half + 0.51;
        std::array::from_fn(|i| {
            if distances[i] < reach {
                covers[i] as i32
            } else {
                -1
            }
        })
    }
}
