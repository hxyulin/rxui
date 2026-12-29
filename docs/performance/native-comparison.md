# Comparison with GPUI, Rune, AppKit and SwiftUI

Small programs show the same 1100×520 window at scale 2 with 400 labels, in RXUI, GPUI, Rune, AppKit and
SwiftUI. On macOS, one more only clears its window with Metal, which is the least that a program with its own
renderer can do.

| Mode | What happens |
| --- | --- |
| `idle` | A label and a button, with no input |
| `one` | One of 400 labels changes, 120 times per second |
| `all` | All 400 labels change, 120 times per second |
| `one-resizes`, `all-resize` | The same, with texts that get longer and shorter in labels without a fixed size, so the labels after them move |

In `one` and `all` each label has a fixed size. No label gets a text that another one had shortly before.
On a screen with 60 frames per second, two changes fall into one frame.

Each program updates its labels in the way its framework provides for frequent changes:

| | How a label changes |
| --- | --- |
| RXUI 0.3 | A `Value` per label. A thread sends a message for each change |
| RXUI 0.2.0 | An entity per label |
| GPUI | A cached view per row. A view per label takes more than twice the work if one label changes |
| Rune | A `LiveText` per label |
| AppKit | A text field per label |
| SwiftUI | An observable object per label |

## The CPU and the GPU

RXUI 0.3 is in the tables twice, because an application can choose:

- **RXUI, CPU** is the default, `Rendering::Auto`. The CPU also fills all pixels.
- **RXUI, GPU** is `Rendering::Gpu`: wgpu on Linux and Metal on macOS.

GPUI, Rune and RXUI 0.2.0 let the GPU fill the pixels. **So the instructions of RXUI, CPU contain work that
is missing in the numbers of the others.** Compare RXUI, GPU with them to compare the frameworks. In turn, a
program that draws with the CPU leaves a copy to the compositor, which has a column of its own below.

## What each one is built on

This compares whole frameworks. Their text and layout code differs too:

| | Text | Layout | Drawing |
| --- | --- | --- | --- |
| RXUI 0.3 | a trimmed copy of cosmic-text 0.19 | its own | its own on the CPU, Metal, or wgpu 31 |
| RXUI 0.2.0 | cosmic-text 0.19 | Taffy 0.17 | wgpu 31 |
| GPUI on macOS | Core Text | Taffy 0.16.1 | its own Metal renderer |
| GPUI on Linux | cosmic-text 0.19 | Taffy 0.16.1 | wgpu 31 |
| Rune | its own | its own | its own |
| AppKit, SwiftUI | the system's | the system's | the system's, partly in another process |

Each program uses the default font of its framework.

## RXUI 0.2 and 0.3 before rc.1

On 2026-12-29 the same Linux machine ran tag `v0.2.0` (`204d5cf3`) and the 0.3 development
snapshot `62c94a2e`. This snapshot precedes the RC version change and the final API fixes.
Both builds used Rust 1.101.0, thin LTO and one codegen unit. A dedicated KWin session ran at
60 Hz with scale 2. The window had 2200 × 1040 physical pixels. Each program updated at 120 Hz.
The three runs of each workload rotated the order of the applications. Each run recorded 2.5 seconds
after 2.5 seconds of warmup. A separate run counted Wayland surface commits.

| Application CPU time per frame, ms | 0.2 wgpu | 0.3 CPU | 0.3 wgpu |
| --- | ---: | ---: | ---: |
| One fixed label changes | 1.228 | 0.287 | 0.570 |
| All 400 change | 3.288 | 0.879 | 0.885 |
| One changes width | 1.434 | 0.343 | 0.668 |
| All 400 change width | 4.170 | 1.097 | 0.530 |

These are medians of `perf` task-clock time divided by the measured frame rate.
The CPU renderer reached 59.6 commits/s when one label changed width. All other cases reached 60.
The compositor and GPU have separate work. These numbers do not measure input latency or GPU time.

| User-space CPU instructions per frame, millions | 0.2 wgpu | 0.3 CPU | 0.3 wgpu |
| --- | ---: | ---: | ---: |
| One fixed label changes | 3.425 | 0.111 | 0.254 |
| All 400 change | 20.903 | 5.905 | 2.615 |
| One changes width | 4.428 | 0.237 | 0.311 |
| All 400 change width | 48.218 | 8.510 | 4.194 |

On the same wgpu path, 0.3 used 53–87% less application CPU time per frame across these cases.
The CPU renderer had the lowest median time for individual labels. Treat the two 0.3 renderers as
tied for 400 fixed labels. With wgpu the three observations ranged from 0.591 to 0.932 ms per frame.
The working memory estimate in that case was 267 MB for 0.2, 32 MB for 0.3 CPU and 129 MB for 0.3 wgpu.
These workloads measure label updates. They do not predict 3D or video throughput.

Recompute the tables from [all 36 samples](native-comparison/runs-0.2-0.3-linux.csv) in the
`native-comparison` directory with `python3 summary.py linux runs-0.2-0.3-linux.csv`.

## Linux

A Ryzen 9 9950X3D with a GeForce RTX 5090, in a KDE session of its own without a screen, at 60 frames per
second. Recorded on 2026-12-26 with RXUI 0.3 at `5093b63`, GPUI 0.3.0 at `c267f38` and Rune at `fe9b5cf`.
Each number is the median of three runs of 2.5 seconds, in an order that changed. All threads count. No other
program used the GPU, and the load average was below 2.

Millions of instructions per frame, without those in the kernel:

| Mode | RXUI, CPU | RXUI, GPU | RXUI 0.2.0 | GPUI | Rune |
| --- | ---: | ---: | ---: | ---: | ---: |
| `one` | 0.13 | 0.26 | 3.4 | 2.2 | 4.2 |
| `all` | 9.9 | 3.1 | 21.0 | 36.3 | 24.0 |
| `one-resizes` | 0.37 | 0.34 | 4.4 | 2.4 | 4.7 |
| `all-resize` | 13.0 | 5.2 | 48.3 | 42.8 | 48.7 |

CPU time in ms per frame, with the kernel, for the program and then for the compositor:

| Mode | RXUI, CPU | RXUI, GPU | RXUI 0.2.0 | GPUI | Rune |
| --- | ---: | ---: | ---: | ---: | ---: |
| `one` | 0.20 to 0.25 + 0.44 | 0.44 + 0.46 | 0.90 + 0.41 | 0.81 + 0.38 | 0.95 + 0.53 |
| `all` | 1.05 + 0.53 | 0.67 + 0.47 | 3.10 + 0.53 | 3.81 + 0.44 | 3.04 + 0.48 |
| `one-resizes` | 0.31 + 0.53 | 0.50 + 0.49 | 1.31 + 0.53 | 0.99 + 0.48 | 1.12 + 0.55 |
| `all-resize` | 1.29 + 0.50 | 0.80 + 0.42 | 4.43 + 0.36 | 4.30 + 0.42 | 4.91 + 0.48 |

If the times of a program differed by more than 15%, the round that was furthest off ran again, at most twice. One
still differed by 25%, so the table shows its range.

Memory in MB:

| | RXUI, CPU | RXUI, GPU | RXUI 0.2.0 | GPUI | Rune |
| --- | ---: | ---: | ---: | ---: | ---: |
| Program, `idle` | 22 | 123 | 255 | 132 | 140 |
| Program, `all` | 32 | 128 | 266 | 143 | 151 |
| Program, on the GPU | 0 | 68 | 64 | 81 | 63 |
| Compositor, on the GPU | 49 | 39 | 39 | 39 | 49 |

- **All programs showed 60 frames per second** in all modes with changes. The time per frame says how much room is
  left. An idle window took at most 0.2 ms of CPU time per second in any program.
- **If much changes, the CPU renderer costs RXUI more than the GPU does**: 3.2 times the instructions and 1.6 times
  the CPU time in `all`. A profile shows where they go: about half of its instructions fill pixels, and a third of
  all are in one function that copies the pixels of glyphs that were drawn before.
- **If one label changes, the CPU renderer is the cheaper one**, because nothing has to be told to a GPU.
- **With the same kind of drawing**, RXUI, GPU takes 6% to 14% of the instructions of GPUI and Rune, and 16% to 54%
  of their CPU time.
- **The compositor pays little for the CPU renderer.** Its time differs by at most 0.08 ms per frame between RXUI,
  CPU and RXUI, GPU, which is less than between equal runs. It needs 10 MB more GPU memory, about one picture of
  the window. It needs as much with Rune, for a reason that is not known.
- The graphics driver has threads in the kernel. They took at most 0.05 ms per frame with any program.
- The memory of a program contains a share of the libraries, and all pixels that it shares with the compositor.
- The time that the GPU itself works is not measured.

## macOS

> **Missing.** The numbers of macOS will be here. The run has to happen on an unlocked screen.

A frame of RXUI, GPUI, Rune or Metal alone is a picture of the window that the program made. A frame of AppKit or
SwiftUI is a pass of the main loop that drew layers. These two draw text into layers, and the window server puts
these on the screen. It also shows the pictures of RXUI, CPU without Metal in the program. So `bench.py` records the
CPU and GPU time of the window server too, which serves all other programs as well.

## What changed in the method

These points were unfair or wrong in the comparison of RXUI 0.2:

- The programs on Linux ran at scale 1, although the page said scale 2. Four times the pixels cost the CPU renderer
  most, so this would have favored RXUI 0.3.
- Only instructions were compared on Linux. CPU time, main memory and the compositor were missing.
- Memory on Linux was only that on the GPU.

## Repeating it

The [sources](native-comparison) are beside this page. The machine needs an unlocked screen, because hidden windows
do not draw. Put each Rust file in a package of its own, and build it in release mode with thin LTO and one codegen
unit:

- `rxui.rs` depends on `rxui`. Its package has a feature `gpu`, which turns on `rxui/wgpu` on Linux and nothing on
  macOS. Build it without this feature as `rxui`, and with it as `rxui-gpu`.
- `rxui-020.rs` depends on `rxui` 0.2.0 with the feature `native`.
- `gpui.rs` depends on `gpui` and `gpui_platform` with the feature `font-kit`. Without Xcode's `metal` tool, add
  `runtime_shaders`, as this recording did.
- `rune.rs` depends on `rune` from its repository.

```sh
swiftc -O -parse-as-library appkit.swift -o appkit
swiftc -O -parse-as-library swiftui.swift -o swiftui
swiftc -O -parse-as-library metal.swift -o metal
clang -O2 -fobjc-arc -dynamiclib frames.m -framework AppKit -framework Metal \
  -framework QuartzCore -framework IOSurface -o frames.dylib
python3 bench.py rxui,rxui-gpu,rxui-020,gpui,rune,appkit,swiftui,metal \
  one,all,one-resizes,all-resize 3 3 > runs.csv
python3 summary.py macos runs.csv > results.csv
python3 chart.py
```

`bench.py` loads `frames.dylib` into each program to count its frames. On Linux, `bench_linux.py` counts them in the
Wayland log. It needs `perf`, an NVIDIA GPU, and the process number of a KWin session. Set the scale of its output to
2 with `kscreen-doctor`, because `--scale` of a virtual KWin only makes the output larger.

[results-linux.csv](native-comparison/results-linux.csv) has the medians of Linux. `chart.py` draws `results.csv`, the
medians of macOS, for the README.
