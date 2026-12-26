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

## Linux

A Ryzen 9 9950X3D with a GeForce RTX 5090, in a KDE session of its own without a screen, at 60 frames per
second. Recorded on 2026-12-26 with GPUI 0.3.0 at `c267f38` and Rune at `fe9b5cf`. Each number is the median of
three runs of 2.5 seconds, and all threads count.

> **Preliminary.** RXUI 0.3 is at `2f402b4` here, and `all-resize` and `idle` are missing, because another
> program used the computer. The numbers of `c12c04f` will replace these.

RXUI 0.3 ran with a repair of [a busy loop](#a-busy-loop-in-rxui-03). Without it, RXUI 0.3 loses.

Millions of instructions per frame, without those in the kernel:

| Mode | RXUI, CPU | RXUI, GPU | RXUI 0.2.0 | GPUI | Rune |
| --- | ---: | ---: | ---: | ---: | ---: |
| `one` | 0.13 | 0.26 | 3.4 | 2.2 | 4.2 |
| `all` | 9.9 | 3.1 | 21.0 | 36.3 | 23.9 |
| `one-resizes` | 0.37 | 0.34 | 4.4 | 2.4 | 4.7 |

CPU time in ms per frame, with the kernel, for the program and then for the compositor:

| Mode | RXUI, CPU | RXUI, GPU | RXUI 0.2.0 | GPUI | Rune |
| --- | ---: | ---: | ---: | ---: | ---: |
| `one` | 0.23 + 0.46 | 0.41 + 0.43 | 1.03 + 0.48 | 0.83 + 0.38 | 0.95 + 0.53 |
| `all` | 1.06 + 0.53 | 0.71 + 0.47 | 2.63 + 0.42 | 3.62 + 0.36 | 2.95 + 0.44 |
| `one-resizes` | 0.31 + 0.53 | 0.41 + 0.40 | 1.16 + 0.46 | 1.04 + 0.49 | 1.03 + 0.45 |

Memory in MB in `all`:

| | RXUI, CPU | RXUI, GPU | RXUI 0.2.0 | GPUI | Rune |
| --- | ---: | ---: | ---: | ---: | ---: |
| Main memory of the program | 32 | 129 | 268 | 144 | 152 |
| GPU memory of the program | 0 | 68 | 64 | 81 | 63 |
| GPU memory of the compositor | 49 | 39 | 39 | 39 | 49 |

- **All programs showed 60 frames per second.** The time per frame says how much room is left.
- **With all labels changing, the CPU renderer costs RXUI more than the GPU does**: 3.2 times the instructions and
  1.5 times the CPU time. Filling the pixels is this difference.
- **The compositor pays little for the CPU renderer.** It needs up to 0.13 ms more per frame than with RXUI, GPU, and
  10 MB more GPU memory, which is about one picture of the window. Its times differ by up to 0.1 ms between equal
  runs, so smaller differences mean nothing. Its memory is as high with Rune, whose reason is not known.
- The graphics driver has threads in the kernel. They took at most 0.05 ms per frame with any program.
- Main memory contains a share of the libraries, and all pixels that a program shares with the compositor.
- The time that the GPU itself works is not measured.

### A busy loop in RXUI 0.3

While labels change, RXUI 0.3 keeps a whole CPU core busy on Wayland if the compositor supports input methods, as KDE
does: 924 ms of CPU time per second in `one`, against 52 for GPUI. An idle window is not affected, and macOS does not
have this code. The loop is in RXUI at `2f402b4` and still in the code of `c12c04f`.

`turn` in `host/linux/mod.rs` clones the handle that wakes the event loop, once per pass. Dropping the clone wakes the
loop too, so each pass starts the next one. Creating the handle only once repairs it. In a first test, the UI thread
then needed 9 ms per second in `one` and not 674.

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
