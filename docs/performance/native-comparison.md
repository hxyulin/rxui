# Comparison with GPUI, Rune, AppKit and SwiftUI

Six small programs show the same 1100×520 window at scale 2. Five have 400 labels, in RXUI,
GPUI, Rune, AppKit and SwiftUI. The sixth has no labels: it clears the window with Metal and
presents it, which is the least that a program with its own renderer can do.

| Mode | What happens |
| --- | --- |
| `idle` | A label and a button, with no input |
| `one` | One of 400 labels changes, 120 times per second |
| `all` | All 400 labels change, 120 times per second |
| `one-resizes`, `all-resize` | The same, with texts that get longer and shorter in labels without a fixed size, so the labels after them move |

In `one` and `all` each label has a fixed size. No label gets a text that another one had
shortly before.

Each program updates its labels in the way its framework provides for frequent changes: an
entity per label in RXUI, a cached view per row in GPUI, a `LiveText` per label in Rune, a text
field per label in AppKit, and an observable object per label in SwiftUI. GPUI could also cache
a view per label, but with one changing label that takes more than twice the work.

## What each one is built on

This compares whole frameworks. Their text and layout code differs too:

| | Text | Layout | Drawing |
| --- | --- | --- | --- |
| RXUI | cosmic-text 0.19 | Taffy 0.17 | wgpu 31 |
| GPUI on macOS | Core Text | Taffy 0.16.1 | its own Metal renderer |
| GPUI on Linux | cosmic-text 0.19 | Taffy 0.16.1 | wgpu 31 |
| Rune | its own | its own | its own |
| AppKit, SwiftUI | the system's | the system's | the system's, partly in another process |

RXUI and GPUI share most of these on Linux, so the numbers from [Linux](#linux) say more about
the frameworks themselves. Each program uses the default font of its framework.

## CPU work

Recorded on 2026-12-24 on an Apple M3 Pro with macOS 27.2, on battery power, with RXUI at commit
`1a91477`, GPUI 0.3.0 at `c267f38` and Rune at `fe9b5cf`. Each number is the median of three runs
of four seconds. RXUI and GPUI ran again after the others. RXUI 0.2.0 ran both times, and its
numbers differed by at most 1%.

Millions of instructions per frame in the process. Instructions depend much less on other load
and on the CPU speed than time does.

| Mode | RXUI | GPUI | Rune | AppKit | SwiftUI | Metal alone |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `one` | 2.8 | 2.8 | 4.2 | 3.9 | 7.9 | 0.8 |
| `all` | 27.4 | 40.7 | 22.7 | 270 | 277 | 0.8 |
| `one-resizes` | 3.9 | 3.0 | 4.6 | 5.9 | 8.8 | 0.8 |
| `all-resize` | 56.4 | 46.4 | 48.5 | 344 | 261 | 0.8 |

RXUI 0.2.0 needs 4.3, 28.6, 5.2 and 57.9.

Frames per second:

| Mode | RXUI | GPUI | Rune | AppKit | SwiftUI | Metal alone |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `one`, `one-resizes` | 120 | 120 | 120 | 120 | 120 | 120 |
| `all` | 120 | 120 | 120 | 49 | 53 | 120 |
| `all-resize` | 120 | 120 | 120 | 39 | 57 | 120 |

- An idle window does almost nothing in any of them: at most 0.3 million instructions per
  second.
- For one small change RXUI and GPUI do the least. If the label resizes, GPUI does the least, and
  RXUI needs 1.3 times its work.
- When everything changes, Rune does the least. RXUI needs 1.2 times its work and GPUI 1.8 times.
  If the labels also resize, GPUI does the least, and RXUI needs 1.2 times its work.
- AppKit and SwiftUI cannot redraw 400 labels 120 times per second here. They skip changes, and
  each frame takes them 4.6 to 10 times the work of RXUI.
- In three of twelve runs where all labels change, only 72 of GPUI's 120 frames per second
  reached the screen. An earlier version of this page counted 120 frames in such runs of `all`
  and gave GPUI 25.3, although it did 38% less work per second. The numbers above come from runs
  that showed all frames.

A frame of RXUI, GPUI, Rune or Metal alone is a window buffer that the program drew. A frame of
AppKit or SwiftUI is a pass of the main loop that drew layers. These two draw text into layers,
and another process of the system puts these on the screen. The numbers leave out the work and
the memory of that process.

## Memory

Memory footprint in MB, as Activity Monitor shows it.

| Mode | RXUI | GPUI | Rune | AppKit | SwiftUI | Metal alone |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `idle` | 49 | 45 | 44 | 19 | 24 | 32 |
| `one` | 166 | 159 | 157 | 40 | 45 | 149 |
| `all` | 167 | 160 | 166 | 81 | 54 | 149 |
| `all-resize` | 168 | 160 | 168 | 57 | 58 | 149 |

Most of the memory of an animating window that draws itself belongs to the Metal driver. On
an M5 Max, a program that clears its window at least twice per second uses 220 MB, and 201 MB if
the window is a hundredth of the size. The same program without a render pass uses 15 MB. The
driver frees this memory some seconds after the last frame.

An idle RXUI window uses 17 MB more than the Metal program on the M3 Pro. On the M5 Max, 9 MB
of the difference are a second window buffer, 3.5 MB belong to wgpu's device, and about 2 MB
to RXUI's own state. RXUI reaches about 370 MB for a moment while it starts, because the
driver also takes about 120 MB for some seconds after the first copy to the GPU.

## Linux

The three portable programs on a Ryzen 9 9950X3D with a GeForce RTX 5090, in a KDE session
without a screen. All of them draw 60 frames per second. Each number is the median of three runs
of three seconds, recorded on 2026-12-25. GPUI and Rune have the same versions as above. RXUI
ran as version 0.2.0 and at `3ca4a87`.

| Millions of instructions per frame | RXUI `3ca4a87` | RXUI 0.2.0 | GPUI | Rune |
| --- | ---: | ---: | ---: | ---: |
| `one` | 1.5 | 3.4 | 2.2 | 4.1 |
| `all` | 10.7 | 21.0 | 36.3 | 23.9 |
| `one-resizes` | 1.9 | 4.4 | 2.4 | 4.1 |
| `all-resize` | 18.0 | 48.3 | 42.8 | 48.7 |

RXUI at `3ca4a87` does the least in all four modes. GPUI is second when one label changes or when
all labels resize, and RXUI does 32% and 58% less than it there. When all labels keep their size,
Rune is second, and RXUI does 55% less. Since 0.2.0, RXUI measures short text without the shaper,
places simple rows and columns without Taffy, and visits fewer elements when little changes.

RXUI holds 45 MB of graphics memory, GPUI 62 MB and Rune 44 MB.

## Repeating it

The [sources](native-comparison) are beside this page. The machine needs an unlocked screen,
because a hidden RXUI window does not draw. Put each Rust file in a package of its own, build
it in release mode with thin LTO and one codegen unit, and copy it beside the others:

- `rxui.rs` depends on `rxui` with the `native` feature.
- `gpui.rs` depends on `gpui` and `gpui_platform` with the `font-kit` feature. Without Xcode's
  `metal` tool, add `runtime_shaders`, as this recording did.
- `rune.rs` depends on `rune` from its repository.

```sh
swiftc -O -parse-as-library appkit.swift -o appkit
swiftc -O -parse-as-library swiftui.swift -o swiftui
swiftc -O -parse-as-library metal.swift -o metal
clang -O2 -fobjc-arc -dynamiclib frames.m -framework AppKit -framework Metal \
  -framework QuartzCore -o frames.dylib
python3 bench.py rxui,gpui,rune,appkit,swiftui,metal idle,one,all,one-resizes,all-resize 4 3 \
  > results.csv
```

`bench.py` loads `frames.dylib` into each program to count its frames. On Linux,
`bench_linux.py` counts them in the Wayland log.

[results.csv](native-comparison/results.csv) has the numbers from the M3 Pro. `chart.py` draws
them for the README.
