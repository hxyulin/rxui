"""Runs each program in each mode and prints one line per run. `summary.py` makes medians.

A frame is a window buffer that the program drew, or a surface that RXUI filled with the CPU. For
AppKit and SwiftUI it is a pass of the main loop that drew layers. `shown` counts the buffers that
Metal reports as shown, so it is 0 for programs without Metal buffers. The CPU time of the window
server comes from `ps`, in steps of 10 ms. It also serves all other programs.

Usage: python3 bench.py rxui,gpui,rune,appkit,swiftui,metal one,all SECONDS REPEATS > runs.csv
Instead of SECONDS and REPEATS, `pictures` saves two pictures of each program as APP-MODE-N.png.
"""
import ctypes, os, re, select, struct, subprocess, sys, tempfile, time

FIELDS = """user system idle_wakeups interrupt_wakeups pageins wired resident footprint start
exit child_user child_system child_idle child_interrupt child_pageins child_elapsed read
written qos1 qos2 qos3 qos4 qos5 qos6 qos7 billed serviced logical_writes max_footprint
instructions""".split()
libproc = ctypes.CDLL("/usr/lib/libproc.dylib")
ratio = (ctypes.c_uint32 * 2)()
ctypes.CDLL("/usr/lib/libSystem.dylib").mach_timebase_info(ratio)


def output(*command):
    return subprocess.run(command, capture_output=True, text=True).stdout


def usage(pid):
    """`proc_pid_rusage` of version 6, whose fields follow a 16-byte UUID."""
    raw = (ctypes.c_uint8 * 1024)()
    assert libproc.proc_pid_rusage(pid, 6, raw) == 0
    size = 8 * len(FIELDS)
    values = (ctypes.c_uint64 * len(FIELDS)).from_buffer_copy(bytes(raw)[16 : 16 + size])
    return dict(zip(FIELDS, values))


def cpu_ms(use):
    return (use["user"] + use["system"]) * ratio[0] / ratio[1] / 1e6


def server_ms(pid):
    minutes, seconds = output("ps", "-o", "time=", "-p", str(pid)).strip().rsplit(":", 1)
    hours, _, minutes = minutes.rpartition(":")
    return (int(hours or 0) * 3600 + int(minutes) * 60 + float(seconds)) * 1e3


def gpu_ms(*pids):
    """GPU time of processes, as the driver counts it."""
    total = dict.fromkeys(pids, 0)
    for client in output("ioreg", "-r", "-d1", "-c", "AGXDeviceUserClient").split("+-o ")[1:]:
        owner = re.search(r'"pid (\d+),', client)
        if owner and int(owner[1]) in total:
            total[int(owner[1])] += sum(map(int, re.findall(r'"accumulatedGPUTime"=(\d+)', client)))
    return [total[pid] / 1e6 for pid in pids]


def counts(path):
    with open(path, "rb") as file:
        return struct.unpack("5Q", file.read(40))


def check_screen():
    # `run.sh try` also runs behind a locked screen, where frames do not count.
    if os.environ.get("TRY"):
        return
    session = output("ioreg", "-n", "Root", "-d1", "-a")
    if re.search(r"CGSSessionScreenIsLocked</key>\s*<true/>", session):
        sys.exit("the screen is locked")


def start(app, mode, path, **more):
    check_screen()
    env = {**os.environ, "MODE": mode, "FRAMES": path, "DYLD_INSERT_LIBRARIES": "./frames.dylib", **more}
    process = subprocess.Popen(["./" + app], env=env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    if not select.select([process.stdout], [], [], 8)[0]:
        process.kill()
        sys.exit(f"{app} showed no window")
    return process


def run(app, mode, seconds):
    path = os.path.join(tempfile.mkdtemp(), "frames")
    process = start(app, mode, path)
    pid = process.pid
    try:
        # The driver keeps memory for some seconds after the last frame of an idle window.
        time.sleep(7 if mode == "idle" else 2.5)
        gpu, server, before, seen, begin = gpu_ms(pid, windows), server_ms(windows), usage(pid), counts(path), time.time()
        time.sleep(seconds)
        after, last, elapsed = usage(pid), counts(path), time.time() - begin
        server = server_ms(windows) - server
        gpu = [b - a for a, b in zip(gpu, gpu_ms(pid, windows))]
        # The calls for these three take time too.
        whole = time.time() - begin
    finally:
        process.kill()
        process.wait()
    taken, shown, layers, passes, surfaces = ((b - a) / elapsed for a, b in zip(seen, last))
    frames = passes if app in ("appkit", "swiftui") else max(taken, surfaces)
    if taken > 1 and shown < 0.95 * taken:
        print(f"{app} {mode}: only {shown:.0f} of {taken:.0f} frames were shown", file=sys.stderr)
    instructions = (after["instructions"] - before["instructions"]) / 1e6 / elapsed
    cpu = (cpu_ms(after) - cpu_ms(before)) / elapsed
    return frames, instructions, cpu, server / whole, gpu[0] / whole, gpu[1] / whole, shown, layers, after["footprint"] / 1e6


apps, modes = sys.argv[1].split(","), sys.argv[2].split(",")
if sys.argv[3] == "pictures":
    for app in apps:
        for mode in modes:
            process = start(app, mode, os.path.join(tempfile.mkdtemp(), "frames"), PICTURE=f"{app}-{mode}")
            end = time.time() + 12
            while not os.path.exists(f"{app}-{mode}-2.png") and time.time() < end:
                time.sleep(0.2)
            time.sleep(0.2)
            if time.time() > end:
                print(f"{app} {mode}: no second picture", file=sys.stderr)
            process.kill()
            process.wait()
            pictures = [open(name, "rb").read() for n in (1, 2) if os.path.exists(name := f"{app}-{mode}-{n}.png")]
            if len(pictures) == 2 and pictures[0] == pictures[1]:
                print(f"{app} {mode}: both pictures are the same, so no new frame appeared", file=sys.stderr)
    sys.exit()
windows = int(re.search(r"(\d+) \S*WindowServer", output("ps", "-Ao", "pid,comm"))[1])
seconds, repeats = float(sys.argv[3]), int(sys.argv[4])
for mode in modes:
    for _ in range(repeats):
        for app in apps:
            print(mode, app, *(f"{value:.3f}" for value in run(app, mode, seconds)), sep=",", flush=True)
