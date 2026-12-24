# Comparison with AppKit, SwiftUI and Metal

Four small programs show the same 1100×520 window at scale 2. One has 400 labels in
AppKit, one in SwiftUI and one in RXUI. The fourth has no labels: it clears the window with
Metal and presents it, which is the least that a program with its own renderer can do.

| Mode | What happens |
| --- | --- |
| `idle` | A label and a button, with no input |
| `one` | One of 400 labels changes, 120 times per second |
| `all` | All 400 labels change, 120 times per second |

Recorded on 2026-12-24 on an Apple M3 Pro with macOS 27.2, on battery power, with RXUI at
`c4f5762`. Each number is the median of three runs of four seconds.

## CPU work

Millions of instructions per second in the process. Instructions depend much less on other
load and on the CPU speed than time does.

| Mode | AppKit | SwiftUI | RXUI | Metal alone |
| --- | ---: | ---: | ---: | ---: |
| `idle` | 0.3 | 0.3 | 0.3 | 0.2 |
| `one` | 464 | 875 | 628 | 99 |
| `all` | 13,389 | 14,811 | 5,794 | 99 |

- An idle RXUI window does as little as an idle AppKit window.
- For one small change AppKit does the least. It redraws only that label, while RXUI paints
  the whole window again from prepared text. RXUI does 1.4 times the work of AppKit and 0.7
  times that of SwiftUI.
- When everything changes, RXUI does less than half the work of either. On a faster M5 Max
  AppKit and SwiftUI spent 0.8 s of CPU time per second there, so they may skip changes.

The system draws part of an AppKit or SwiftUI window in another process, which these numbers
leave out.

## Memory

Memory footprint in MB, as Activity Monitor shows it.

| Mode | AppKit | SwiftUI | RXUI | Metal alone |
| --- | ---: | ---: | ---: | ---: |
| `idle` | 19 | 24 | 49 | 32 |
| `one` | 41 | 45 | 167 | 149 |
| `all` | 73 | 58 | 168 | 149 |

Most of the memory of an animating RXUI window belongs to the Metal driver. On an M5 Max, a
program that clears its window at least twice per second uses 220 MB, and 201 MB if the window
is a hundredth of the size. The same program without a render pass uses 15 MB. The driver
frees this memory some seconds after the last frame. AppKit and SwiftUI let another process
draw, so it does not count for them.

An idle RXUI window uses 17 MB more than the Metal program on the M3 Pro. On the M5 Max, 9 MB
of the difference are a second window buffer, 3.5 MB belong to wgpu's device, and about 2 MB
to RXUI's own state. RXUI reaches about 370 MB for a moment while it starts, because the
driver also takes about 120 MB for some seconds after the first copy to the GPU.

## Repeating it

The [sources](native-comparison) are beside this page. The machine needs an unlocked screen,
because a hidden RXUI window does not draw. Put `rxui.rs` in a package that depends on `rxui`
with the `native` feature, build it in release mode, and copy it beside the others:

```sh
swiftc -O -parse-as-library appkit.swift -o appkit
swiftc -O -parse-as-library swiftui.swift -o swiftui
swiftc -O -parse-as-library metal.swift -o metal
python3 bench.py appkit,swiftui,rxui,metal idle,one,all 4 3 > results.csv
```

[results.csv](native-comparison/results.csv) has the numbers above. `chart.py` draws them for the
README.
