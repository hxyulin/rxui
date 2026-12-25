//! Measures the UI thread of a host from its reports, and makes input for tests.
#![allow(unsafe_code)]
#![allow(dead_code, reason = "not every example needs all of it")]
use objc2::{
    msg_send,
    rc::{Retained, autoreleasepool},
    runtime::AnyObject,
};
use objc2_app_kit::{NSApplication, NSEvent, NSEventType};
use objc2_foundation::{MainThreadMarker, NSPoint};
use rxui_slice::host::{Arrival, Report, now};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    ffi::c_void,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

unsafe extern "C" {
    fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut u64) -> i32;
    fn thread_selfcounts(kind: i32, buffer: *mut c_void, size: usize) -> i32;
    fn clock_gettime_nsec_np(clock: i32) -> u64;
    fn mach_timebase_info(info: *mut [u32; 2]) -> i32;
}
/// Instructions of this thread, and its CPU time in seconds.
pub fn thread_usage() -> (u64, f64) {
    const INSTRUCTIONS_AND_CYCLES: i32 = 1;
    const CLOCK_THREAD_CPUTIME_ID: i32 = 16;
    let mut counts = [0u64; 2];
    let size = size_of_val(&counts);
    // SAFETY: The call writes at most `size` bytes.
    let result =
        unsafe { thread_selfcounts(INSTRUCTIONS_AND_CYCLES, counts.as_mut_ptr().cast(), size) };
    assert_eq!(result, 0, "cannot count the instructions of this thread");
    // SAFETY: The call has no other conditions.
    let time = unsafe { clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) };
    (counts[0], time as f64 / 1e9)
}
/// What the process used so far.
#[derive(Clone, Copy, Debug)]
pub struct Process {
    /// CPU time of all threads, in seconds.
    pub cpu: f64,
    /// Instructions of all threads and of the kernel for them.
    pub instructions: u64,
    pub wakes: u64,
    /// Bytes that count against the process.
    pub footprint: u64,
    /// When it started, on the clock of [`now`].
    pub start: f64,
}
pub fn process() -> Process {
    // More than `rusage_info_v6` has.
    let mut words = [0u64; 128];
    let mut base = [0u32; 2];
    // SAFETY: flavor 6 writes one `rusage_info_v6`, which is smaller than `words`.
    let result = unsafe { proc_pid_rusage(std::process::id() as i32, 6, words.as_mut_ptr()) };
    assert_eq!(result, 0, "cannot read the usage of this process");
    // SAFETY: The call writes two numbers.
    unsafe { mach_timebase_info(&raw mut base) };
    let seconds = |ticks: u64| ticks as f64 * f64::from(base[0]) / f64::from(base[1]) / 1e9;
    Process {
        cpu: seconds(words[2] + words[3]),
        instructions: words[31],
        wakes: words[4] + words[5],
        footprint: words[9],
        start: seconds(words[10]),
    }
}
pub fn percentile(all: &mut [f64], part: f64) -> f64 {
    if all.is_empty() {
        return f64::NAN;
    }
    all.sort_unstable_by(f64::total_cmp);
    all[((all.len() - 1) as f64 * part).round() as usize]
}

/// Posts movements of the pointer to the first window of this application, from its own thread.
pub struct Mover {
    window: Arc<AtomicIsize>,
}
impl Mover {
    /// Starts when [`Self::find_window`] has a window, and works while `active` is set.
    pub fn new(active: Arc<AtomicBool>) -> Self {
        let window = Arc::new(AtomicIsize::new(0));
        let number = window.clone();
        std::thread::spawn(move || {
            // 11.618 refreshes at 120 Hz. The part after the point is the golden ratio, so the
            // times spread evenly over a refresh, also after few movements. The distance is
            // long enough that each movement finds an idle window.
            let step = Duration::from_secs_f64(11.618_034 / 120.);
            let start = Instant::now();
            for index in 1u32.. {
                let next = start + step * index;
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
                if !active.load(Ordering::Relaxed) {
                    return;
                }
                let number = number.load(Ordering::Relaxed);
                if number != 0 {
                    post_move(number, 200. + f64::from(index % 50) * 7., 300.);
                }
            }
        });
        Self { window }
    }
    /// Looks for the window, on the main thread. Returns the seconds of a refresh of its
    /// screen when it finds it.
    pub fn find_window(&self) -> Option<f64> {
        if self.window.load(Ordering::Relaxed) != 0 {
            return None;
        }
        let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
        let window = app.windows().firstObject()?;
        self.window.store(window.windowNumber(), Ordering::Relaxed);
        Some(1. / window.screen()?.maximumFramesPerSecond() as f64)
    }
}
/// The point is in logical pixels from the bottom left of the window.
fn post_move(window: isize, x: f64, y: f64) {
    autoreleasepool(|_| {
        let none: Option<&NSEvent> = None;
        // SAFETY: The method has this signature. The graphics context may be nil. An event is
        // an object without a thread.
        let event: Option<Retained<NSEvent>> = unsafe {
            msg_send![
                objc2::class!(NSEvent),
                mouseEventWithType: NSEventType::MouseMoved,
                location: NSPoint::new(x, y),
                modifierFlags: 0usize,
                timestamp: now(),
                windowNumber: window,
                context: none,
                eventNumber: 0isize,
                clickCount: 0isize,
                pressure: 0f32
            ]
        };
        let Some(event) = event else { return };
        // SAFETY: The methods have these signatures. The host has created the application.
        // AppKit allows to post events from every thread.
        unsafe {
            let app: Retained<AnyObject> =
                msg_send![objc2::class!(NSApplication), sharedApplication];
            let _: () = msg_send![&app, postEvent: &*event, atStart: false];
        }
    });
}

/// A number that another thread can read.
pub type Count = Arc<AtomicU32>;

/// What the whole process used while it drew. Another thread takes it.
#[derive(Clone, Copy, Debug)]
pub struct Load {
    before: (Process, u32),
    after: (Process, u32),
}
impl Load {
    /// Measures from one second after the first frame until `wait` returns.
    pub fn measure(frames: &Count, wait: impl FnOnce()) -> Option<Self> {
        let start = Arc::new(std::sync::OnceLock::new());
        let now = |frames: &Count| (process(), frames.load(Ordering::Relaxed));
        std::thread::spawn({
            let (start, frames) = (start.clone(), frames.clone());
            move || {
                while frames.load(Ordering::Relaxed) == 0 {
                    std::thread::sleep(Duration::from_millis(5));
                }
                std::thread::sleep(Duration::from_secs(1));
                start.set(now(&frames)).ok();
            }
        });
        wait();
        let after = now(frames);
        start.get().map(|before| Self {
            before: *before,
            after,
        })
    }
    fn per_frame(&self, used: impl Fn(&Process) -> f64) -> f64 {
        let frames = f64::from(self.after.1 - self.before.1);
        if frames == 0. {
            return f64::NAN;
        }
        (used(&self.after.0) - used(&self.before.0)) / frames
    }
    /// Millions of instructions per frame.
    fn instructions(&self) -> f64 {
        self.per_frame(|p| p.instructions as f64 / 1e6)
    }
    /// Milliseconds of CPU time per frame.
    fn cpu(&self) -> f64 {
        self.per_frame(|p| p.cpu * 1e3)
    }
    /// Megabytes after a second, and at the end.
    fn memory(&self) -> [f64; 2] {
        [self.before.0, self.after.0].map(|p| p.footprint as f64 / 1e6)
    }
}

struct Shot {
    commit: f64,
    picture: Option<Arrival>,
    input: Option<f64>,
}

#[derive(Default)]
pub struct Meter {
    /// Wakes of the UI thread.
    pub wakes: Count,
    /// Frames that the GPU or the window server got.
    pub frames_drawn: Count,
    /// What the process used.
    pub load: Option<Load>,
    wake: Option<(u64, f64, f64)>,
    /// Frames in this turn.
    drawn: u32,
    /// Millions of instructions of turns with one frame, from the wake to the sleep.
    instructions: Vec<f64>,
    /// Microseconds of the frames.
    times: Vec<f64>,
    /// Milliseconds in which the thread was awake but did not run.
    blocked: Vec<f64>,
    /// Frames that only had a new picture, and the parts and layouts in them.
    pictures: [u32; 3],
    frames: HashMap<u64, Shot>,
    /// Milliseconds from an input until the GPU or the window server got the frame.
    set_delays: Vec<f64>,
    /// The same from the arrival of a picture.
    set_video: Vec<f64>,
    /// When that was.
    sets: Vec<f64>,
    /// Milliseconds from an input to the screen. Only Metal tells this and the next ones.
    delays: Vec<f64>,
    /// Milliseconds from the arrival of a picture to the screen.
    video: Vec<f64>,
    /// Milliseconds from the call of the display: to the start of the frame, and to the
    /// time until which the system wants it. This needs no time of the screen.
    waits: Vec<f64>,
    targets: Vec<f64>,
    /// Milliseconds from the commit to the screen.
    commits: Vec<f64>,
    presented: Vec<f64>,
    never: u32,
    /// Pictures that no frame took, because a newer one replaced them.
    skipped_pictures: u32,
    left_out: u32,
    busy: u32,
    failed: u32,
    /// When the first window was open with its content.
    first: Option<f64>,
}
impl Meter {
    pub fn report(&mut self, report: Report) {
        match report {
            Report::Wake => {
                self.wakes.fetch_add(1, Ordering::Relaxed);
                let (instructions, cpu) = thread_usage();
                self.wake = Some((instructions, cpu, now()));
                self.drawn = 0;
            }
            Report::Sleep => {
                let Some((instructions, cpu, wall)) = self.wake.take() else {
                    return;
                };
                let end = thread_usage();
                if self.drawn > 0 {
                    self.first.get_or_insert(now());
                }
                self.blocked.push(((now() - wall) - (end.1 - cpu)) * 1e3);
                if self.drawn == 1 {
                    self.instructions.push((end.0 - instructions) as f64 / 1e6);
                }
            }
            Report::Frame {
                frame,
                start,
                commit,
                end,
                refresh,
                picture,
                input,
                counts,
                ..
            } => {
                self.drawn += 1;
                self.frames_drawn.fetch_add(1, Ordering::Relaxed);
                self.times.push((end - start) * 1e6);
                let ms = |from: f64| (commit - from) * 1e3;
                self.set_delays.extend(input.map(ms));
                self.set_video.extend(picture.map(|p| ms(p.time)));
                self.sets.push(commit);
                if let Some(refresh) = refresh {
                    let after = |to: f64| (to - refresh.call) * 1e3;
                    self.waits.push(after(start));
                    self.targets.push(after(refresh.target));
                }
                self.skipped_pictures += picture.map_or(0, |p| p.skipped);
                let shot = Shot {
                    commit,
                    picture,
                    input,
                };
                self.frames.insert(frame, shot);
                if counts.values == 0 {
                    let all = [1, counts.parts, counts.laid_out];
                    for (sum, n) in self.pictures.iter_mut().zip(all) {
                        *sum += n;
                    }
                }
            }
            Report::Presented { frame, time } => {
                let Some(shot) = self.frames.remove(&frame) else {
                    return;
                };
                if time == 0. {
                    self.never += 1;
                    return;
                }
                self.presented.push(time);
                let ms = |from: f64| (time - from) * 1e3;
                self.commits.push(ms(shot.commit));
                self.delays.extend(shot.input.map(ms));
                self.video.extend(shot.picture.map(|p| ms(p.time)));
            }
            Report::LeftOut => self.left_out += 1,
            Report::Busy => self.busy += 1,
            Report::Failed => self.failed += 1,
            _ => {}
        }
    }
    /// Forgets the time in which the window opens, but not the frames under way.
    pub fn restart(&mut self) {
        *self = Self {
            wakes: self.wakes.clone(),
            frames_drawn: self.frames_drawn.clone(),
            wake: self.wake.take(),
            frames: std::mem::take(&mut self.frames),
            first: self.first,
            ..Self::default()
        };
    }
    /// Whether a frame was drawn after the first one, which comes before the window opens.
    pub fn is_open(&self) -> bool {
        self.sets.len() > 1
    }
    /// Milliseconds from the start of the process until the window was open with a frame.
    fn first_frame(&self) -> f64 {
        self.first.map_or(f64::NAN, |t| (t - process().start) * 1e3)
    }
    /// All numbers by name, for a table of several runs.
    pub fn samples(&mut self) -> BTreeMap<&'static str, Vec<f64>> {
        let gaps = |all: &[f64]| all.windows(2).map(|w| (w[1] - w[0]) * 1e3).collect();
        let count = |n: u32| vec![f64::from(n)];
        let load = self.load;
        let [early, late] = load.map_or([f64::NAN; 2], |l| l.memory());
        BTreeMap::from([
            ("gap", gaps(&self.sets)),
            ("shown-gap", gaps(&self.presented)),
            ("input", std::mem::take(&mut self.set_delays)),
            ("shown-input", std::mem::take(&mut self.delays)),
            ("picture", std::mem::take(&mut self.set_video)),
            ("shown-picture", std::mem::take(&mut self.video)),
            ("wait", std::mem::take(&mut self.waits)),
            ("target", std::mem::take(&mut self.targets)),
            ("commit", std::mem::take(&mut self.commits)),
            ("work", std::mem::take(&mut self.times)),
            ("blocked", std::mem::take(&mut self.blocked)),
            (
                "instructions",
                vec![load.map_or(f64::NAN, |l| l.instructions())],
            ),
            ("cpu", vec![load.map_or(f64::NAN, |l| l.cpu())]),
            ("memory", vec![early]),
            ("memory-end", vec![late]),
            ("first", vec![self.first_frame()]),
            ("lost", count(self.never)),
            ("skipped-pictures", count(self.skipped_pictures)),
            ("left-out", count(self.left_out)),
            ("busy", count(self.busy)),
            ("failed", count(self.failed)),
        ])
    }
    /// Prints everything so far.
    pub fn print(&mut self) {
        let start = process().start;
        let line = |name: &str, all: &mut Vec<f64>| {
            let [mid, high, most] = [0.5, 0.95, 1.].map(|p| percentile(all, p));
            println!(
                "{name:46} {mid:9.3} {high:9.3} {most:9.3}   ({})",
                all.len()
            );
        };
        println!("{:46} {:>9} {:>9} {:>9}", "", "median", "95%", "most");
        // The first frames open the windows and fill the glyph textures.
        self.instructions.drain(..self.instructions.len().min(10));
        self.times.drain(..self.times.len().min(10));
        self.blocked.drain(..self.blocked.len().min(10));
        line(
            "turn with a frame, million instructions",
            &mut self.instructions,
        );
        line("frame on the UI thread, microseconds", &mut self.times);
        line("UI thread awake but not running, ms", &mut self.blocked);
        let gaps = |all: &[f64]| all.windows(2).map(|w| (w[1] - w[0]) * 1e3).collect();
        line("between two frames, ms", &mut gaps(&self.sets));
        line(
            "from an input to the end of the work, ms",
            &mut self.set_delays,
        );
        line(
            "from a picture to the end of the work, ms",
            &mut self.set_video,
        );
        line(
            "from the call of the display to the frame, ms",
            &mut self.waits,
        );
        line("  to the end of the refresh, ms", &mut self.targets);
        let first_shown = self.presented.first().map(|t| (t - start) * 1e3);
        if first_shown.is_some() {
            line(
                "between two frames on the screen, ms",
                &mut gaps(&self.presented),
            );
            line("from an input to the screen, ms", &mut self.delays);
            line("from a picture to the screen, ms", &mut self.video);
            line("from the commit to the screen, ms", &mut self.commits);
        }
        let [pictures, parts, layouts] = self.pictures;
        println!(
            "{} refreshes left out, {} pictures that no frame took",
            self.left_out, self.skipped_pictures
        );
        println!(
            "{pictures} frames without a changed value ran {parts} parts and {layouts} layouts\n\
             {} never shown, {} times the GPU was busy, {} failed",
            self.never, self.busy, self.failed
        );
        if let Some(load) = &self.load {
            let [early, late] = load.memory();
            println!(
                "process: {:.2} million instructions and {:.2} ms of CPU time per frame",
                load.instructions(),
                load.cpu()
            );
            println!("footprint {early:.1} MB after a second, {late:.1} MB at the end of the load");
        }
        println!(
            "window open with a frame {:.1} ms after the start",
            self.first_frame()
        );
        match first_shown {
            Some(ms) => println!("first frame on the screen {ms:.1} ms after the start"),
            None => println!("the system did not tell that a frame was on the screen"),
        }
        println!("footprint {:.1} MB now", process().footprint as f64 / 1e6);
    }
}
/// A meter that a host can fill while the example keeps it.
pub fn meter() -> Rc<RefCell<Meter>> {
    Rc::default()
}
