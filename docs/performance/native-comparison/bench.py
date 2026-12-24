"""Runs each program in each mode and prints what the process used per second.

Usage: python3 bench.py rxui,gpui,rune,appkit,swiftui,metal idle,one,all SECONDS REPEATS
"""
import ctypes, os, select, statistics, subprocess, sys, time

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


def run(app, mode, seconds):
    env = {**os.environ, "MODE": mode}
    process = subprocess.Popen(["./" + app], env=env, stdout=subprocess.PIPE)
    try:
        # A window may never report its first frame while the screen is locked.
        if not select.select([process.stdout], [], [], 5)[0]:
            sys.exit(f"{app} showed no window; unlock the screen")
        time.sleep(3)
        before, start = usage(process.pid), time.time()
        time.sleep(seconds)
        after, elapsed = usage(process.pid), time.time() - start
    finally:
        process.kill()
    instructions = after["instructions"] - before["instructions"]
    return instructions / 1e6 / elapsed, after["footprint"] / 1e6


apps, modes = sys.argv[1].split(","), sys.argv[2].split(",")
seconds, repeats = float(sys.argv[3]), int(sys.argv[4])
print("mode,app,million_instructions_per_second,footprint_mb")
for mode in modes:
    runs = {app: [] for app in apps}
    for _ in range(repeats):
        for app in apps:
            runs[app].append(run(app, mode, seconds))
    for app in apps:
        rate, memory = (statistics.median(column) for column in zip(*runs[app]))
        print(f"{mode},{app},{rate:.2f},{memory:.1f}", flush=True)
