//! What Windows tells about this process, and input for tests.
use super::Process;
use crate::usage;
use rxui::embed::{TestInput, Tester, now};
use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub use usage::thread_usage;

static START: OnceLock<f64> = OnceLock::new();
/// Has to run first in `main`.
pub fn start() {
    START.set(now()).expect("started once");
}
pub fn process() -> Process {
    let [footprint, gpu] = usage::memory();
    Process {
        cpu: usage::cpu_time() / 1e6,
        instructions: usage::instructions(),
        // The system tells it only to a trace.
        wakes: 0,
        footprint,
        gpu,
        start: *START.get().expect("started"),
    }
}

/// Moves the pointer in the first window, from its own thread. The system does not know of it, so
/// its delay is missing.
pub struct Mover;
impl Mover {
    /// Works while `active` is set.
    pub fn new(active: Arc<AtomicBool>, tester: Tester) -> Self {
        std::thread::spawn(move || {
            // 5.618 refreshes at 60 Hz, see the one for macOS.
            let step = Duration::from_secs_f64(5.618_034 / 60.);
            let start = Instant::now();
            for index in 1u32.. {
                let next = start + step * index;
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
                if !active.load(Ordering::Relaxed) {
                    return;
                }
                let x = 200. + (index % 50) as f32 * 7.;
                tester.send(0, TestInput::Move([x, 300.]));
            }
        });
        Self
    }
    pub fn find_window(&self) -> Option<f64> {
        None
    }
}
