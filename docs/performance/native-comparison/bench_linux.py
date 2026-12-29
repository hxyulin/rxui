"""Like bench.py, for a KWin session of its own on Linux with `perf` and an NVIDIA GPU.

Usage: python3 bench_linux.py rxui,gpui,rune one,all SECONDS REPEATS PID_OF_KWIN >> runs.csv

Prints one line per run, and `summary.py` makes medians from them. All threads count. `perf`
counts instructions only in user space, but CPU time also in the kernel. A run of its own
counts the frames, because the log that names them takes work to write.
"""
import glob, os, re, select, subprocess, sys, time
from collections import Counter


def start(app, mode, log=None):
    env = {**os.environ, "MODE": mode, **({"WAYLAND_DEBUG": "1"} if log else {})}
    errors = open(log, "w") if log else subprocess.DEVNULL
    process = subprocess.Popen(["./" + app], env=env, stdout=subprocess.PIPE, stderr=errors)
    if not select.select([process.stdout], [], [], 8)[0] or not process.stdout.read(1):
        stop(process)
        sys.exit(f"{app} showed no window")
    time.sleep(2.5)
    if process.poll() is not None:
        sys.exit(f"{app} exited during warmup with {process.returncode}")
    return process


def stop(process):
    process.kill()
    process.wait()
    time.sleep(0.3)


def frames(app, mode, seconds):
    """Commits per second of the surface that has most of them."""
    log = f"/tmp/{app}-{os.getpid()}.log"
    process = start(app, mode, log)
    before, begin = os.path.getsize(log), time.time()
    time.sleep(seconds)
    after, elapsed = os.path.getsize(log), time.time() - begin
    stop(process)
    with open(log, "rb") as file:
        file.seek(before)
        text = file.read(after - before).decode(errors="replace")
    os.remove(log)
    commits = Counter(re.findall(r"(wl_surface[@#]\d+)\.commit", text))
    return max(commits.values(), default=0) / elapsed


def cpu_ms(pid):
    """CPU time of all threads of a process that live now."""
    total = 0
    for path in glob.glob(f"/proc/{pid}/task/*/schedstat"):
        with open(path) as file:
            total += int(file.read().split()[0])
    return total / 1e6


def driver_ms():
    """CPU time of the threads that the graphics driver has in the kernel."""
    names = subprocess.run(["ps", "-eo", "pid=,comm="], capture_output=True, text=True).stdout
    return sum(cpu_ms(line.split()[0]) for line in names.splitlines() if re.search(r"nvidia|nv_|UVM", line))


def gpu_mb(pid):
    table = subprocess.run("nvidia-smi", capture_output=True, text=True).stdout
    memory = re.search(rf"\s{pid}\s.*?(\d+)MiB", table)
    return int(memory[1]) * 1.048576 if memory else 0


def memory_mb(pid):
    """Private memory, a share of the libraries, and shared memory as a whole: the compositor
    maps the pixels too, but the program made them."""
    field = lambda text, name: int(re.search(rf"^{name}:\s+(\d+)", text, re.M)[1])
    rollup, status = open(f"/proc/{pid}/smaps_rollup").read(), open(f"/proc/{pid}/status").read()
    return (field(rollup, "Pss") - field(rollup, "Pss_Shmem") + field(status, "RssShmem")) * 1024 / 1e6


def run(app, mode, seconds):
    process = start(app, mode)
    pid = process.pid
    try:
        before = cpu_ms(kwin), driver_ms()
        command = ["perf", "stat", "-x,", "-e", "instructions:u,task-clock", "-p", str(pid), "sleep", str(seconds)]
        out = subprocess.run(command, capture_output=True, text=True).stderr
        after = cpu_ms(kwin), driver_ms()
        numbers = [float(line.split(",")[0]) for line in out.splitlines() if line[:1].isdigit()]
        if len(numbers) != 2:
            sys.exit(f"perf did not count: {out}")
        memory = memory_mb(pid), gpu_mb(pid), gpu_mb(kwin)
    finally:
        stop(process)
    compositor, driver = ((b - a) / seconds for a, b in zip(before, after))
    return numbers[0] / 1e6 / seconds, numbers[1] / seconds, compositor, driver, *memory


apps, modes, kwin = sys.argv[1].split(","), sys.argv[2].split(","), sys.argv[5]
seconds, repeats = float(sys.argv[3]), int(sys.argv[4])
for mode in modes:
    shown = {app: frames(app, mode, seconds) for app in apps}
    for repeat in range(repeats):
        # Rotate first place so a cold machine does not always favor the same app.
        offset = repeat % len(apps)
        for app in apps[offset:] + apps[:offset]:
            values = run(app, mode, seconds)
            print(mode, app, f"{shown[app]:.1f}", *(f"{v:.3f}" for v in values), sep=",", flush=True)
