//! Runs commands on the thread of a connection. It sends short jobs to the UI thread and
//! does all waiting itself, so a slow command or client never holds a frame.
use super::{
    actions::{self, Access, Area, Recorded},
    geometry::Spot,
    inspect::round,
    keys,
    protocol::{
        Command, Element, Failure, Frames, Request, Sample, ScrollState, ScrollTo, Source, VERSION,
    },
    select::Target,
};
use crate::{PointerButton, WindowId};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

/// Longest wait for the UI thread to run one job.
const PATIENCE: Duration = Duration::from_secs(10);
/// Time between two events of one motion.
const STEP: Duration = Duration::from_micros(8_333);
/// Characters typed in one job.
const TYPED: usize = 16;

type Work = dyn FnOnce(&mut dyn Access) + Send;
pub(super) struct Job {
    pub(super) work: Box<Work>,
    /// Nobody waits for the result any more.
    pub(super) expires: Instant,
}
/// Reaches the UI thread from a connection.
#[derive(Clone)]
pub(super) struct Remote {
    pub(super) jobs: mpsc::Sender<Job>,
    /// Returns whether the event loop still runs.
    pub(super) wake: Arc<dyn Fn() -> bool + Send + Sync>,
}
/// Reply, and bytes that follow it.
pub(super) type Answer = (Value, Vec<u8>);

fn value(reply: impl Serialize) -> Result<Value, Failure> {
    serde_json::to_value(reply).map_err(|error| Failure::new("failed", error.to_string()))
}
impl Remote {
    fn run<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut dyn Access) -> Result<R, Failure> + Send + 'static,
    ) -> Result<R, Failure> {
        let (reply, result) = mpsc::sync_channel(1);
        let job = Job {
            work: Box::new(move |access| drop(reply.send(work(access)))),
            expires: Instant::now() + PATIENCE,
        };
        let exited = || Failure::new("exited", "the application is closing");
        self.jobs.send(job).map_err(|_| exited())?;
        if !(self.wake)() {
            return Err(exited());
        }
        result.recv_timeout(PATIENCE).map_err(|error| match error {
            mpsc::RecvTimeoutError::Disconnected => exited(),
            mpsc::RecvTimeoutError::Timeout => Failure::new(
                "not-responding",
                format!("the application did not respond within {PATIENCE:?}"),
            ),
        })?
    }
    pub(super) fn answer(&self, request: Request) -> Result<Answer, Failure> {
        let number = request.window;
        if let Command::Windows {} = request.command {
            let windows = self.run(|access| Ok(actions::windows(access)))?;
            let app = std::env::current_exe().ok();
            let app = app.as_ref().and_then(|path| path.file_stem());
            let app = app.map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            let reply = json!({
                "app": app,
                "pid": std::process::id(),
                "protocol": VERSION,
                "windows": value(windows)?,
            });
            return Ok((reply, Vec::new()));
        }
        if let Command::Wait { seconds, tasks } = request.command {
            let window = match number {
                Some(_) => Some(self.run(move |access| actions::window(access, number))?),
                None => None,
            };
            let reply = self.wait(window, Duration::from_secs_f64(seconds), tasks)?;
            return Ok((reply, Vec::new()));
        }
        if let Command::Values { name } = request.command {
            let values = self.run(|_| Ok(super::sources()))?;
            let values = (values.into_iter().map(Source::from))
                .filter(|value| name.as_deref().is_none_or(|name| value.has(name)));
            return Ok((value(values.collect::<Vec<_>>())?, Vec::new()));
        }
        let window = self.run(move |access| actions::window(access, number))?;
        if let Command::Screenshot { element } = request.command {
            return self.screenshot(window, element);
        }
        let reply = self.command(window, request.command)?;
        Ok((reply, Vec::new()))
    }
    fn command(&self, window: WindowId, command: Command) -> Result<Value, Failure> {
        match command {
            Command::Windows {}
            | Command::Wait { .. }
            | Command::Screenshot { .. }
            | Command::Values { .. } => {
                unreachable!("answered before a window is chosen")
            }
            Command::Tree {
                element,
                all,
                values,
            } => {
                self.settle(window)?;
                value(self.run(move |access| {
                    actions::tree(access, window, element.as_deref(), all, values)
                })?)
            }
            Command::Inspect { element, values } => {
                self.settle(window)?;
                self.run(move |access| value(actions::details(access, window, &element, values)?))
            }
            Command::Why { element, values } => {
                self.settle(window)?;
                self.run(move |access| value(actions::why(access, window, &element, values)?))
            }
            Command::Problems {} => {
                self.settle(window)?;
                value(self.run(move |access| actions::problems(access, window))?)
            }
            Command::Click {
                element,
                button,
                count,
            } => {
                self.settle(window)?;
                spot(
                    &self.run(move |access| {
                        actions::click(access, window, &element, button, count)
                    })?,
                )
            }
            Command::Type { text, into, clear } => self.type_text(window, &text, into, clear),
            Command::Key { keys } => {
                let presses = keys::parse(&keys)?;
                self.settle(window)?;
                for press in presses {
                    self.run(move |access| actions::press(access, window, &[press]))?;
                    self.settle(window)?;
                }
                Ok(json!({}))
            }
            Command::Scroll {
                element,
                by,
                to,
                seconds,
                frames,
            } => {
                let seconds = Duration::from_secs_f64(seconds);
                self.measured(window, frames, |measure| {
                    self.scroll(window, element, by, to, seconds, measure)
                })
            }
            Command::Drag {
                element,
                to,
                by,
                seconds,
                frames,
            } => {
                let seconds = Duration::from_secs_f64(seconds);
                self.measured(window, frames, |measure| {
                    self.drag(window, element, to, by, seconds, measure)
                })
            }
            Command::Resize { width, height } => self.resize(window, [width, height]),
            Command::Frames { seconds, all } => match seconds {
                None => {
                    let recorded =
                        self.run(move |access| actions::frames(access, window, 0, false))?;
                    let recent = recorded.frames.len().saturating_sub(RECENT);
                    let frames = &recorded.frames[recent..];
                    value(Frames::new(frames, recorded.interval, None, all))
                }
                Some(seconds) => {
                    let measure = Measure::during(self, window, seconds, false)?;
                    value(measure.finish(all))
                }
            },
            Command::Updates { seconds } => {
                let frames = match seconds {
                    None => {
                        let mut all =
                            self.run(move |access| actions::frames(access, window, 0, true))?;
                        let old = all.frames.len().saturating_sub(UPDATES);
                        all.frames.split_off(old)
                    }
                    Some(seconds) => Measure::during(self, window, seconds, true)?.frames,
                };
                let updates: Vec<_> = frames.into_iter().filter_map(|f| f.update).collect();
                value(updates)
            }
        }
    }

    /// Lets the window show what happened so far, so that a command sees it. An animation without
    /// an end holds nothing up for long.
    fn settle(&self, window: WindowId) -> Result<(), Failure> {
        let until = Instant::now() + SETTLE;
        while !self.run(move |access| actions::settle(access, window))? && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(4));
        }
        Ok(())
    }
    fn wait(
        &self,
        window: Option<WindowId>,
        timeout: Duration,
        tasks: bool,
    ) -> Result<Value, Failure> {
        let started = Instant::now();
        // Since when a window asks for each frame.
        let mut busy: Vec<(u64, Instant)> = Vec::new();
        loop {
            let mut pending = self.run(move |access| actions::pending(access, window))?;
            let now = Instant::now();
            busy.retain(|(id, _)| pending.busy.contains(id));
            for id in &pending.busy {
                if !busy.iter().any(|(known, _)| known == id) {
                    busy.push((*id, now));
                }
            }
            let is_endless = |id: u64| busy.iter().any(|b| b.0 == id && now - b.1 >= ENDLESS);
            (pending.what).retain(|(id, _)| !id.is_some_and(is_endless));
            let endless: Vec<_> = (pending.busy.iter().copied())
                .filter(|id| is_endless(*id))
                .collect();
            if tasks && pending.tasks > 0 {
                let plural = if pending.tasks == 1 { "" } else { "s" };
                let tasks = format!("{} background task{plural}", pending.tasks);
                pending.what.push((None, tasks));
            }
            if pending.what.is_empty() {
                return Ok(json!({
                    "seconds": (started.elapsed().as_secs_f64() * 1e3).round() / 1e3,
                    "running_tasks": pending.tasks,
                    "endless_animations": endless,
                }));
            }
            if started.elapsed() >= timeout {
                let what: Vec<_> = pending.what.into_iter().map(|(_, what)| what).collect();
                let what = what.join("; ");
                let message = format!("still pending after {timeout:?}: {what}");
                return Err(Failure::new("timeout", message));
            }
            std::thread::sleep(Duration::from_millis(16));
        }
    }

    fn screenshot(&self, window: WindowId, element: Option<String>) -> Result<Answer, Failure> {
        self.settle(window)?;
        let shot =
            self.run(move |access| actions::screenshot(access, window, element.as_deref()))?;
        let [left, top, right, bottom] = shot.crop;
        let rows = (shot.pixels)
            .chunks_exact(shot.width * 4)
            .skip(top)
            .take(bottom - top);
        let mut cropped = Vec::with_capacity((right - left) * (bottom - top) * 4);
        for row in rows {
            cropped.extend_from_slice(&row[left * 4..right * 4]);
        }
        straight_alpha(&mut cropped);
        let reply = json!({
            "width": right - left,
            "height": bottom - top,
            "scale": shot.scale,
            // RGBA, 8 bits each, from the top left.
            "bytes": cropped.len(),
        });
        Ok((reply, cropped))
    }

    fn type_text(
        &self,
        window: WindowId,
        text: &str,
        into: Option<String>,
        clear: bool,
    ) -> Result<Value, Failure> {
        let mut reply = json!({});
        self.settle(window)?;
        if let Some(into) = into {
            let clicked = self
                .run(move |access| actions::click(access, window, &into, Default::default(), 1))?;
            reply = spot(&clicked)?;
            self.settle(window)?;
        }
        self.run(move |access| {
            actions::require_text_focus(access, window)?;
            if clear {
                let mut all = keys::character('a');
                all.modifiers = keys::PRIMARY;
                all.text = None;
                let delete = keys::parse("backspace")?.remove(0);
                actions::press(access, window, &[all, delete])?;
            }
            Ok(())
        })?;
        let presses: Vec<_> = text.chars().map(keys::character).collect();
        for part in presses.chunks(TYPED) {
            let part = part.to_vec();
            self.run(move |access| actions::press(access, window, &part))?;
        }
        reply["characters"] = presses.len().into();
        Ok(reply)
    }

    fn scroll(
        &self,
        window: WindowId,
        element: Option<String>,
        by: Option<[f32; 2]>,
        to: Option<ScrollTo>,
        time: Duration,
        measure: &mut Option<Measure>,
    ) -> Result<Value, Failure> {
        self.settle(window)?;
        if to == Some(ScrollTo::Element) {
            let Some(element) = element else {
                return Err(Failure::invalid("name the element to scroll into view"));
            };
            return self.scroll_into_view(window, element);
        }
        let axes = match (by, to) {
            (Some(by), _) => by.map(|distance| distance != 0.),
            (_, Some(ScrollTo::Left | ScrollTo::Right)) => [true, false],
            _ => [false, true],
        };
        let area =
            self.run(move |access| actions::scroll_area(access, window, element.as_deref(), axes))?;
        let left = move |offset: [f32; 2], range: [f32; 2]| match (by, to) {
            (Some(by), _) => by,
            (_, Some(ScrollTo::Left)) => [-offset[0], 0.],
            (_, Some(ScrollTo::Right)) => [range[0] - offset[0], 0.],
            (_, Some(ScrollTo::Top)) => [0., -offset[1]],
            _ => [0., range[1] - offset[1]],
        };
        let distance = left(area.offset, area.range);
        let mut done = [0.; 2];
        pace(time, |progress| {
            let reached = distance.map(|distance| distance * progress);
            let step = [reached[0] - done[0], reached[1] - done[1]];
            done = reached;
            let at = area.at;
            self.run(move |access| actions::wheel(access, window, at, step))?;
            measure
                .as_mut()
                .map_or(Ok(()), |measure| measure.collect(self))
        })?;
        if to.is_some() {
            // The end moves while a virtual list measures the rows that it reaches.
            for _ in 0..50 {
                self.settle(window)?;
                let id = area.id;
                let (offset, range) =
                    self.run(move |access| actions::scroll_state(access, window, id))?;
                let rest = left(offset, range);
                if rest.iter().all(|rest| rest.abs() < 0.5) {
                    break;
                }
                let at = area.at;
                self.run(move |access| actions::wheel(access, window, at, rest))?;
            }
        }
        self.scrolled(window, &area)
    }
    /// Scrolls the areas around an element until it shows.
    fn scroll_into_view(&self, window: WindowId, target: String) -> Result<Value, Failure> {
        let (areas, element) = {
            let target = target.clone();
            self.run(move |access| actions::areas_around(access, window, &target))?
        };
        // An area inside of another one has to show before the pointer can scroll it.
        let inwards = (0..areas.len()).rev();
        let inwards =
            inwards.map(|at| (areas[at], at.checked_sub(1).map_or(element, |at| areas[at])));
        let outwards = areas.iter().skip(1).map(|area| (*area, element));
        let mut closest = None;
        for (area, inside) in inwards.chain(outwards) {
            let is_closest = areas.first() == Some(&area);
            let area = self.run(move |access| actions::scroll_to(access, window, area, inside))?;
            self.settle(window)?;
            if is_closest {
                closest = Some(area);
            }
        }
        match closest {
            Some(area) => self.scrolled(window, &area),
            None => {
                let message = format!("{target} is not in a scroll area");
                Err(Failure::new("not-scrollable", message))
            }
        }
    }
    fn scrolled(&self, window: WindowId, area: &Area) -> Result<Value, Failure> {
        self.settle(window)?;
        let id = area.id;
        let (offset, range) = self.run(move |access| actions::scroll_state(access, window, id))?;
        let mut element = area.element.clone();
        element.scroll = Some(ScrollState::new(offset, range));
        Ok(json!({ "area": value(element)?, "from": area.offset.map(round) }))
    }

    fn drag(
        &self,
        window: WindowId,
        element: String,
        to: Option<String>,
        by: Option<[f32; 2]>,
        time: Duration,
        measure: &mut Option<Measure>,
    ) -> Result<Value, Failure> {
        self.settle(window)?;
        // Fail on a wrong destination before the button goes down.
        let end = match to {
            Some(to) => {
                Target::parse(&to)?;
                Some(
                    self.run(move |access| actions::locate(access, window, &to))?
                        .at,
                )
            }
            None => None,
        };
        let from = self.run(move |access| actions::grab(access, window, &element))?;
        let by = by.unwrap_or_default();
        let end = end.unwrap_or([from.at[0] + by[0], from.at[1] + by[1]]);
        let distance = [end[0] - from.at[0], end[1] - from.at[1]];
        // A few steps at least, because a drag starts only after some distance.
        let moved = pace(time.max(STEP * 4), |progress| {
            let at = [0, 1].map(|axis| from.at[axis] + distance[axis] * progress);
            self.run(move |access| actions::move_pointer(access, window, at))?;
            measure
                .as_mut()
                .map_or(Ok(()), |measure| measure.collect(self))
        });
        // Never leave the button down.
        self.run(move |access| actions::release(access, window, PointerButton::Primary))?;
        moved?;
        let mut reply = spot(&from)?;
        reply["to"] = json!(end.map(round));
        Ok(reply)
    }

    fn resize(&self, window: WindowId, wanted: [f32; 2]) -> Result<Value, Failure> {
        self.run(move |access| actions::resize(access, window, wanted))?;
        let until = Instant::now() + Duration::from_secs(2);
        loop {
            let size = self.run(move |access| actions::size(access, window))?;
            let near = |axis: usize| (size[axis] - wanted[axis]).abs() < 1.;
            if near(0) && near(1) {
                return Ok(json!({ "size": size.map(round) }));
            }
            if Instant::now() >= until {
                let [width, height] = size;
                return Err(Failure::new(
                    "not-resized",
                    format!(
                        "the window system left the window at {width} by {height}; it may have \
                         a smallest or largest size, or not fit on the screen"
                    ),
                ));
            }
            std::thread::sleep(Duration::from_millis(16));
        }
    }

    /// Adds the frames that `action` causes to its reply, if `wanted`.
    fn measured(
        &self,
        window: WindowId,
        wanted: bool,
        action: impl FnOnce(&mut Option<Measure>) -> Result<Value, Failure>,
    ) -> Result<Value, Failure> {
        let mut measure = wanted
            .then(|| Measure::start(self, window, false))
            .transpose()?;
        let mut reply = action(&mut measure)?;
        if let Some(mut measure) = measure {
            // The last event still needs its frame.
            std::thread::sleep(Duration::from_millis(50));
            measure.collected = None;
            measure.collect(self)?;
            reply["frames"] = value(measure.finish(false))?;
        }
        Ok(reply)
    }
}
fn spot(spot: &Spot) -> Result<Value, Failure> {
    #[derive(Serialize)]
    struct Reply<'a> {
        element: &'a Option<Element>,
        at: [f64; 2],
        receives: &'a Option<Element>,
    }
    value(Reply {
        element: &spot.element,
        at: spot.at.map(round),
        receives: &spot.receives,
    })
}
/// Turns drawn pixels, whose colors are multiplied by alpha, into what an image file
/// stores.
fn straight_alpha(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha < 255 {
            for color in &mut pixel[..3] {
                let straight = (u32::from(*color) * 255).checked_div(alpha);
                *color = straight.unwrap_or(0).min(255) as u8;
            }
        }
    }
}
/// Calls `step` with the finished share, evenly over `time` and last with 1.
fn pace(time: Duration, mut step: impl FnMut(f32) -> Result<(), Failure>) -> Result<(), Failure> {
    let started = Instant::now();
    let mut next = started;
    loop {
        next = (next + STEP).max(Instant::now());
        if next >= started + time {
            std::thread::sleep((started + time).saturating_duration_since(Instant::now()));
            return step(1.);
        }
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
        step((next - started).as_secs_f32() / time.as_secs_f32())?;
    }
}

/// Frames that `frames` shows without a time.
const RECENT: usize = 90;
/// Frames that `updates` shows without a time.
const UPDATES: usize = 20;
/// Longest time that a command waits for a frame before it looks at the window.
const SETTLE: Duration = Duration::from_millis(250);
/// A window that asks for each frame this long animates without an end.
const ENDLESS: Duration = Duration::from_secs(2);
struct Measure {
    window: WindowId,
    started: Instant,
    collected: Option<Instant>,
    since: u64,
    frames: Vec<Sample>,
    interval: Duration,
    has_causes: bool,
}
impl Measure {
    /// Before the application forgets a frame.
    const COLLECT: Duration = Duration::from_millis(250);
    fn start(remote: &Remote, window: WindowId, has_causes: bool) -> Result<Self, Failure> {
        let recorded =
            remote.run(move |access| actions::frames(access, window, u64::MAX, false))?;
        Ok(Self {
            window,
            started: Instant::now(),
            collected: None,
            since: recorded.next,
            frames: Vec::new(),
            interval: recorded.interval,
            has_causes,
        })
    }
    fn during(
        remote: &Remote,
        window: WindowId,
        seconds: f64,
        has_causes: bool,
    ) -> Result<Self, Failure> {
        let mut measure = Self::start(remote, window, has_causes)?;
        let until = Instant::now() + Duration::from_secs_f64(seconds);
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            std::thread::sleep(left.min(Self::COLLECT));
            measure.collect(remote)?;
        }
        measure.collected = None;
        measure.collect(remote)?;
        Ok(measure)
    }
    fn collect(&mut self, remote: &Remote) -> Result<(), Failure> {
        if self
            .collected
            .is_some_and(|at| at.elapsed() < Self::COLLECT)
        {
            return Ok(());
        }
        let (window, since, has_causes) = (self.window, self.since, self.has_causes);
        let Recorded { frames, next, .. } =
            remote.run(move |access| actions::frames(access, window, since, has_causes))?;
        self.frames.extend(frames);
        self.since = next;
        self.collected = Some(Instant::now());
        Ok(())
    }
    fn finish(self, all: bool) -> Frames {
        let measured = Some(self.started.elapsed());
        Frames::new(&self.frames, self.interval, measured, all)
    }
}
