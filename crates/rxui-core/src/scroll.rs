//! Scroll areas: which axes move, where the end is, and the handle that an application has.
//!
//! The offset and the size of the content of an area are in its [`Extra`](crate::tree::Extra).
//! What only a scroll area or a list needs besides is in an [`Area`].
use crate::{
    bars::Drawn,
    follow::{self, Follow, Followed, Follower, SCROLL, Track, request_sweep},
    record::{OwnSpec, Site, found_mistake},
    seal::identity,
    selection::Choice,
    tree::{Kind, Own, Tree},
    value::Value,
    view::{AnyUi, Element, Ui, kinds},
    window::Window,
};
use std::{cell::Cell, fmt, rc::Rc};

/// The axes in which an area scrolls. See [`Element::axes`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScrollAxes {
    /// Up and down.
    #[default]
    Vertical,
    /// To the left and right.
    Horizontal,
    /// In all directions.
    Both,
}
impl ScrollAxes {
    pub(crate) fn scrolls(self) -> [bool; 2] {
        [self != Self::Vertical, self != Self::Horizontal]
    }
}
/// How an area shows its scroll bars. See [`Element::bars`].
///
/// A bar exists only while the content is larger than the view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ScrollBars {
    /// Above the content, while the area scrolls or the pointer is in it.
    #[default]
    Overlay,
    /// Beside the content, always. This reserves 12 pixels, also without a bar.
    Always,
    /// Nothing. The area still scrolls.
    None,
}

struct Inner {
    offset: Value<[f64; 2]>,
    view: Value<[f32; 2]>,
    content: Value<[f64; 2]>,
    is_at_end: Value<bool>,
    /// The area follows it, for jumps. Others with the same handle wait here for their turn.
    jumps: Follow,
    /// Birth number of the area that has the handle, or zero.
    owner: Cell<u32>,
    /// The offset is one that an area had, or that the application chose.
    is_placed: Cell<bool>,
    to_end: Cell<bool>,
}
impl Followed for Inner {
    fn follow(&self) -> &Follow {
        &self.jumps
    }
}
/// Names one scroll area or list, and tells where it is. Usually a field of the view that shows it.
///
/// All sizes are in logical pixels. A binding follows only the ones that it reads, and runs in the
/// frame that scrolls. The offset stays while the area is not shown, and one that comes back starts
/// there.
///
/// A handle belongs to one area. A second one that is shown at the same time keeps an offset of its
/// own, and debug builds warn. A view that is shown twice takes its handle from [`Ui::keep`].
///
/// ```
/// use rxui_core::*;
///
/// struct Page {
///     log: Value<String>,
///     place: ScrollHandle,
/// }
///
/// impl View for Page {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.scroll().scroll_handle(&self.place).height(200.).show(|ui| {
///             ui.label(&self.log).wrap();
///         });
///         ui.button("Newest")
///             .bind_disabled(|this| this.place.is_at_end())
///             .on_click(|this, _| this.place.scroll_to_end());
///     }
/// }
/// ```
#[derive(Clone)]
pub struct ScrollHandle(Rc<Inner>);
identity! {
    <> ScrollHandle: |h: &Self| Rc::as_ptr(&h.0);
}
impl Default for ScrollHandle {
    fn default() -> Self {
        Self::new()
    }
}
impl fmt::Debug for ScrollHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ScrollHandle").field(&self.0.offset).finish()
    }
}
impl ScrollHandle {
    /// Makes a handle without an area. [`Element::scroll_handle`] gives it one.
    pub fn new() -> Self {
        Self(Rc::new(Inner {
            offset: Value::new([0.; 2]),
            view: Value::new([0.; 2]),
            content: Value::new([0.; 2]),
            is_at_end: Value::new(true),
            jumps: Follow::new(),
            owner: Cell::new(0),
            is_placed: Cell::new(false),
            to_end: Cell::new(false),
        }))
    }
    /// How far the content has moved to the left and up. An `f32` could not name each pixel of a
    /// list with a million rows.
    pub fn offset(&self) -> [f64; 2] {
        self.0.offset.get()
    }
    /// Width and height of what is visible, without the room of [`ScrollBars::Always`]. Zero before the
    /// first layout.
    pub fn area_size(&self) -> [f32; 2] {
        self.0.view.get()
    }
    /// Width and height of the content, which is at least as large as the view. In a list with
    /// [`RowHeight::measured`](crate::RowHeight::measured), the height is an estimate.
    pub fn content_size(&self) -> [f64; 2] {
        self.0.content.get()
    }
    /// Whether the last pixel is visible: at the bottom, or at the right if the area scrolls only
    /// sideways. A binding that reads this runs only when the answer changes.
    pub fn is_at_end(&self) -> bool {
        self.0.is_at_end.get()
    }
    /// Jumps to an offset. The next layout limits it to the content.
    ///
    /// This also works before the area exists, for example to restore a position.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn set_offset(&self, at: [f64; 2]) {
        self.0.offset.set(at.map(|v| v.max(0.)));
        self.jump(false);
    }
    /// Jumps to the end, see [`Self::is_at_end`]. This also counts what the next frame adds.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn scroll_to_end(&self) {
        self.jump(true);
    }
    #[cfg_attr(feature = "devtools", track_caller)]
    fn jump(&self, to_end: bool) {
        self.0.is_placed.set(true);
        self.0.to_end.set(to_end);
        self.0.jumps.changed();
    }
}

/// What the application wrote for a scroll area.
#[derive(Clone, Default)]
pub(crate) struct AreaSpec {
    pub axes: ScrollAxes,
    pub bars: ScrollBars,
    pub stay_at_end: bool,
    pub handle: Option<ScrollHandle>,
    /// Of a list in which the user chooses rows.
    pub selection: Option<Choice>,
}
/// What a scroll area remembers.
#[derive(Default)]
pub(crate) struct Area {
    pub spec: AreaSpec,
    /// The next layout moves to the end. With `stay_at_end`, this is set while the end is visible.
    pub sticks: bool,
    /// The application chose the offset in this frame, so new rows do not move it.
    pub has_jumped: bool,
    /// The row that keeps its place in this frame, although rows came or went.
    pub anchor: Option<usize>,
    /// The places of the rows of a list, and [`Extra::scroll`](crate::tree::Extra::scroll), count
    /// from here. So both stay small enough for an exact `f32`, however long the list is.
    pub origin: f64,
    /// The rows still have to move to the origin.
    pub has_new_origin: bool,
    /// Width and height of the content.
    pub content: [f64; 2],
    pub bars: Drawn,
}
/// So far from the origin, an `f32` still names 1/256 of a pixel.
const FAR: f64 = 32768.;
impl Area {
    pub fn new(spec: AreaSpec) -> Self {
        Self {
            sticks: spec.stay_at_end,
            spec,
            ..Self::default()
        }
    }
    /// An area that looks the same and does nothing.
    pub fn picture(&self) -> Self {
        let spec = AreaSpec {
            axes: self.spec.axes,
            bars: self.spec.bars,
            ..AreaSpec::default()
        };
        Self {
            origin: self.origin,
            content: self.content,
            ..Self::new(spec)
        }
    }
    /// The axis of the end.
    fn main(&self) -> usize {
        (self.spec.axes != ScrollAxes::Horizontal) as usize
    }
}

impl Tree {
    pub fn area(&self, e: u32) -> Option<&Area> {
        self.extra(e)?.area()
    }
    pub fn area_mut(&mut self, e: u32) -> Option<&mut Area> {
        self.extra_mut(e)?.area_mut()
    }
    /// The axes in which an element scrolls.
    #[inline(never)]
    pub fn scrolling(&self, e: u32) -> [bool; 2] {
        match self.heads[e as usize].kind {
            Kind::List => [false, true],
            Kind::Scroll => self
                .area(e)
                .map_or([false, true], |a| a.spec.axes.scrolls()),
            _ => [false; 2],
        }
    }
    /// The room at the right and at the bottom that scroll bars have for themselves.
    pub fn bar_room(&self, e: u32) -> [f32; 2] {
        match self.area(e) {
            Some(area) if area.spec.bars == ScrollBars::Always => {
                let scrolls = self.scrolling(e);
                [1, 0].map(|a| if scrolls[a] { crate::bars::ROOM } else { 0. })
            }
            _ => [0.; 2],
        }
    }
    /// The size of what shows the content of a scroll area.
    pub fn view_of(&self, e: u32) -> [f32; 2] {
        let (size, room) = (self.geometry[e as usize].size, self.bar_room(e));
        [0, 1].map(|a| (size[a] - room[a]).max(0.))
    }
    /// The largest offset.
    pub fn most_scroll(&self, e: u32) -> [f64; 2] {
        let view = self.view_of(e);
        let content = self.area(e).map_or([0.; 2], |a| a.content);
        [0, 1].map(|a| (content[a] - f64::from(view[a])).max(0.))
    }
    /// How far the content has moved, from its start.
    pub fn offset(&self, e: u32) -> [f64; 2] {
        let [x, y] = self.extra(e).map_or([0.; 2], |x| x.scroll).map(f64::from);
        [x, y + self.area(e).map_or(0., |a| a.origin)]
    }
    /// Returns whether the offset differs. The caller tells everything else.
    fn set_offset(&mut self, e: u32, to: [f64; 2]) -> bool {
        if self.offset(e) == to {
            return false;
        }
        let is_list = self.heads[e as usize].kind == Kind::List;
        let Some(area) = self.area_mut(e) else {
            return false;
        };
        let is_far = is_list && (to[1] - area.origin).abs() > FAR;
        if is_far {
            area.origin = if to[1] < FAR { 0. } else { to[1].floor() };
            area.has_new_origin = true;
        }
        let origin = area.origin;
        self.need_extra(e).scroll = [to[0] as f32, (to[1] - origin) as f32];
        if is_list {
            self.resized.push(e);
        }
        true
    }
    /// Scrolls as far as possible. Returns whether anything moved.
    pub fn scroll_by(&mut self, e: u32, delta: [f64; 2]) -> bool {
        let (most, old) = (self.most_scroll(e), self.offset(e));
        if !self.set_offset(e, [0, 1].map(|a| (old[a] + delta[a]).min(most[a]).max(0.))) {
            return false;
        }
        self.note_scrolled(e);
        self.light_bars(e);
        self.settle_area(e);
        self.publish(e);
        true
    }
    /// Moves a list with its first visible row.
    pub fn scroll_with_rows(&mut self, e: u32, to: f64) {
        let x = self.offset(e)[0];
        if self.set_offset(e, [x, to.max(0.)]) {
            self.overscrolled.push(e);
            self.layout_waits = true;
            self.note_scrolled(e);
        }
    }
    fn note_scrolled(&mut self, e: u32) {
        self.queue_spaces(e);
        self.note(e);
        self.note_area(e);
    }
    /// The offset, the view or the content of an area changed. The frame tells its handle after the
    /// layout.
    #[inline(never)]
    pub fn note_area(&mut self, e: u32) {
        self.queue_bars(e);
        if self.area(e).is_some() {
            self.changed_areas.push(e);
        }
    }
    /// Notes a new size of the content. The offset has to wait, because a parent can ask for the
    /// size within a larger limit first, in which nothing would have to scroll.
    #[inline(never)]
    pub fn set_content_size(&mut self, e: u32, content: [f64; 2], view: [f32; 2]) {
        let offset = self.offset(e);
        let Some(area) = self.area_mut(e) else {
            return;
        };
        let is_new = std::mem::replace(&mut area.content, content) != content;
        let most = [0, 1].map(|a| (content[a] - f64::from(view[a])).max(0.));
        let end = area.main();
        if offset[0] > most[0] || offset[1] > most[1] || area.sticks && offset[end] != most[end] {
            self.overscrolled.push(e);
            self.layout_waits = true;
        }
        if is_new {
            self.note(e);
            self.note_area(e);
        }
    }
    /// Keeps the offset of a scroll area within its content, or at the end.
    #[inline(never)]
    pub fn limit_scroll(&mut self, e: u32) {
        if !self.heads[e as usize].kind.scrolls() {
            return;
        }
        let (most, old) = (self.most_scroll(e), self.offset(e));
        let mut to = [0, 1].map(|a| old[a].min(most[a]).max(0.));
        if let Some(area) = self.area(e).filter(|a| a.sticks) {
            to[area.main()] = most[area.main()];
        }
        if self.set_offset(e, to) {
            self.note_scrolled(e);
        }
    }
    /// Decides whether an area goes on to follow its end.
    fn settle_area(&mut self, e: u32) {
        let is_at_end = self.is_at_end(e);
        if let Some(area) = self.area_mut(e) {
            area.sticks = area.spec.stay_at_end && is_at_end;
            area.has_jumped = false;
            area.anchor = None;
        }
    }
    fn is_at_end(&self, e: u32) -> bool {
        // The size of the content is a sum of rounded numbers.
        const SLACK: f64 = 0.5;
        let axis = self.area(e).map_or(1, Area::main);
        self.offset(e)[axis] >= self.most_scroll(e)[axis] - SLACK
    }
    /// Tells the handle of an area where it is.
    fn publish(&self, e: u32) {
        let birth = self.heads[e as usize].birth;
        if let Some(Area { spec, content, .. }) = self.area(e)
            && let Some(ScrollHandle(handle)) = &spec.handle
            && handle.owner.get() == birth
        {
            handle.offset.set(self.offset(e));
            handle.view.set(self.view_of(e));
            handle.content.set(*content);
            handle.is_at_end.set(self.is_at_end(e));
            handle.is_placed.set(true);
        }
    }
    /// Tells the handles of areas that the layout changed, from the one with the number `from`.
    pub fn publish_areas(&self, from: usize) {
        for &e in &self.changed_areas[from..] {
            self.publish(e);
        }
    }
    /// The frame is finished, so jumps are too.
    #[inline]
    pub fn settle_areas(&mut self) {
        if !self.changed_areas.is_empty() {
            self.settle_areas_now();
        }
    }
    #[inline(never)]
    fn settle_areas_now(&mut self) {
        let mut areas = std::mem::take(&mut self.changed_areas);
        for &e in &areas {
            if self.heads[e as usize].kind.scrolls() {
                self.settle_area(e);
            }
        }
        areas.clear();
        self.changed_areas = areas;
    }
    /// An area leaves its handle to others, with its offset.
    pub fn leave_handle(&self, area: &Area, birth: u32) {
        if let Some(ScrollHandle(handle)) = &area.spec.handle
            && handle.owner.get() == birth
        {
            handle.owner.set(0);
            if area.sticks {
                handle.to_end.set(true);
            }
            handle.jumps.changed();
        }
    }
}

impl Window {
    /// Gives an area what the application wrote for it.
    pub(crate) fn set_area(&mut self, e: u32, spec: AreaSpec) {
        let birth = self.tree.heads[e as usize].birth;
        let extra = self.tree.need_extra(e);
        match extra.area_mut() {
            Some(area) => {
                let same = |a: &ScrollHandle, b: &ScrollHandle| Rc::ptr_eq(&a.0, &b.0);
                let is_same = match (&area.spec.handle, &spec.handle) {
                    (Some(a), Some(b)) => same(a, b),
                    (None, None) => true,
                    _ => false,
                };
                let looks = (area.spec.axes, area.spec.bars) != (spec.axes, spec.bars);
                area.sticks &= spec.stay_at_end;
                let old = Area {
                    sticks: area.sticks,
                    spec: std::mem::replace(&mut area.spec, spec),
                    ..Area::default()
                };
                if looks {
                    self.tree.mark_layout(e);
                    self.tree.mark_moved(e);
                    self.tree.queue_spaces(e);
                }
                // One that now stays at the end begins if the end is visible.
                self.tree.note_area(e);
                if !is_same {
                    self.tree.leave_handle(&old, birth);
                    self.follow_handle(e);
                }
            }
            None => {
                let has_handle = spec.handle.is_some();
                extra.own = Some(Box::new(Own::Area(Area::new(spec))));
                if has_handle {
                    self.follow_handle(e);
                }
            }
        }
    }
    /// Lets an area wait for what its handle asks for. It takes the handle in the same frame, when
    /// areas that leave are gone.
    fn follow_handle(&mut self, e: u32) {
        let Some(ScrollHandle(handle)) = self.tree.area(e).and_then(|a| a.spec.handle.clone())
        else {
            return;
        };
        let me = Follower {
            element: e,
            binding: SCROLL,
            window: self.home,
            birth: self.tree.heads[e as usize].birth,
        };
        follow::run(me, Follower::NOBODY, Track::Again, || {
            if handle.jumps.read() {
                request_sweep(handle.clone());
            }
        });
        self.tree.new_areas.push((e, me.birth));
    }
    /// Gives new areas their handles, and inputs their selected range. Areas that these replace are
    /// gone by now. Returns whether there was an input.
    #[inline]
    pub(crate) fn take_handles(&mut self) -> bool {
        !self.tree.new_areas.is_empty() && self.take_handles_now()
    }
    #[inline(never)]
    fn take_handles_now(&mut self) -> bool {
        let mut has_range = false;
        // An input that takes a new range comes a second time, and then agrees.
        while !self.tree.new_areas.is_empty() {
            for (e, birth) in std::mem::take(&mut self.tree.new_areas) {
                if !self.tree.is_live(e, birth) {
                    continue;
                }
                match self.tree.input(e).is_some() {
                    true => {
                        self.sync_range(e);
                        has_range = true;
                    }
                    false => self.jump(e),
                }
            }
        }
        has_range
    }
    /// Takes the handle of an area if it is free, and does what it asks for.
    pub(crate) fn jump(&mut self, e: u32) {
        let birth = self.tree.heads[e as usize].birth;
        let Some(area) = self.tree.area_mut(e) else {
            return;
        };
        let Some(ScrollHandle(handle)) = area.spec.handle.clone() else {
            return;
        };
        if handle.owner.get() == 0 {
            handle.owner.set(birth);
        } else if handle.owner.get() != birth {
            let is_new = !std::mem::replace(&mut area.bars.has_warned, true);
            if cfg!(debug_assertions) && is_new {
                found_mistake(
                    Site::here(),
                    log::Level::Warn,
                    "two scroll areas have the same `ScrollHandle`, so the second one keeps an offset of \
                     its own. A view that is shown twice takes its handle from `ui.keep`",
                );
            }
            return;
        }
        if handle.is_placed.get() {
            area.sticks = handle.to_end.take();
            area.has_jumped = true;
            area.anchor = None;
            self.tree.set_offset(e, handle.offset.get());
            self.tree.light_bars(e);
        }
        self.tree.overscrolled.push(e);
        self.tree.layout_waits = true;
        self.tree.note_scrolled(e);
    }
}

impl<U: AnyUi> Element<'_, U, kinds::Scroll> {
    /// The axes in which it scrolls, by default only up and down.
    ///
    /// The children have no limit along these axes. So text does not wrap in an area that scrolls
    /// sideways, and `fill_width` there means the larger of the view and the content.
    pub fn axes(mut self, axes: ScrollAxes) -> Self {
        self.area().axes = axes;
        self
    }
}
macro_rules! area_methods {
    ($($kind:ident)*) => {$(
        impl<U: AnyUi> Element<'_, U, kinds::$kind> {
            /// How it shows its scroll bars, by default above the content.
            ///
            /// A thumb can be dragged, and a press beside it moves by a page. A bar that does not
            /// show takes no clicks.
            pub fn bars(mut self, bars: ScrollBars) -> Self {
                self.area().bars = bars;
                self
            }
            /// Whether new content keeps the end visible while it is visible, as in a log. An area
            /// that has not scrolled yet starts at the end.
            ///
            /// Scrolling up releases it, and scrolling to the end takes it again.
            pub fn stay_at_end(mut self, stays: bool) -> Self {
                self.area().stay_at_end = stays;
                self
            }
            pub(crate) fn area(&mut self) -> &mut AreaSpec {
                match self.node().own.as_deref_mut() {
                    Some(OwnSpec::Area(spec)) => spec,
                    _ => unreachable!("a scroll area has its own part"),
                }
            }
        }
        impl<V: 'static> Element<'_, Ui<'_, V>, kinds::$kind> {
            /// Lets `handle` tell where the area is, and move it.
            pub fn scroll_handle(mut self, handle: &ScrollHandle) -> Self {
                self.area().handle = Some(handle.clone());
                self
            }
        }
    )*};
}
area_methods!(Scroll List);
