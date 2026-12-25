//! What Linux tells about this process, and input for tests.
#![allow(unsafe_code)]
use super::Process;
use crate::usage;
use rxui_slice::embed::{TestInput, Tester, now};
use std::{
    cell::OnceCell,
    fs::File,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

static START: OnceLock<f64> = OnceLock::new();
/// Has to run first in `main`.
pub fn start() {
    START.set(now()).expect("started once");
    usage::start();
}
/// Instructions of this thread in user space, and its CPU time in seconds.
pub fn thread_usage() -> (u64, f64) {
    const CLOCK_THREAD_CPUTIME_ID: i32 = 3;
    thread_local!(static COUNTERS: OnceCell<Vec<File>> = const { OnceCell::new() });
    let instructions = COUNTERS.with(|all| usage::read(all.get_or_init(|| usage::counters(false))));
    (instructions, usage::clock(CLOCK_THREAD_CPUTIME_ID) / 1e6)
}
pub fn process() -> Process {
    let [footprint, gpu] = usage::memory();
    // Each time that a thread began to wait, it had to wake for the next one.
    let tasks = std::fs::read_dir("/proc/self/task").into_iter().flatten();
    let waits = |task: std::io::Result<std::fs::DirEntry>| -> Option<u64> {
        let status = std::fs::read_to_string(task.ok()?.path().join("status")).ok()?;
        let line = (status.lines()).find_map(|l| l.strip_prefix("voluntary_ctxt_switches:"))?;
        line.trim().parse().ok()
    };
    Process {
        cpu: usage::cpu_time() / 1e6,
        instructions: usage::instructions(),
        wakes: tasks.filter_map(waits).sum(),
        footprint,
        gpu,
        start: *START.get().expect("started"),
    }
}

/// Moves the pointer in the first window, from its own thread. The compositor does not know of
/// it, so its delay is missing.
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
