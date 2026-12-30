//! Sources and elements that move to a new state over some time.
//!
//! Springs and timed curves use elapsed time since their start, so the result does not
//! depend on the frames. The clock is that of [`crate::timer`].
//!
//! An opacity and a translation of an element change only its entry in the table of spaces, and
//! nothing of the element is written. A color is written with the element, because the CPU draws
//! everything again when an entry in the table of colors changes.
use crate::{
    scene::{Color, Space},
    settings,
    spaces::space_flag,
    style::Look,
    theme::Theme,
    timer,
    tree::{Kind, NONE, Own, Scope, Tree, What, flag},
    value::{Value, WeakValue},
    view::{AnyUi, Element},
    window::Window,
};
use std::{
    cell::{Cell, RefCell},
    f32::consts::TAU,
    rc::Rc,
    time::Duration,
};

/// A movement ends when this part of its way is left.
const REST: f32 = 1e-3;
/// How long the thread sleeps between two steps if no display asks for frames.
const STEP: Duration = Duration::from_millis(4);

/// How something moves to a new place: like a mass on a spring with a damper.
///
/// A new target in the middle of a movement keeps the speed, so nothing jumps.
///
/// ```
/// use rxui_core::*;
///
/// use std::time::Duration;
///
/// let width = Value::new(100.);
/// width.animate_to(240., Spring::new(Duration::from_millis(300), 1.));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    /// Radians per second, without damping.
    omega: f32,
    /// One is critical. Less swings over the target.
    ratio: f32,
}
impl Default for Spring {
    /// 300 milliseconds, and does not swing over the target.
    fn default() -> Self {
        Self::new(Duration::from_millis(300), 1.)
    }
}
impl Spring {
    /// `response` is about the time until it is there. A `damping` of 1 does not swing over the
    /// target, 0.7 does a little. Sources below 0.1 count as 0.1. Without a response, the target is
    /// reached at once.
    pub fn new(response: Duration, damping: f32) -> Self {
        Self {
            omega: TAU / response.as_secs_f32(),
            ratio: if damping.is_finite() {
                damping.max(0.1)
            } else {
                1.
            },
        }
    }
    /// The way that is left and the speed after some time, for a way and a speed at the start.
    fn after(self, seconds: f32, [way, speed]: [f32; 2]) -> [f32; 2] {
        let (w, z, t) = (self.omega, self.ratio, seconds);
        if !w.is_finite() {
            return [0.; 2];
        }
        if (z - 1.).abs() < 1e-3 {
            let b = speed + w * way;
            let e = (-w * t).exp();
            [(way + b * t) * e, (b - w * (way + b * t)) * e]
        } else if z < 1. {
            let wd = w * (1. - z * z).sqrt();
            let b = (speed + z * w * way) / wd;
            let e = (-z * w * t).exp();
            let (sin, cos) = (wd * t).sin_cos();
            let left = e * (way * cos + b * sin);
            [left, -z * w * left + e * wd * (b * cos - way * sin)]
        } else {
            let root = (z * z - 1.).sqrt();
            let [slow, fast] = [-w * (z - root), -w * (z + root)];
            let b = (speed - slow * way) / (fast - slow);
            let a = way - b;
            let [e, f] = [(slow * t).exp(), (fast * t).exp()];
            [a * e + b * f, a * slow * e + b * fast * f]
        }
    }
}

/// Something with up to four numbers that can move, see [`Value::animate_to`].
///
/// It exists for `f32` and for arrays of two to four of them. A type of an application can have it
/// too, such as a point.
pub trait Animate: Copy + PartialEq + 'static {
    /// The numbers. Those that the type does not have are zero.
    fn parts(self) -> [f32; 4];
    /// Makes one from numbers that can be outside of the start and the target, because a spring can
    /// swing.
    fn from_parts(parts: [f32; 4]) -> Self;
}
impl Animate for f32 {
    fn parts(self) -> [f32; 4] {
        [self, 0., 0., 0.]
    }
    fn from_parts(parts: [f32; 4]) -> Self {
        parts[0]
    }
}
macro_rules! arrays {
    ($($n:literal)*) => {$(
        impl Animate for [f32; $n] {
            fn parts(self) -> [f32; 4] {
                std::array::from_fn(|i| self.get(i).copied().unwrap_or(0.))
            }
            fn from_parts(parts: [f32; 4]) -> Self {
                std::array::from_fn(|i| parts[i])
            }
        }
    )*};
}
arrays!(2 3 4);

/// A timing curve from (0, 0) to (1, 1). Use it with [`Value::animate_over`],
/// [`Element::transition_over`] or sample it directly for a timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Easing([f32; 4]);

impl Easing {
    /// Constant speed.
    pub const LINEAR: Self = Self([0., 0., 1., 1.]);
    /// Starts slowly.
    pub const EASE_IN: Self = Self([0.42, 0., 1., 1.]);
    /// Ends slowly.
    pub const EASE_OUT: Self = Self([0., 0., 0.58, 1.]);
    /// Starts and ends slowly.
    pub const EASE_IN_OUT: Self = Self([0.42, 0., 0.58, 1.]);

    /// CSS cubic Bézier control points. Both time coordinates must lie in
    /// `0..=1` and all coordinates must be finite. The output may overshoot.
    pub fn cubic_bezier([x1, y1]: [f32; 2], [x2, y2]: [f32; 2]) -> Option<Self> {
        ((0. ..=1.).contains(&x1) && (0. ..=1.).contains(&x2) && y1.is_finite() && y2.is_finite())
            .then_some(Self([x1, y1, x2, y2]))
    }

    /// Samples at a fraction of the duration. Times outside the interval
    /// give the nearest endpoint. A NaN gives the starting value.
    pub fn sample(self, progress: f32) -> f32 {
        if progress.is_nan() {
            return 0.;
        }
        let x = progress.clamp(0., 1.);
        let [a, b, c, d] = self.0.map(f64::from);
        if x == 0. || x == 1. || (a == b && c == d) {
            return x;
        }
        // Invert the time coordinate. Keep a bracket for flat tangents,
        // including the stationary point of cubic-bezier(1, y1, 0, y2).
        let x = f64::from(x);
        let (mut low, mut high) = (0., 1.);
        let mut t = x;
        for _ in 0..32 {
            let u = 1. - t;
            let error = 3. * u * t * (a * u + c * t) + t * t * t - x;
            if error == 0. {
                break;
            }
            if error > 0. {
                high = t;
            } else {
                low = t;
            }
            let slope = 3. * (a * u * u + 2. * (c - a) * u * t + (1. - c) * t * t);
            let next = t - error / slope;
            if (next - t).abs() < 1e-10 {
                break;
            }
            t = if next > low && next < high {
                next
            } else {
                (low + high) * 0.5
            };
        }
        let u = 1. - t;
        (3. * u * t * (b * u + d * t) + t * t * t) as f32
    }

    /// Samples elapsed time. A zero duration finishes immediately.
    pub fn at(self, elapsed: Duration, duration: Duration) -> f32 {
        if elapsed >= duration {
            1.
        } else {
            self.sample(elapsed.div_duration_f64(duration) as f32)
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Timing {
    Spring(Spring),
    Timed(Duration, Easing),
}
impl Default for Timing {
    fn default() -> Self {
        Self::Spring(Spring::default())
    }
}
impl Timing {
    fn immediate(self) -> bool {
        matches!(self, Self::Timed(Duration::ZERO, _))
    }
}

/// A movement of four numbers.
#[derive(Clone, Copy, Debug)]
struct Movement {
    timing: Timing,
    target: [f32; 4],
    /// The way that was left at the start, and the speed.
    start: [[f32; 2]; 4],
    /// Less than this is no movement any more.
    rest: [f32; 4],
    since: Duration,
}
impl Movement {
    fn new(from: [f32; 4], target: [f32; 4], timing: Timing) -> Self {
        let mut new = Self {
            timing,
            target: from,
            start: [[0.; 2]; 4],
            rest: [0.; 4],
            since: timer::now(),
        };
        new.turn_to(target, timing);
        new
    }
    fn at(&self, now: Duration) -> [[f32; 2]; 4] {
        let elapsed = now.saturating_sub(self.since);
        match self.timing {
            Timing::Spring(spring) => self
                .start
                .map(|start| spring.after(elapsed.as_secs_f32(), start)),
            Timing::Timed(duration, curve) => {
                let remaining = 1. - curve.at(elapsed, duration);
                self.start.map(|[way, _]| [way * remaining, 0.])
            }
        }
    }
    /// The numbers now, and whether they are there.
    fn step(&self, now: Duration) -> ([f32; 4], bool) {
        let left = self.at(now);
        let is_over = match self.timing {
            Timing::Spring(spring) => (0..4).all(|i| {
                let [way, speed] = left[i];
                way.abs() + (speed / spring.omega).abs() <= self.rest[i]
            }),
            Timing::Timed(duration, _) => now.saturating_sub(self.since) >= duration,
        };
        match is_over || is_reduced() {
            true => (self.target, true),
            false => (std::array::from_fn(|i| self.target[i] + left[i][0]), false),
        }
    }
    /// Goes to another target from where it is now. Springs also inherit speed.
    fn turn_to(&mut self, target: [f32; 4], timing: Timing) {
        let now = timer::now();
        let left = self.at(now);
        self.start = std::array::from_fn(|i| [self.target[i] + left[i][0] - target[i], left[i][1]]);
        if let Timing::Spring(spring) = timing {
            self.rest = self
                .start
                .map(|[way, speed]| (way.abs() + (speed / spring.omega).abs()) * REST);
        }
        (self.target, self.timing, self.since) = (target, timing, now);
    }
}

thread_local! {
    /// The values that move.
    static VALUES: RefCell<Vec<Rc<dyn Step>>> = const { RefCell::new(Vec::new()) };
    /// Whether there are such values. Each frame asks, and this has no destructor to look after.
    static ANY: Cell<bool> = const { Cell::new(false) };
    /// When they moved last.
    static STEPPED: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}
/// With this, everything that would move is at its target at once.
fn is_reduced() -> bool {
    settings::reduces_motion()
}
/// Something that moves with the clock of the thread.
trait Step {
    /// Returns whether it goes on.
    fn step(&self, now: Duration) -> bool;
    fn is_of(&self, value: *const ()) -> bool;
    fn turn_to(&self, target: [f32; 4], timing: Timing) -> bool;
}
struct ValueMovement<T> {
    value: WeakValue<T>,
    movement: Cell<Movement>,
    /// What it wrote last. If the value differs, somebody else has set it.
    last: Cell<T>,
}
impl<T: Animate> Step for ValueMovement<T> {
    fn step(&self, now: Duration) -> bool {
        let Some(value) = self.value.upgrade() else {
            return false;
        };
        if value.now() != self.last.get() {
            return false;
        }
        let (parts, is_over) = self.movement.get().step(now);
        let new = T::from_parts(parts);
        self.last.set(new);
        value.set(new);
        !is_over
    }
    fn is_of(&self, value: *const ()) -> bool {
        self.value.address() == value
    }
    fn turn_to(&self, target: [f32; 4], timing: Timing) -> bool {
        let is_own = (self.value.upgrade()).is_some_and(|value| value.now() == self.last.get());
        if is_own {
            let mut movement = self.movement.get();
            movement.turn_to(target, timing);
            self.movement.set(movement);
        }
        is_own
    }
}
impl<T: Animate> Value<T> {
    /// Moves the value to `target` over the next frames. Until then, [`Self::get`] returns where it is.
    ///
    /// Another call in the middle turns to the new target with the same speed. [`Self::set`] ends the
    /// movement. The followers run in each frame. For an opacity or a translation this is one
    /// binding and one entry in a table. For a width it is a layout.
    pub fn animate_to(&self, target: T, spring: Spring) {
        self.animate(target, Timing::Spring(spring));
    }

    /// Moves from the current position to `target` over a fixed duration.
    /// Retargeting restarts the curve. A zero duration or reduced motion
    /// applies the target immediately. [`Self::set`] cancels a movement.
    pub fn animate_over(&self, target: T, duration: Duration, easing: Easing) {
        self.animate(target, Timing::Timed(duration, easing));
    }

    fn animate(&self, target: T, timing: Timing) {
        let now = self.now();
        let address = self.address();
        if timing.immediate() || is_reduced() {
            change_values(|all| all.retain(|m| !m.is_of(address)));
            return self.set(target);
        }
        let known = VALUES.with_borrow(|all| all.iter().find(|m| m.is_of(address)).cloned());
        if known.is_some_and(|known| known.turn_to(target.parts(), timing)) {
            return;
        }
        change_values(|all| all.retain(|m| !m.is_of(address)));
        if now == target {
            return self.set(target);
        }
        let new: Rc<dyn Step> = Rc::new(ValueMovement {
            value: self.downgrade(),
            movement: Cell::new(Movement::new(now.parts(), target.parts(), timing)),
            last: Cell::new(now),
        });
        change_values(|all| {
            if all.is_empty() {
                STEPPED.set(timer::now());
            }
            all.push(new);
        });
        #[cfg(target_arch = "wasm32")]
        crate::value::wake();
    }
}
fn change_values(change: impl FnOnce(&mut Vec<Rc<dyn Step>>)) {
    VALUES.with_borrow_mut(|all| {
        change(all);
        ANY.set(!all.is_empty());
    });
}
/// Whether time has passed for values that move.
#[inline]
pub(crate) fn is_due() -> bool {
    ANY.get() && timer::now() > STEPPED.get()
}
/// When the values have to move again. One that is due already waits for a frame.
pub(crate) fn next() -> Option<Duration> {
    let is_waiting = ANY.get() && !is_due();
    is_waiting.then(|| STEPPED.get() + STEP)
}
/// Moves all values to where they are now.
#[inline]
pub(crate) fn step_values() {
    if is_due() {
        move_values();
    }
}
#[cold]
#[inline(never)]
fn move_values() {
    let now = timer::now();
    STEPPED.set(now);
    let all = VALUES.with_borrow(Vec::clone);
    let over: Vec<_> = all.iter().filter(|m| !m.step(now)).collect();
    if !over.is_empty() {
        change_values(|all| all.retain(|m| !over.iter().any(|o| Rc::ptr_eq(o, m))));
    }
}

/// How an element looks before it enters or after it left, see [`Element::enter_from`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    opacity: f32,
    translate: [f32; 2],
}
impl Pose {
    /// Invisible, at its place.
    pub const FADED: Self = Self {
        opacity: 0.,
        translate: [0.; 2],
    };
    /// At another place, by a distance in logical pixels. Alone, this does not fade.
    pub const fn offset(by: [f32; 2]) -> Self {
        Self {
            opacity: 1.,
            translate: by,
        }
    }
    /// The same at another place, as in `Pose::FADED.with_offset([0., 8.])`.
    pub const fn with_offset(self, by: [f32; 2]) -> Self {
        Self {
            translate: by,
            ..self
        }
    }
}
/// The movements that an element wants.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Motion {
    transition: Option<Timing>,
    enter: Option<Pose>,
    exit: Option<Pose>,
}
impl Motion {
    fn timing(&self) -> Timing {
        self.transition.unwrap_or_default()
    }
}
impl<U: AnyUi, K> Element<'_, U, K> {
    /// Moves the element to a new look instead of changing it at once: its opacity, its translation,
    /// its background, its border color, the color of its text, and how pale it is while it is
    /// disabled.
    ///
    /// The view still sets the new value directly. This is only the picture, so the pointer and assistive
    /// technology work with the new state. Sizes do not take part. For those, use
    /// [`Value::animate_to`], which lays out in each frame.
    pub fn transition(mut self, spring: Spring) -> Self {
        self.motion().transition = Some(Timing::Spring(spring));
        self
    }
    /// Like [`Self::transition`] with a fixed duration and timing curve.
    /// This also controls [`Self::enter_from`] and [`Self::exit_to`].
    pub fn transition_over(mut self, duration: Duration, easing: Easing) -> Self {
        self.motion().transition = Some(Timing::Timed(duration, easing));
        self
    }
    /// How the element looks before it appears. It moves from there to its own look, with the chosen
    /// transition or the default spring.
    ///
    /// This is for the outermost elements in a [`Ui::when`](crate::Ui::when), a part or a row of
    /// [`Ui::each`](crate::Ui::each). It does nothing if what is around the element appears at the
    /// same time. The rows of [`Ui::list`](crate::Ui::list) and popups have none either.
    pub fn enter_from(mut self, pose: Pose) -> Self {
        self.motion().enter = Some(pose);
        self.node().style.look.grouped = 1;
        self
    }
    /// How the element looks when it is gone, for the same elements as [`Self::enter_from`].
    ///
    /// The element itself ends at once: others take its place, its state goes, and `on_unmount`
    /// runs. A picture of it moves to the pose, above the rest of the window. Videos in it are
    /// not in the picture. If the window changes its size, the picture goes too.
    pub fn exit_to(mut self, pose: Pose) -> Self {
        self.motion().exit = Some(pose);
        self.node().style.look.grouped = 1;
        self
    }
    fn motion(&mut self) -> &mut Motion {
        let references = self.node().references.get_or_insert_default();
        Rc::make_mut(references.motion.get_or_insert_default())
    }
}

/// What moves of an element now.
#[derive(Debug)]
pub(crate) struct Running {
    birth: u32,
    /// Opacity and translation.
    pose: Option<Movement>,
    /// Where the pose is now.
    shown: [f32; 4],
    /// Background, border and text.
    colors: [Option<Tint>; 3],
    /// Set for a picture of an element that is gone.
    left: Option<Left>,
}
#[derive(Clone, Copy, Debug)]
struct Tint {
    /// Before the first step, which knows the colors of the theme.
    from: Color,
    since: Duration,
    movement: Option<Movement>,
    shown: Color,
}
/// Where the element was: the space around it, and the place in that.
#[derive(Clone, Copy, Debug)]
struct Left {
    around: Space,
    at: [f32; 2],
}
/// The parts of [`Running::colors`].
pub(crate) const BACKGROUND: usize = 0;
pub(crate) const BORDER: usize = 1;
pub(crate) const TEXT: usize = 2;
fn paints(look: &Look) -> [Color; 3] {
    [look.background, look.border_color, look.color]
}
fn pose_of(look: &Look, theme: &Theme) -> [f32; 4] {
    [
        look.shown_opacity(theme),
        look.translate[0],
        look.translate[1],
        0.,
    ]
}
/// Premultiplied, so that a color comes from nothing without passing through black.
fn mixable(paint: Color, theme: &[[f32; 4]]) -> [f32; 4] {
    let [r, g, b, a] = paint.straight(theme);
    [r * a, g * a, b * a, a]
}
fn paint_of([r, g, b, a]: [f32; 4]) -> Color {
    let a = a.clamp(0., 1.);
    let part = |v: f32| match a > 0. {
        true => (v / a).clamp(0., 1.) * 255.,
        false => 0.,
    };
    let [r, g, b] = [r, g, b].map(|v| part(v).round() as u8);
    Color::rgba(r, g, b, (a * 255.).round() as u8)
}

impl Running {
    fn new(birth: u32, shown: [f32; 4]) -> Self {
        Self {
            birth,
            pose: None,
            shown,
            colors: [None; 3],
            left: None,
        }
    }
    fn is_over(&self) -> bool {
        self.pose.is_none() && self.colors.iter().all(Option::is_none)
    }
}
impl Tree {
    /// Opacity and translation that an element shows, and whether it can come from anywhere.
    #[inline]
    pub(crate) fn shown_pose(&self, e: u32, look: &Look) -> (f32, [f32; 2], bool) {
        if !self.running.is_empty()
            && let Some(running) = self.running.get(&e)
            && let Some(movement) = &running.pose
        {
            let [opacity, x, y, _] = running.shown;
            let moves = movement.start[1][0] != 0. || movement.start[2][0] != 0.;
            let is_free = moves || look.translate != [0.; 2] || running.left.is_some();
            return (opacity.clamp(0., 1.), [x, y], is_free);
        }
        (
            look.shown_opacity(&self.theme),
            look.translate,
            look.translate != [0.; 2],
        )
    }
    /// The space around a picture of an element that is gone, and its place there.
    #[inline]
    pub(crate) fn left_at(&self, e: u32) -> Option<(Space, [f32; 2])> {
        if self.running.is_empty() {
            return None;
        }
        let left = self.running.get(&e)?.left?;
        Some((left.around, left.at))
    }
    /// The color that an element shows instead of `paint` while it changes.
    #[inline]
    pub(crate) fn has_colors_in_motion(&self) -> bool {
        !self.running.is_empty()
    }
    pub(crate) fn shown_color(&self, e: u32, part: usize, paint: Color) -> Color {
        match self.running.is_empty() {
            true => paint,
            false => self.moving_color(e, part, paint),
        }
    }
    #[cold]
    #[inline(never)]
    fn moving_color(&self, e: u32, part: usize, paint: Color) -> Color {
        let tint = self.running.get(&e).and_then(|r| r.colors[part]);
        tint.map_or(paint, |tint| tint.shown)
    }
    /// An element with a transition gets another look.
    #[cold]
    #[inline(never)]
    pub(crate) fn note_look(&mut self, e: u32, before: &Look, after: &Look) {
        let Some(timing) = self.motions.get(&e).and_then(|m| m.transition) else {
            return;
        };
        let (from, to) = (pose_of(before, &self.theme), pose_of(after, &self.theme));
        let colors = [paints(before), paints(after)];
        // What nobody sees does not move.
        if timing.immediate()
            || is_reduced()
            || from == to && colors[0] == colors[1]
            || !self.has(e, flag::WRITTEN)
            || !self.is_here(e)
        {
            return;
        }
        let birth = self.heads[e as usize].birth;
        let running = (self.running.entry(e)).or_insert_with(|| Running::new(birth, from));
        if from != to {
            match &mut running.pose {
                Some(movement) => movement.turn_to(to, timing),
                None => running.pose = Some(Movement::new(from, to, timing)),
            }
        }
        for (part, tint) in running.colors.iter_mut().enumerate() {
            let [from, to] = [colors[0][part], colors[1][part]];
            if from == to {
                continue;
            }
            let from = tint.map_or(from, |tint| tint.shown);
            // The first step finds the colors.
            *tint = Some(Tint {
                from,
                since: timer::now(),
                movement: None,
                shown: from,
            });
        }
    }
    /// An element appeared in something that was there before.
    #[cold]
    #[inline(never)]
    pub(crate) fn note_enter(&mut self, e: u32) {
        let Some((pose, timing)) =
            (self.motions.get(&e)).and_then(|motion| Some((motion.enter?, motion.timing())))
        else {
            return;
        };
        let parent = self.links[e as usize].parent;
        if timing.immediate()
            || is_reduced()
            || self.has(parent, flag::FRESH)
            || !self.is_here(parent)
        {
            return;
        }
        let head = &self.heads[e as usize];
        let look = &self.styles.get(head.style).look;
        let mut running = Running::new(head.birth, pose_of(look, &self.theme));
        let [opacity, x, y, _] = running.shown;
        let [dx, dy] = pose.translate;
        let from = [opacity * pose.opacity, x + dx, y + dy, 0.];
        running.pose = Some(Movement::new(from, running.shown, timing));
        running.shown = from;
        self.running.insert(e, running);
        self.queue_spaces(e);
    }
    /// Leaves a picture of an element that is about to go, if it wants that.
    #[cold]
    #[inline(never)]
    pub(crate) fn note_exit(&mut self, e: u32) {
        let Some((pose, timing)) =
            (self.motions.get(&e)).and_then(|motion| Some((motion.exit?, motion.timing())))
        else {
            return;
        };
        let parent = self.links[e as usize].parent;
        let is_shown = self.has(e, flag::WRITTEN) && !self.has(e, flag::FRESH);
        if timing.immediate() || is_reduced() || !is_shown || !self.is_here(parent) {
            return;
        }
        let (space, at) = self.outer(e);
        let around = self.scene.table.spaces[space as usize];
        let (opacity, [x, y], _) = self.shown_pose(e, &self.style(e).look);
        // It stays above what it was in, and below the popups in front of that.
        let next = match self.popup_around(e) {
            Some(popup) => self.links[popup as usize].next,
            None => self.links[self.layer as usize].first,
        };
        let copy = self.copy_picture(e);
        let mut style = *self.style(copy);
        style.look.focusable |= Look::NO_POINTER;
        self.set_style(copy, &style);
        let [dx, dy] = pose.translate;
        let from = [opacity, x, y, 0.];
        let to = [opacity * pose.opacity, x + dx, y + dy, 0.];
        let mut running = Running::new(self.heads[copy as usize].birth, from);
        running.pose = Some(Movement::new(from, to, timing));
        running.left = Some(Left { around, at });
        self.running.insert(copy, running);
        self.enter(copy, self.layer, next);
        self.queue_spaces(copy);
    }
    /// Makes elements that look the same and do nothing.
    fn copy_picture(&mut self, e: u32) -> u32 {
        let i = e as usize;
        let mut style = *self.style(e);
        (style.look.opacity, style.look.translate, _) = self.shown_pose(e, &style.look);
        style.look.disabled = 0;
        style.look.background = self.shown_color(e, BACKGROUND, style.look.background);
        style.look.border_color = self.shown_color(e, BORDER, style.look.border_color);
        style.look.color = self.text_color(e, &style.look);
        if self.heads[i].kind == Kind::Label {
            style.look.changes |= Look::TEXT_COLOR;
        }
        // The host shows a video in one place only.
        let kind = match self.heads[i].kind {
            Kind::Video => Kind::Stack,
            kind => kind,
        };
        let style = self.styles.add(&style);
        let copy = self.create(kind, style, self.texts[i].clone());
        self.geometry[copy as usize] = self.geometry[i];
        self.heads[copy as usize].flags |= self.heads[i].flags & flag::OVERFLOW;
        self.heads[copy as usize].spaces |= self.heads[i].spaces & space_flag::FAR_OUT;
        if let Some(old) = self.extra(e) {
            let (scroll, rows) = (old.scroll, old.rows);
            let own = old.own.as_deref().map(|own| match own {
                Own::Input(input) => Own::Input(input.picture()),
                Own::Area(area) => Own::Area(area.picture()),
            });
            let drawing = old.scope.as_ref().and_then(|scope| match &scope.what {
                What::Canvas(_, drawing) => Some((drawing.clone(), scope.site)),
                _ => None,
            });
            let extra = self.need_extra(copy);
            (extra.scroll, extra.rows) = (scroll, rows);
            let has_input = matches!(own, Some(Own::Input(_)));
            extra.own = own.map(Box::new);
            extra.scope = drawing.map(|(drawing, site)| {
                let what = What::Canvas(Rc::new(|_| ()), drawing);
                Box::new(Scope::new(what, site))
            });
            if has_input {
                self.touch_input(copy, true);
            }
        }
        let mut child = self.links[i].first;
        while child != NONE {
            let inside = self.copy_picture(child);
            self.link(inside, copy, NONE);
            child = self.links[child as usize].next;
        }
        copy
    }
    /// Whether this is only a picture of an element that is gone.
    pub(crate) fn has_left(&self, e: u32) -> bool {
        !self.running.is_empty() && self.running.get(&e).is_some_and(|r| r.left.is_some())
    }
    /// Removes the pictures of elements that are gone.
    pub(crate) fn drop_pictures(&mut self) {
        let left = self.running.iter().filter(|r| r.1.left.is_some());
        let left: Vec<_> = left.map(|r| *r.0).collect();
        for e in left {
            self.remove(e);
        }
    }
}
impl Window {
    /// Whether time has passed for elements that move.
    pub(crate) fn has_motion(&self) -> bool {
        !self.tree.running.is_empty() && timer::now() > self.moved_at
    }
    /// When an element has to move again, for a host without a display that asks for frames. An
    /// element that is due already waits for the frame. For values, see [`next`].
    pub(crate) fn moves_at(&self) -> Option<Duration> {
        let is_waiting = !self.tree.running.is_empty() && !self.has_motion();
        is_waiting.then(|| self.moved_at + STEP)
    }
    /// Moves all elements to where they are now.
    #[inline]
    pub(crate) fn step_motion(&mut self) {
        if !self.tree.running.is_empty() {
            self.move_elements(timer::now());
        }
    }
    #[cold]
    #[inline(never)]
    fn move_elements(&mut self, now: Duration) {
        self.moved_at = now;
        let theme = &self.colors;
        let mut all = std::mem::take(&mut self.tree.running);
        let mut over = Vec::new();
        for (&e, running) in &mut all {
            let tree = &mut self.tree;
            // It can be gone, or be in another window.
            if !tree.is_live(e, running.birth) || !tree.is_here(e) {
                over.push(e);
                continue;
            }
            if let Some(movement) = &running.pose {
                let (shown, is_over) = movement.step(now);
                if is_over {
                    running.pose = None;
                }
                if shown != running.shown || is_over {
                    running.shown = shown;
                    tree.queue_spaces(e);
                }
            }
            let changes_text = running.colors[TEXT].is_some();
            let targets = paints(&tree.style(e).look);
            let mut differs = false;
            for (tint, target) in running.colors.iter_mut().zip(targets) {
                let Some(moving) = tint else {
                    continue;
                };
                let timing = tree.motions.get(&e).map(|m| m.timing());
                let movement = *moving.movement.get_or_insert_with(|| {
                    let [from, to] = [moving.from, target].map(|paint| mixable(paint, theme));
                    Movement {
                        since: moving.since,
                        ..Movement::new(from, to, timing.unwrap_or_default())
                    }
                });
                let (shown, is_over) = movement.step(now);
                let shown = if is_over { target } else { paint_of(shown) };
                differs |= shown != moving.shown;
                moving.shown = shown;
                if is_over {
                    *tint = None;
                }
            }
            if differs {
                tree.mark_paint(e);
                if changes_text {
                    tree.paint_inherited(e);
                }
            }
            if running.is_over() {
                over.push(e);
            }
        }
        let mut gone = Vec::new();
        for e in over {
            if let Some(running) = all.remove(&e)
                && running.left.is_some()
                && self.tree.is_live(e, running.birth)
            {
                gone.push(e);
            }
        }
        self.tree.running = all;
        for e in gone {
            self.tree.remove(e);
        }
    }
}
