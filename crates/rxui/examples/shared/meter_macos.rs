//! What macOS tells about this process, and input from the system.
#![allow(unsafe_code)]
use super::Process;
use objc2::{
    msg_send,
    rc::{Retained, autoreleasepool},
    runtime::AnyObject,
};
use objc2_app_kit::{NSApplication, NSEvent, NSEventType};
use objc2_foundation::{MainThreadMarker, NSPoint};
use rxui_slice::embed::{Tester, now};
use std::{
    ffi::c_void,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicIsize, Ordering},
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
/// Needed on other systems.
pub fn start() {}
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
        gpu: 0,
        start: seconds(words[10]),
    }
}
/// Posts movements of the pointer to the first window of this application, from its own thread.
pub struct Mover {
    window: Arc<AtomicIsize>,
}
impl Mover {
    /// Starts when [`Self::find_window`] has a window, and works while `active` is set.
    pub fn new(active: Arc<AtomicBool>, _: Tester) -> Self {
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
