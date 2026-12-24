# Comparison with GPUI, Rune, AppKit and SwiftUI

Six small programs show the same 1100×520 window at scale 2. Five have 400 labels, in RXUI,
GPUI, Rune, AppKit and SwiftUI. The sixth has no labels: it clears the window with Metal and
presents it, which is the least that a program with its own renderer can do.

| Mode | What happens |
| --- | --- |
| `idle` | A label and a button, with no input |
| `one` | One of 400 labels changes, 120 times per second |
| `all` | All 400 labels change, 120 times per second |

Each label has a fixed size, and gets a text that no other label had shortly before. Each
program updates its labels in the way its framework provides for frequent changes: an entity
per label in RXUI, a cached view per label in GPUI, a `LiveText` per label in Rune, a text
field per label in AppKit, and an observable object per label in SwiftUI.

Recorded on 2026-12-24 on an Apple M3 Pro with macOS 27.2, on battery power, with RXUI at
`f09060e`, GPUI 0.3.0 at `c267f38` and Rune at `fe9b5cf`. Each number is the median of three
runs of four seconds. RXUI, and GPUI with `all`, ran some minutes after the others.
Rune ran again beside RXUI, and its numbers with changing labels differed by less than 2%.

## CPU work

Millions of instructions per second in the process. Instructions depend much less on other
load and on the CPU speed than time does.

| Mode | RXUI | GPUI | Rune | AppKit | SwiftUI | Metal alone |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `idle` | 0.3 | 0.2 | 0.3 | 0.2 | 0.2 | 0.3 |
| `one` | 520 | 648 | 507 | 469 | 874 | 100 |
| `all` | 3,317 | 4,760 | 2,658 | 13,399 | 14,346 | 100 |

- An idle window does almost nothing in any of them.
- For one small change AppKit does the least. It redraws only that label. Rune needs 1.08
  times and RXUI 1.11 times the work of AppKit.
- When everything changes, Rune does the least, and RXUI needs 1.2 times its work. On a
  faster M5 Max AppKit and SwiftUI spent 0.8 s of CPU time per second there, so they may skip
  changes.
- RXUI measures a new text, and does not lay out again if the text fits the fixed size of its
  label. In a label without one, it does so only if the size is the same. This comparison does
  not cover such labels.
- `f09060e` did not measure the text for that, so it missed texts that no longer fit. The
  correction adds 3% to the work of a frame with `all` in a similar benchmark, and nothing
  measurable with `one`.

RXUI, GPUI and Rune draw with Metal in their own process. AppKit and SwiftUI draw text into
layers, and another process of the system puts these on the screen. These numbers leave out
the work and the memory of that process.

## Memory

Memory footprint in MB, as Activity Monitor shows it.

| Mode | RXUI | GPUI | Rune | AppKit | SwiftUI | Metal alone |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `idle` | 49 | 45 | 44 | 19 | 24 | 32 |
| `one` | 167 | 161 | 157 | 41 | 45 | 149 |
| `all` | 167 | 162 | 167 | 70 | 53 | 149 |

Most of the memory of an animating window that draws itself belongs to the Metal driver. On
an M5 Max, a
program that clears its window at least twice per second uses 220 MB, and 201 MB if the window
is a hundredth of the size. The same program without a render pass uses 15 MB. The driver
frees this memory some seconds after the last frame.

An idle RXUI window uses 17 MB more than the Metal program on the M3 Pro. On the M5 Max, 9 MB
of the difference are a second window buffer, 3.5 MB belong to wgpu's device, and about 2 MB
to RXUI's own state. RXUI reaches about 370 MB for a moment while it starts, because the
driver also takes about 120 MB for some seconds after the first copy to the GPU.

## Linux

The three portable programs on a Ryzen 9 9950X3D with a GeForce RTX 5090, in a KDE session
without a screen at 60 frames per second. One run of three seconds each, with the same
revisions.

| Millions of instructions per second | RXUI | GPUI | Rune |
| --- | ---: | ---: | ---: |
| `one` | 205 | 290 | 249 |
| `all` | 1,160 | 2,245 | 1,433 |

With all labels changing, RXUI holds 43 MB of graphics memory, GPUI 59 MB and Rune 42 MB.
GPUI did not cache its views for `all` here. On the M3 Pro that costs it 4%.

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
python3 bench.py rxui,gpui,rune,appkit,swiftui,metal idle,one,all 4 3 > results.csv
```

[results.csv](native-comparison/results.csv) has the numbers above. `chart.py` draws them for the
README.
