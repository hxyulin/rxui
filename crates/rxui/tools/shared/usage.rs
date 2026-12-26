//! What this process has used so far, and what the examples find on this computer.
#![allow(unsafe_code)]
#![allow(
    dead_code,
    unused_imports,
    reason = "not every example needs all of it"
)]
use rxui::render::engine::Engine;

#[cfg(target_os = "macos")]
mod system {
    unsafe extern "C" {
        fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut u64) -> i32;
    }
    pub const COUNTED: &str = "user space and kernel";
    pub const CPU_CLOCK: i32 = 12;
    fn words() -> [u64; 128] {
        // More than `rusage_info_v6` has.
        let mut words = [0u64; 128];
        // SAFETY: flavor 6 writes one `rusage_info_v6`, which is smaller than `words`.
        let result = unsafe { proc_pid_rusage(std::process::id() as i32, 6, words.as_mut_ptr()) };
        assert_eq!(result, 0, "cannot read the usage of this process");
        words
    }
    pub fn start() {}
    pub fn instructions() -> u64 {
        words()[31]
    }
    /// The physical footprint, which has the memory of the GPU too.
    pub fn memory() -> [u64; 2] {
        [words()[9], 0]
    }
}
#[cfg(target_os = "linux")]
mod system {
    use std::{fs::File, io::Read as _, os::fd::FromRawFd as _, sync::OnceLock};
    unsafe extern "C" {
        fn syscall(number: i64, ...) -> i64;
    }
    pub const COUNTED: &str = "user space only, because the kernel does not permit more";
    pub const CPU_CLOCK: i32 = 2;
    static COUNTERS: OnceLock<Vec<File>> = OnceLock::new();
    /// Counts this thread and all that it starts later. So it has to run first.
    pub fn start() {
        COUNTERS.set(counters(true)).expect("started once");
    }
    /// Counts this thread, and all that it starts later if `inherits` is set.
    pub fn counters(inherits: bool) -> Vec<File> {
        const PERF_EVENT_OPEN: i64 = if cfg!(target_arch = "x86_64") {
            298
        } else {
            241
        };
        const INSTRUCTIONS: u64 = 1;
        const INHERIT: u64 = 1 << 1;
        const NO_KERNEL: u64 = 1 << 5 | 1 << 6;
        // A processor with two kinds of cores has a counter for each kind. The number of the
        // counter is in the high half of the event.
        let kinds: Vec<u64> = (["cpu_core", "cpu_atom"].iter())
            .filter_map(|kind| {
                let path = format!("/sys/bus/event_source/devices/{kind}/type");
                std::fs::read_to_string(path).ok()?.trim().parse().ok()
            })
            .collect();
        let kinds = if kinds.is_empty() { vec![0] } else { kinds };
        let open = |kind: u64| {
            // The first version of `perf_event_attr`: type and size, event, and then the flags.
            let mut attributes = [0u64; 8];
            attributes[0] = 64 << 32;
            attributes[1] = INSTRUCTIONS | kind << 32;
            attributes[5] = NO_KERNEL | if inherits { INHERIT } else { 0 };
            // SAFETY: The call reads 64 bytes, and returns a file or -1.
            let file = unsafe { syscall(PERF_EVENT_OPEN, attributes.as_ptr(), 0, -1, -1, 0) };
            let error = std::io::Error::last_os_error();
            assert!(file >= 0, "cannot count instructions: {error}");
            // SAFETY: The call above opened the file, and nothing else has it.
            unsafe { File::from_raw_fd(file as i32) }
        };
        kinds.into_iter().map(open).collect()
    }
    pub fn instructions() -> u64 {
        read(COUNTERS.get().expect("started"))
    }
    /// The sum of some counters.
    pub fn read(counters: &[File]) -> u64 {
        let read = |mut file: &File| {
            let mut value = [0; 8];
            file.read_exact(&mut value)
                .expect("cannot read the counter");
            u64::from_ne_bytes(value)
        };
        counters.iter().map(read).sum()
    }
    /// The share of this process in main memory, and what the driver reports for its GPU
    /// buffers. On an integrated GPU, a part of the second can be in the first too. Drivers
    /// outside of the kernel tree report nothing.
    pub fn memory() -> [u64; 2] {
        let sum = |text: &str, is_counted: fn(&str) -> bool| -> u64 {
            (text.lines())
                .filter_map(|line| line.split_once(':'))
                .filter(|(name, _)| is_counted(name))
                .filter_map(|(_, value)| {
                    let mut words = value.split_whitespace();
                    let number: u64 = words.next()?.parse().ok()?;
                    Some(match words.next() {
                        Some("kB" | "KiB") => number << 10,
                        Some("MiB") => number << 20,
                        _ => number,
                    })
                })
                .sum()
        };
        let main = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
        let mut clients = std::collections::HashMap::new();
        for file in std::fs::read_dir("/proc/self/fdinfo")
            .into_iter()
            .flatten()
            .flatten()
        {
            let text = std::fs::read_to_string(file.path()).unwrap_or_default();
            let client = text.lines().find(|line| line.starts_with("drm-client-id"));
            // Two files of one client report the same memory.
            if let Some(client) = client {
                clients.insert(
                    client.to_owned(),
                    sum(&text, |name| name.starts_with("drm-resident-")),
                );
            }
        }
        // `Pss_Anon` and others are parts of `Pss`.
        [sum(&main, |name| name == "Pss"), clients.values().sum()]
    }
}
#[cfg(windows)]
mod system {
    use std::ffi::c_void;
    /// `PROCESS_MEMORY_COUNTERS_EX`.
    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        size: u32,
        faults: u32,
        sizes: [usize; 9],
    }
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetCurrentThread() -> *mut c_void;
        fn QueryProcessCycleTime(process: *mut c_void, cycles: *mut u64) -> i32;
        fn QueryThreadCycleTime(thread: *mut c_void, cycles: *mut u64) -> i32;
        fn GetProcessTimes(
            process: *mut c_void,
            times: *mut u64,
            end: *mut u64,
            kernel: *mut u64,
            user: *mut u64,
        ) -> i32;
        fn GetThreadTimes(
            thread: *mut c_void,
            times: *mut u64,
            end: *mut u64,
            kernel: *mut u64,
            user: *mut u64,
        ) -> i32;
        fn K32GetProcessMemoryInfo(process: *mut c_void, memory: *mut Memory, size: u32) -> i32;
    }
    pub const COUNTED: &str = "cycles and not instructions, which Windows does not count";
    pub fn start() {}
    /// Cycles of all threads.
    pub fn instructions() -> u64 {
        let mut cycles = 0;
        // SAFETY: The handle is always valid, and the call writes one number.
        let result = unsafe { QueryProcessCycleTime(GetCurrentProcess(), &mut cycles) };
        assert_ne!(result, 0, "cannot read the cycles of this process");
        cycles
    }
    /// Microseconds of CPU time on all threads and in the kernel, in steps of about 16000.
    pub fn cpu_time() -> f64 {
        let (mut start, mut end, mut kernel, mut user) = (0, 0, 0, 0);
        // SAFETY: The handle is always valid, and the call writes four numbers.
        let result = unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut start,
                &mut end,
                &mut kernel,
                &mut user,
            )
        };
        assert_ne!(result, 0, "cannot read the time of this process");
        (kernel + user) as f64 / 10.
    }
    /// Cycles of this thread, and its CPU time in seconds.
    pub fn thread_usage() -> (u64, f64) {
        let mut cycles = 0;
        let (mut start, mut end, mut kernel, mut user) = (0, 0, 0, 0);
        // SAFETY: The handle is always valid, and the calls write one and four numbers.
        let result = unsafe {
            let thread = GetCurrentThread();
            QueryThreadCycleTime(thread, &mut cycles) != 0
                && GetThreadTimes(thread, &mut start, &mut end, &mut kernel, &mut user) != 0
        };
        assert!(result, "cannot read the time of this thread");
        (cycles, (kernel + user) as f64 / 1e7)
    }
    /// Private memory, which the task manager calls "commit size". It has no memory of the GPU.
    pub fn memory() -> [u64; 2] {
        let mut memory = Memory {
            size: size_of::<Memory>() as u32,
            ..Memory::default()
        };
        let size = memory.size;
        // SAFETY: The handle is always valid, and `memory` has the size that it says.
        let result = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut memory, size) };
        assert_ne!(result, 0, "cannot read the memory of this process");
        [memory.sizes[8] as u64, 0]
    }
}
pub use system::{COUNTED, instructions, memory, start};
#[cfg(target_os = "linux")]
pub use system::{counters, read};
#[cfg(windows)]
pub use system::{cpu_time, thread_usage};

/// Microseconds of CPU time on all threads and in the kernel.
#[cfg(not(windows))]
pub fn cpu_time() -> f64 {
    clock(system::CPU_CLOCK)
}
/// Microseconds on a clock of the system.
#[cfg(not(windows))]
pub fn clock(number: i32) -> f64 {
    unsafe extern "C" {
        fn clock_gettime(clock: i32, time: *mut [i64; 2]) -> i32;
    }
    let mut time = [0i64; 2];
    // SAFETY: The call writes seconds and nanoseconds.
    let result = unsafe { clock_gettime(number, &raw mut time) };
    assert_eq!(result, 0, "cannot read this clock");
    time[0] as f64 * 1e6 + time[1] as f64 / 1e3
}

/// An engine with [`font`], or with the installed fonts if `RXUI_FONT` is `system`.
pub fn engine() -> Engine {
    if std::env::var("RXUI_FONT").is_ok_and(|font| font == "system") {
        let mut engine = Engine::new();
        engine.load_system_fonts();
        return engine;
    }
    let (font, family) = font();
    let mut engine = Engine::new();
    engine.load_font_file(font).unwrap();
    engine.set_family(family);
    engine
}
/// The path of a font of this computer, or the one in `RXUI_FONT`, with the name of its family. The
/// variable has a path, a colon and the name.
pub fn font() -> (String, String) {
    let chosen = std::env::var("RXUI_FONT").ok();
    let known = [
        ("/System/Library/Fonts/SFNS.ttf", "System Font"),
        (
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "Noto Sans",
        ),
        ("/usr/share/fonts/noto/NotoSans-Regular.ttf", "Noto Sans"),
        (r"C:\Windows\Fonts\segoeui.ttf", "Segoe UI"),
    ];
    let mut fonts = (chosen.iter().filter_map(|font| font.rsplit_once(':'))).chain(known);
    let (font, family) = fonts
        .find(|(path, _)| std::path::Path::new(path).exists())
        .expect("no known font, set RXUI_FONT to `path:family`");
    (font.to_owned(), family.to_owned())
}
