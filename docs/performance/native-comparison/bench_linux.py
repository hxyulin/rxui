"""Like bench.py, for a Wayland session on Linux with `perf` and an NVIDIA GPU.

Usage: python3 bench_linux.py rxui,gpui,rune idle,one,all

It counts the commits of the window's surface in a run of its own, because the log that names
them takes work to write.
"""
import os, re, select, statistics, subprocess, sys, time


def start(app, mode, log=None):
    env = {**os.environ, "MODE": mode, **({"WAYLAND_DEBUG": "1"} if log else {})}
    errors = open(log, "w") if log else subprocess.DEVNULL
    process = subprocess.Popen(["./" + app], env=env, stdout=subprocess.PIPE, stderr=errors)
    if not select.select([process.stdout], [], [], 8)[0]:
        process.kill()
        sys.exit(f"{app} showed no window")
    time.sleep(3)
    return process


def frames(app, mode, seconds):
    log = app + ".log"
    commits = lambda: len(re.findall(r"wl_surface[@#]\d+\.commit", open(log, errors="replace").read()))
    process = start(app, mode, log)
    before, begin = commits(), time.time()
    time.sleep(seconds)
    after, elapsed = commits(), time.time() - begin
    process.kill()
    process.wait()
    return (after - before) / elapsed


def run(app, mode, seconds):
    process = start(app, mode)
    command = ["perf", "stat", "-x,", "-e", "instructions:u", "-p", str(process.pid), "sleep", str(seconds)]
    out = subprocess.run(command, capture_output=True, text=True).stderr
    instructions = next(float(line.split(",")[0]) for line in out.splitlines() if line[:1].isdigit())
    table = subprocess.run("nvidia-smi", capture_output=True, text=True).stdout
    memory = re.search(rf"\s{process.pid}\s.*?(\d+)MiB", table)
    process.kill()
    process.wait()
    return instructions / 1e6 / seconds, int(memory[1]) * 1.048576 if memory else 0


print("mode,app,million_instructions_per_second,frames_per_second,million_instructions_per_frame,gpu_mb")
for mode in sys.argv[2].split(","):
    for app in sys.argv[1].split(","):
        rate, memory = (statistics.median(column) for column in zip(*(run(app, mode, 3) for _ in range(3))))
        shown = frames(app, mode, 3)
        print(f"{mode},{app},{rate:.1f},{shown:.1f},{rate / shown if shown > 1 else 0:.3f},{memory:.0f}", flush=True)
