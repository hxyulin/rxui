"""Makes medians per frame from the lines of bench.py or bench_linux.py.

Usage: python3 summary.py macos|linux runs.csv > results.csv
"""
import csv, statistics, sys

LINUX = "frames instructions cpu compositor driver memory gpu_memory compositor_gpu_memory".split()
MACOS = "frames instructions cpu compositor gpu compositor_gpu shown layers memory".split()
# These are per second in the runs, and per frame here. Without frames, they stay per second.
WORK = {"instructions", "cpu", "compositor", "driver", "gpu", "compositor_gpu"}
UNITS = {"instructions": "million", "frames": "per_second", "shown": "per_second", "layers": "per_second"}

fields = {"linux": LINUX, "macos": MACOS}[sys.argv[1]]
runs = {}
for mode, app, *values in csv.reader(open(sys.argv[2])):
    runs.setdefault((mode, app), []).append(dict(zip(fields, map(float, values))))
print("mode,app", *(f"{f}_{UNITS.get(f, 'mb' if 'memory' in f else 'ms')}" for f in fields), sep=",")
for (mode, app), rows in runs.items():
    each = lambda row, f: row[f] / row["frames"] if f in WORK and row["frames"] > 1 else row[f]
    print(mode, app, *(f"{statistics.median(each(row, f) for row in rows):.3f}" for f in fields), sep=",")
