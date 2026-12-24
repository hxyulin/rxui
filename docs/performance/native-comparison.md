# Comparison with AppKit, SwiftUI and Metal

Four small programs show the same 1100×520 window at scale 2. One has 400 labels in
AppKit, one in SwiftUI and one in RXUI. The fourth has no labels: it clears the window with
Metal and presents it, which is the least that a program with its own renderer can do.

| Mode | What happens |
| --- | --- |
| `idle` | A label and a button, with no input |
| `one` | One of 400 labels changes, 120 times per second |
| `all` | All 400 labels change, 120 times per second |

Recorded on 2026-12-24 on an Apple M5 Max with macOS 27.2, on mains power and with other
programs running. Active RXUI modes ran at `729e584`, idle ones at `83a64a9`.

## CPU work

Millions of instructions per second in the process. Instructions depend much less on other
load and on the CPU speed than time does.

| Mode | AppKit | SwiftUI | RXUI | Metal alone |
| --- | ---: | ---: | ---: | ---: |
| `idle` | 0.3 | 0.3 | 0.2 | 0.2 |
| `one` | 274 | 584 | 572 | 70 |
| `all` | 13,156 | 13,389 | 5,775 | 70 |

- An idle RXUI window does as little as an idle AppKit window.
- AppKit does half the work of RXUI for one small change, because it redraws only that
  label. RXUI paints the whole window again from prepared text.
- RXUI does less than half the work when everything changes. AppKit and SwiftUI also spent
  about 0.8 s of CPU time per second there, so they may have skipped changes.

The system draws part of an AppKit or SwiftUI window in another process, which these numbers
leave out.

## Memory

Memory footprint in MB, as Activity Monitor shows it.

| Mode | AppKit | SwiftUI | RXUI | Metal alone |
| --- | ---: | ---: | ---: | ---: |
| `idle` | 18 | 22 | 53 | 34 |
| `one` | 37 | 42 | 267 | 228 |
| `all` | 70 | 58 | 268 | 228 |

Most of the memory of an animating RXUI window belongs to Metal and its window buffers: the
program without labels needs 228 MB. RXUI reaches about 400 MB for a moment while it starts.

## Repeating it

The [sources](native-comparison) are beside this page. The machine needs an unlocked screen,
because a hidden RXUI window does not draw. Put `rxui.rs` in a package that depends on `rxui`
with the `native` feature, build it in release mode, and copy it beside the others:

```sh
swiftc -O -parse-as-library appkit.swift -o appkit
swiftc -O -parse-as-library swiftui.swift -o swiftui
swiftc -O -parse-as-library metal.swift -o metal
python3 bench.py appkit,swiftui,rxui,metal idle,one,all 5 3 > results.csv
```

[results.csv](native-comparison/results.csv) has the numbers above. They are medians of one to
three runs of an earlier version of `bench.py`, and `rxui.rs` had more modes then.
