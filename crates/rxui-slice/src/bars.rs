//! Scroll bars, and the border of an area with the focus. They are instances in a room of their own
//! after the content of an area, and no elements.
use crate::{
    input::Named,
    paint::Spot,
    scene::{Instance, Kind as Shape},
    scroll::ScrollBars,
    theme, timer,
    tree::{Room, Tree, flag},
    window::Window,
};
use std::time::Duration;

/// The room at an edge in which a bar gets presses, and that [`ScrollBars::Always`] reserves.
pub(crate) const ROOM: f32 = 12.;
/// Between the edge and a thumb.
const EDGE: f32 = 3.;
const THICKNESS: f32 = 6.;
/// A thumb never gets shorter, so that the pointer can still hit it.
const SHORTEST: f32 = 24.;
/// How long a bar shows after the area scrolled.
const LIT: Duration = Duration::from_millis(1000);
/// The number of instances: the border of the focus, which the content would cover, and one for each
/// axis.
const COUNT: u32 = 3;

/// The state of the bars of an area.
#[derive(Default)]
pub(crate) struct Drawn {
    /// Where the instances are, while the area is in the scene.
    pub room: Room,
    /// What the scene has.
    shapes: [Instance; COUNT as usize],
    /// The bars show until then, also without the pointer.
    lit_until: Duration,
    /// The pointer drags the thumb of this axis.
    held: Option<usize>,
    /// Debug builds warned that the handle belongs to another area.
    pub has_warned: bool,
}
/// The place of a bar within its area.
#[derive(Clone, Copy, Debug)]
struct Bar {
    /// Along the axis: the start of the track and its length.
    track: [f32; 2],
    /// Along the axis: the start of the thumb and its length.
    thumb: [f32; 2],
    /// Across the axis: where the room of the bar starts.
    edge: f32,
}
impl Bar {
    fn rect(&self, axis: usize) -> [f32; 4] {
        let across = self.edge + ROOM - EDGE - THICKNESS;
        match axis {
            0 => [self.thumb[0], across, self.thumb[1], THICKNESS],
            _ => [across, self.thumb[0], THICKNESS, self.thumb[1]],
        }
    }
}
/// A thumb that the pointer drags.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Drag {
    pub area: Named,
    axis: usize,
    /// From the start of the thumb to the pointer.
    grab: f32,
}

impl Tree {
    /// The bar of an axis, if the content is larger than the view.
    fn bar(&self, e: u32, axis: usize) -> Option<Bar> {
        let scrolls = self.scrolling(e);
        let most = self.most_scroll(e);
        let is_needed = |a: usize| scrolls[a] && most[a] > 0.5;
        if !is_needed(axis) {
            return None;
        }
        let size = self.geometry[e as usize].size;
        let corner = if is_needed(1 - axis) { ROOM } else { 0. };
        let track = size[axis] - EDGE * 2. - corner;
        if track < SHORTEST || size[1 - axis] < ROOM {
            return None;
        }
        let view = self.view_of(e)[axis];
        let share = f64::from(view) / self.area(e)?.content[axis];
        let length = (track * share as f32).max(SHORTEST);
        let start = (track - length) * (self.offset(e)[axis] / most[axis]).clamp(0., 1.) as f32;
        Some(Bar {
            track: [EDGE, track],
            thumb: [EDGE + start, length],
            edge: size[1 - axis] - ROOM,
        })
    }
    fn shows_bars(&self, e: u32) -> bool {
        self.area(e).is_some_and(|area| match area.spec.bars {
            ScrollBars::Always => true,
            ScrollBars::Overlay => {
                self.has(e, flag::HOVER)
                    || area.bars.held.is_some()
                    || area.bars.lit_until > timer::now()
            }
            ScrollBars::None => false,
        })
    }
    fn bar_shapes(&self, e: u32, spot: Spot) -> [Instance; COUNT as usize] {
        let mut shapes = [Instance::default(); COUNT as usize];
        if self.has(e, flag::FOCUS) {
            shapes[0] = self.focus_ring(e, spot);
        }
        if !self.shows_bars(e) {
            return shapes;
        }
        let held = self.area(e).and_then(|a| a.bars.held);
        for (axis, shape) in shapes[1..].iter_mut().enumerate() {
            let Some(bar) = self.bar(e, axis) else {
                continue;
            };
            let [x, y, w, h] = bar.rect(axis);
            *shape = Instance {
                rect: spot.snapped([spot.at[0] + x, spot.at[1] + y, w, h]),
                shape: [THICKNESS / 2.; 4],
                color: if held == Some(axis) {
                    theme::SCROLL_BAR_HELD
                } else {
                    theme::SCROLL_BAR
                },
                space_kind: Instance::pack(spot.space, Shape::Box),
                ..Instance::default()
            };
        }
        shapes
    }
    fn focus_ring(&self, e: u32, spot: Spot) -> Instance {
        let look = &self.style(e).look;
        let [width, height] = self.geometry[e as usize].size;
        let rect = spot.snapped([spot.at[0], spot.at[1], width, height]);
        let most = (rect[2] / 2.).min(rect[3] / 2.);
        Instance {
            rect,
            shape: look.radii.map(|r| r.min(most).max(0.)),
            border: look.borders[0].max(2.),
            border_color: look.focus_border,
            space_kind: Instance::pack(spot.space, Shape::Box),
            ..Instance::default()
        }
    }
    /// Whether the border of the focus is above the content of an element.
    pub fn has_ring_above(&self, e: u32) -> bool {
        self.area(e)
            .is_some_and(|a| a.spec.bars != ScrollBars::None)
    }
    /// Appends the bars after the content of an area, in a full write or for a new area.
    #[inline(never)]
    pub fn write_bars(&mut self, e: u32, spot: Spot) {
        let shapes = self.bar_shapes(e, spot);
        let at = self.scene.end;
        let Some(area) = self.area_mut(e) else {
            return;
        };
        let has_room = area.spec.bars != ScrollBars::None;
        let len = if has_room { COUNT } else { 0 };
        area.bars.room = Room {
            at,
            len,
            capacity: len,
        };
        area.bars.shapes = shapes;
        if has_room {
            self.scene.data.extend(shapes);
            self.scene.end += COUNT;
        }
    }
    /// Writes the bars into their room if they differ.
    #[inline(never)]
    pub fn write_bars_again(&mut self, e: u32, spot: Spot) {
        let shapes = self.bar_shapes(e, spot);
        let Some(area) = self.area_mut(e) else {
            return;
        };
        let room = area.bars.room;
        if room.capacity == 0 || area.bars.shapes == shapes {
            return;
        }
        // The border of the focus rarely changes.
        let first = usize::from(area.bars.shapes[0] == shapes[0]);
        area.bars.shapes = shapes;
        let rest = Room {
            at: room.at + first as u32,
            len: room.len - first as u32,
            capacity: room.capacity - first as u32,
        };
        self.scene.write(rest, &shapes[first..]);
    }
    /// The next frame looks whether the bars of an area differ.
    pub fn queue_bars(&mut self, e: u32) {
        if self.scene.bars.last() != Some(&e) {
            self.scene.bars.push(e);
        }
    }
    /// Shows the bars of an area for a while.
    pub fn light_bars(&mut self, e: u32) {
        let birth = self.heads[e as usize].birth;
        if let Some(area) = self.area_mut(e)
            && area.spec.bars == ScrollBars::Overlay
        {
            area.bars.lit_until = timer::now() + LIT;
            if !self.lit.contains(&(e, birth)) {
                self.lit.push((e, birth));
            }
        }
    }
    /// When the first bar hides.
    pub fn bars_end(&self) -> Option<Duration> {
        let ends = self.lit.iter().filter_map(|&(e, birth)| {
            let area = self.is_live(e, birth).then(|| self.area(e))??;
            Some(area.bars.lit_until)
        });
        ends.min()
    }
    /// Hides the bars whose time is over.
    #[inline]
    pub fn end_bars(&mut self) {
        if !self.lit.is_empty() {
            self.end_bars_now();
        }
    }
    #[inline(never)]
    fn end_bars_now(&mut self) {
        let now = timer::now();
        let mut lit = std::mem::take(&mut self.lit);
        lit.retain(|&(e, birth)| {
            let area = self.is_live(e, birth).then(|| self.area(e)).flatten();
            let is_lit = area.is_some_and(|a| a.bars.lit_until > now);
            if area.is_some() && !is_lit {
                self.queue_bars(e);
            }
            is_lit
        });
        self.lit = lit;
    }
    /// The area goes to another window, and the pointer stays in this one.
    pub fn drop_bar(&mut self, e: u32) {
        if self.heads[e as usize].kind.scrolls()
            && let Some(area) = self.area_mut(e)
        {
            area.bars.held = None;
        }
    }
    fn hold_bar(&mut self, (e, birth): Named, axis: Option<usize>) {
        if self.is_live(e, birth)
            && self.is_here(e)
            && let Some(area) = self.area_mut(e)
        {
            area.bars.held = axis;
            self.queue_bars(e);
        }
    }
}

impl Window {
    /// Whether the pointer drags a scroll bar.
    pub(crate) fn drags_bar(&self) -> bool {
        self.pointer.bar.is_some()
    }
    /// The visible bar at the pointer: its area and axis, and the pointer along that axis.
    pub(crate) fn bar_at(&self, position: [f32; 2]) -> Option<(u32, usize, f32)> {
        // The bars of an area are above those inside it.
        let path = self.pointer.hovered.iter().rev();
        for &(e, birth) in path {
            if !self.tree.is_live(e, birth) || !self.tree.heads[e as usize].kind.scrolls() {
                continue;
            }
            let Some(area) = self.tree.area(e) else {
                continue;
            };
            let at = self.place_in(e, position);
            let found = (0..2).find(|&axis| {
                // Only what the last frame showed.
                area.bars.shapes[axis + 1] != Instance::default()
                    && self.tree.bar(e, axis).is_some_and(|bar| {
                        let along = at[axis] - bar.track[0];
                        let across = at[1 - axis] - bar.edge;
                        (0. ..ROOM).contains(&across) && (0. ..bar.track[1]).contains(&along)
                    })
            });
            if let Some(axis) = found {
                return Some((e, axis, at[axis]));
            }
        }
        None
    }
    /// A position of the window within an element.
    fn place_in(&self, e: u32, position: [f32; 2]) -> [f32; 2] {
        let (start, scale) = self.tree.window_place(e);
        match scale > 0. {
            true => [0, 1].map(|a| (position[a] - start[a]) / scale),
            false => [f32::NAN; 2],
        }
    }
    /// Starts to drag the thumb at the pointer, or moves by a page. Returns whether a bar is there.
    pub(crate) fn press_bar(&mut self, position: [f32; 2]) -> bool {
        let Some((e, axis, at)) = self.bar_at(position) else {
            return false;
        };
        let Some(bar) = self.tree.bar(e, axis) else {
            return false;
        };
        let grab = at - bar.thumb[0];
        if (0. ..bar.thumb[1]).contains(&grab) {
            let area = (e, self.tree.heads[e as usize].birth);
            self.pointer.bar = Some(Drag { area, axis, grab });
            self.tree.hold_bar(area, Some(axis));
        } else {
            let page = f64::from(self.tree.view_of(e)[axis]);
            let mut by = [0.; 2];
            by[axis] = if grab < 0. { -page } else { page };
            self.tree.scroll_by(e, by);
        }
        true
    }
    /// Moves the area whose thumb is dragged.
    pub(crate) fn drag_bar(&mut self, position: [f32; 2]) {
        let Some(Drag { area, axis, grab }) = self.pointer.bar else {
            return;
        };
        let (e, birth) = area;
        if !self.tree.is_live(e, birth) || !self.tree.is_here(e) {
            self.pointer.bar = None;
            return;
        }
        let Some(bar) = self.tree.bar(e, axis) else {
            return;
        };
        let free = bar.track[1] - bar.thumb[1];
        let at = self.place_in(e, position)[axis] - grab - bar.track[0];
        if free > 0. && at.is_finite() {
            let now = self.tree.offset(e)[axis];
            let mut by = [0.; 2];
            by[axis] = f64::from(at / free) * self.tree.most_scroll(e)[axis] - now;
            self.tree.scroll_by(e, by);
        }
    }
    /// Lets the thumb go. Returns whether one was held.
    pub(crate) fn release_bar(&mut self) -> bool {
        let Some(drag) = self.pointer.bar.take() else {
            return false;
        };
        self.tree.hold_bar(drag.area, None);
        true
    }
    /// When scroll bars hide by themselves, if that is not due yet. The next frame after this time
    /// does it, so a host wakes then. Unlike [`Self::wakes_at`], this also counts for a window
    /// without the focus.
    pub fn bars_hide_at(&self) -> Option<Duration> {
        self.tree.bars_end().filter(|at| *at > timer::now())
    }
}
impl Tree {
    /// Brings the bars of all areas up to date that changed. Their elements are written already.
    #[inline]
    pub fn paint_bars(&mut self) {
        if !self.scene.bars.is_empty() {
            self.paint_bars_now();
        }
    }
    #[inline(never)]
    fn paint_bars_now(&mut self) {
        let mut queue = std::mem::take(&mut self.scene.bars);
        queue.sort_unstable();
        queue.dedup();
        for &e in &queue {
            // It can be gone, be another element now, or be in another window.
            if self.heads[e as usize].kind.scrolls()
                && self.has(e, flag::WRITTEN)
                && self.is_here(e)
                && let Some(spot) = self.spot_of(e)
            {
                self.write_bars_again(e, spot);
            }
        }
        queue.clear();
        self.scene.bars = queue;
    }
}
