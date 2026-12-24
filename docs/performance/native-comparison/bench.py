"""Runs each program in each mode and prints what the process used per second and per frame.

A frame is a window buffer that the program drew or, for AppKit and SwiftUI, a pass of the main
loop that drew layers. `shown` counts the buffers that Metal reports as shown, and `layers` how
many layers AppKit and SwiftUI drew again, both per second.

Usage: python3 bench.py rxui,gpui,rune,appkit,swiftui,metal idle,one,all SECONDS REPEATS
"""
import ctypes, os, select, statistics, struct, subprocess, sys, tempfile, time

FIELDS = """user system idle_wakeups interrupt_wakeups pageins wired resident footprint start
exit child_user child_system child_idle child_interrupt child_pageins child_elapsed read
written qos1 qos2 qos3 qos4 qos5 qos6 qos7 billed serviced logical_writes max_footprint
instructions""".split()
libproc = ctypes.CDLL("/usr/lib/libproc.dylib")


def usage(pid):
    """`proc_pid_rusage` of version 6, whose fields follow a 16-byte UUID."""
    raw = (ctypes.c_uint8 * 1024)()
    assert libproc.proc_pid_rusage(pid, 6, raw) == 0
    size = 8 * len(FIELDS)
    values = (ctypes.c_uint64 * len(FIELDS)).from_buffer_copy(bytes(raw)[16 : 16 + size])
    return dict(zip(FIELDS, values))


def counts(path):
    with open(path, "rb") as file:
        return struct.unpack("4Q", file.read(32))


def run(app, mode, seconds):
    path = os.path.join(tempfile.mkdtemp(), "frames")
    env = {**os.environ, "MODE": mode, "FRAMES": path, "DYLD_INSERT_LIBRARIES": "./frames.dylib"}
    process = subprocess.Popen(["./" + app], env=env, stdout=subprocess.PIPE)
    try:
        # A window may never report its first frame while the screen is locked.
        if not select.select([process.stdout], [], [], 5)[0]:
            sys.exit(f"{app} showed no window; unlock the screen")
        time.sleep(3)
        before, seen, start = usage(process.pid), counts(path), time.time()
        time.sleep(seconds)
        after, last, elapsed = usage(process.pid), counts(path), time.time() - start
    finally:
        process.kill()
    instructions = after["instructions"] - before["instructions"]
    taken, shown, layers, passes = ((b - a) / elapsed for a, b in zip(seen, last))
    frames = passes if app in ("appkit", "swiftui") else taken
    if frames == taken and shown < 0.95 * taken:
        print(f"{app} {mode}: only {shown:.0f} of {taken:.0f} frames were shown; repeat this run", file=sys.stderr)
    rate = instructions / 1e6 / elapsed
    # An idle window draws nothing, so it has no work per frame.
    per_frame = rate / frames if frames > 1 else 0
    return rate, frames, per_frame, shown, layers, after["footprint"] / 1e6


apps, modes = sys.argv[1].split(","), sys.argv[2].split(",")
seconds, repeats = float(sys.argv[3]), int(sys.argv[4])
print("mode,app,million_instructions_per_second,frames_per_second,million_instructions_per_frame,shown_per_second,layers_per_second,footprint_mb")
for mode in modes:
    runs = {app: [] for app in apps}
    for _ in range(repeats):
        for app in apps:
            runs[app].append(run(app, mode, seconds))
    for app in apps:
        rate, frames, per_frame, shown, layers, memory = (statistics.median(column) for column in zip(*runs[app]))
        print(f"{mode},{app},{rate:.2f},{frames:.1f},{per_frame:.3f},{shown:.0f},{layers:.0f},{memory:.1f}", flush=True)
