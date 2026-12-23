//! Runs commands on the thread of a connection. It sends short jobs to the UI thread and
//! does all waiting itself, so a slow command or client never holds a frame.
use super::{
    actions::{self, Access, Area, Recorded},
    geometry::Spot,
    keys,
    protocol::{Command, Element, Failure, Frames, Request, ScrollState, ScrollTo, VERSION, round},
    select::Target,
};
use crate::FrameTimes;
use rxui_host::winit::{
    event::{ElementState, MouseButton},
    window::WindowId as NativeWindowId,
};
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
        let window = self.run(move |access| actions::window(access, number))?;
        if let Command::Screenshot { element } = request.command {
            return self.screenshot(window, element);
        }
        let reply = self.command(window, request.command)?;
        Ok((reply, Vec::new()))
    }
    fn command(&self, window: NativeWindowId, command: Command) -> Result<Value, Failure> {
        match command {
            Command::Windows {} | Command::Wait { .. } | Command::Screenshot { .. } => {
                unreachable!("answered before a window is chosen")
            }
            Command::Tree {
                element,
                all,
                values,
            } => value(self.run(move |access| {
                actions::tree(access, window, element.as_deref(), all, values)
            })?),
            Command::Inspect { element, values } => {
                value(self.run(move |access| {
                    value(actions::details(access, window, &element, values)?)
                })?)
            }
            Command::Problems {} => {
                value(self.run(move |access| actions::problems(access, window))?)
            }
            Command::Click {
                element,
                button,
                count,
            } => spot(
                &self.run(move |access| actions::click(access, window, &element, button, count))?,
            ),
            Command::Type { text, into, clear } => self.type_text(window, &text, into, clear),
            Command::Key { keys } => {
                let presses = keys::parse(&keys)?;
                let inspector =
                    self.run(move |access| Ok(actions::press(access, window, &presses)))?;
                Ok(json!({ "inspector": inspector }))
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
                    let recorded = self.run(move |access| actions::frames(access, window, 0))?;
                    let recent = recorded.frames.len().saturating_sub(RECENT);
                    let frames = &recorded.frames[recent..];
                    value(Frames::new(frames, recorded.interval, None, all))
                }
                Some(seconds) => {
                    let mut measure = Measure::start(self, window)?;
                    let until = Instant::now() + Duration::from_secs_f64(seconds);
                    while let Some(left) = until.checked_duration_since(Instant::now()) {
                        std::thread::sleep(left.min(Measure::COLLECT));
                        measure.collect(self)?;
                    }
                    value(measure.finish(all))
                }
            },
        }
    }

    fn wait(
        &self,
        window: Option<NativeWindowId>,
        timeout: Duration,
        tasks: bool,
    ) -> Result<Value, Failure> {
        let started = Instant::now();
        loop {
            let mut pending = self.run(move |access| actions::pending(access, window))?;
            if tasks && pending.tasks > 0 {
                let plural = if pending.tasks == 1 { "" } else { "s" };
                let tasks = format!("{} background task{plural}", pending.tasks);
                pending.what.push(tasks);
            }
            if pending.what.is_empty() {
                pending.endless.sort_unstable();
                pending.endless.dedup();
                return Ok(json!({
                    "seconds": (started.elapsed().as_secs_f64() * 1e3).round() / 1e3,
                    "running_tasks": pending.tasks,
                    "endless_animations": pending.endless,
                }));
            }
            if started.elapsed() >= timeout {
                let what = pending.what.join("; ");
                let message = format!("still pending after {timeout:?}: {what}");
                return Err(Failure::new("timeout", message));
            }
            std::thread::sleep(Duration::from_millis(16));
        }
    }

    fn screenshot(
        &self,
        window: NativeWindowId,
        element: Option<String>,
    ) -> Result<Answer, Failure> {
        let mut shot =
            self.run(move |access| actions::screenshot(access, window, element.as_deref()))?;
        let [width, _] = shot.framebuffer.size();
        let pixels = shot.framebuffer.read_rgba8();
        let pixels = pixels.map_err(|error| Failure::new("failed", error.to_string()))?;
        let [left, top, right, bottom] = shot.crop.map(|edge| edge as usize);
        let rows = pixels
            .chunks_exact(width as usize * 4)
            .skip(top)
            .take(bottom - top);
        let mut cropped = Vec::with_capacity((right - left) * (bottom - top) * 4);
        for row in rows {
            cropped.extend_from_slice(&row[left * 4..right * 4]);
        }
        straight_alpha(&mut cropped, shot.opaque);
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
        window: NativeWindowId,
        text: &str,
        into: Option<String>,
        clear: bool,
    ) -> Result<Value, Failure> {
        let mut reply = json!({});
        if let Some(into) = into {
            let clicked = self
                .run(move |access| actions::click(access, window, &into, Default::default(), 1))?;
            reply = spot(&clicked)?;
        }
        self.run(move |access| {
            actions::require_text_focus(access, window)?;
            if clear {
                let mut all = keys::character('a');
                all.modifiers = keys::PRIMARY;
                all.text = None;
                let delete = keys::parse("backspace")?.remove(0);
                actions::press(access, window, &[all, delete]);
            }
            Ok(())
        })?;
        let presses: Vec<_> = text.chars().map(keys::character).collect();
        for part in presses.chunks(TYPED) {
            let part = part.to_vec();
            self.run(move |access| {
                actions::press(access, window, &part);
                Ok(())
            })?;
        }
        reply["characters"] = presses.len().into();
        Ok(reply)
    }

    fn scroll(
        &self,
        window: NativeWindowId,
        element: Option<String>,
        by: Option<[f32; 2]>,
        to: Option<ScrollTo>,
        time: Duration,
        measure: &mut Option<Measure>,
    ) -> Result<Value, Failure> {
        if to == Some(ScrollTo::Element) {
            let Some(element) = element else {
                return Err(Failure::invalid("name the element to scroll into view"));
            };
            let area =
                self.run(move |access| actions::scroll_into_view(access, window, &element))?;
            return self.scrolled(window, &area);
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
            self.run(move |access| {
                actions::wheel(access, window, at, step);
                Ok(())
            })?;
            measure
                .as_mut()
                .map_or(Ok(()), |measure| measure.collect(self))
        })?;
        if to.is_some() {
            // The end moves while a virtual list measures the rows that it reaches.
            for _ in 0..50 {
                let id = area.id;
                let (offset, range) =
                    self.run(move |access| actions::scroll_state(access, window, id))?;
                let rest = left(offset, range);
                if rest.iter().all(|rest| rest.abs() < 0.5) {
                    break;
                }
                let at = area.at;
                self.run(move |access| {
                    actions::wheel(access, window, at, rest);
                    Ok(())
                })?;
            }
        }
        self.scrolled(window, &area)
    }
    fn scrolled(&self, window: NativeWindowId, area: &Area) -> Result<Value, Failure> {
        let id = area.id;
        let (offset, range) = self.run(move |access| actions::scroll_state(access, window, id))?;
        let mut element = area.element.clone();
        element.scroll = Some(ScrollState::new(offset, range));
        Ok(json!({ "area": value(element)?, "from": area.offset.map(round) }))
    }

    fn drag(
        &self,
        window: NativeWindowId,
        element: String,
        to: Option<String>,
        by: Option<[f32; 2]>,
        time: Duration,
        measure: &mut Option<Measure>,
    ) -> Result<Value, Failure> {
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
            self.run(move |access| {
                actions::move_pointer(access, window, at);
                Ok(())
            })?;
            measure
                .as_mut()
                .map_or(Ok(()), |measure| measure.collect(self))
        });
        // Never leave the button down.
        self.run(move |access| {
            actions::button(access, window, MouseButton::Left, ElementState::Released);
            Ok(())
        })?;
        moved?;
        let mut reply = spot(&from)?;
        reply["to"] = json!(end.map(round));
        Ok(reply)
    }

    fn resize(&self, window: NativeWindowId, wanted: [f32; 2]) -> Result<Value, Failure> {
        self.run(move |access| actions::resize(access, window, wanted))?;
        let until = Instant::now() + Duration::from_secs(2);
        loop {
            let size = self.run(move |access| actions::size(access, window))?;
            let near = |axis: usize| (size[axis] - f64::from(wanted[axis])).abs() < 1.;
            if near(0) && near(1) {
                return Ok(json!({ "size": size }));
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
        window: NativeWindowId,
        wanted: bool,
        action: impl FnOnce(&mut Option<Measure>) -> Result<Value, Failure>,
    ) -> Result<Value, Failure> {
        let mut measure = wanted.then(|| Measure::start(self, window)).transpose()?;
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
        inspector: bool,
    }
    value(Reply {
        element: &spot.element,
        at: spot.at.map(round),
        receives: &spot.receives,
        inspector: spot.inspector,
    })
}
/// Turns drawn pixels, whose colors are multiplied by alpha, into what an image file
/// stores.
fn straight_alpha(pixels: &mut [u8], opaque: bool) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if opaque {
            pixel[3] = 255;
        } else {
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
/// Frames the application keeps between two collections.
pub(super) const KEPT: usize = 600;
struct Measure {
    window: NativeWindowId,
    started: Instant,
    collected: Option<Instant>,
    since: u64,
    frames: Vec<FrameTimes>,
    interval: Duration,
}
impl Measure {
    /// Before `KEPT` frames can pass.
    const COLLECT: Duration = Duration::from_millis(250);
    fn start(remote: &Remote, window: NativeWindowId) -> Result<Self, Failure> {
        let recorded = remote.run(move |access| actions::frames(access, window, u64::MAX))?;
        Ok(Self {
            window,
            started: Instant::now(),
            collected: None,
            since: recorded.next,
            frames: Vec::new(),
            interval: recorded.interval,
        })
    }
    fn collect(&mut self, remote: &Remote) -> Result<(), Failure> {
        if self
            .collected
            .is_some_and(|at| at.elapsed() < Self::COLLECT)
        {
            return Ok(());
        }
        let (window, since) = (self.window, self.since);
        let Recorded { frames, next, .. } =
            remote.run(move |access| actions::frames(access, window, since))?;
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
