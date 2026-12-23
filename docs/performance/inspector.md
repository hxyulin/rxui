# Inspector cost

CPU cost of a frame with the [inspector](../inspector.md) not compiled, closed and
open. The `inspector` benchmark times input, `Ui::prepare`, `UiPainter::prepare` and
encoding on a headless device. Each row of the page has two labels and a button.
`idle` prepares and paints an unchanged page, `pointer` moves the pointer first, and
`update` changes one row first.

Reproduce with:

```sh
cargo bench -p rxui --bench inspector --features rendering
cargo bench -p rxui --bench inspector --features rendering,devtools
```

Recorded on 2026-12-24 on Apple M5 Max and macOS 27.2. Values are the median of 1,000
frames in µs. `Base` is the commit before the inspector, with the same benchmark.
`Base` and `Feature off` are the lowest of five interleaved runs, `Closed` and `Open`
the lowest of three later ones. Other work was running on the machine (load average 5
to 11).

| Rows | Case | Base | Feature off | Closed | Open |
| ---: | --- | ---: | ---: | ---: | ---: |
| 100 | idle | 42.9 | 43.6 | 45.0 | 55.6 |
| 100 | pointer | 44.6 | 44.7 | 46.8 | 61.0 |
| 100 | update | 84.5 | 85.5 | 87.1 | 204.9 |
| 1,000 | idle | 184.8 | 188.7 | 189.3 | 204.8 |
| 1,000 | pointer | 198.5 | 205.2 | 200.0 | 274.0 |
| 1,000 | update | 604.6 | 614.0 | 583.0 | 1,536.5 |

`Open` is the panel as it opens. The Frames tab is not measured. It also asks for a
second frame after each one.

The instructions that a whole run retires vary less than its times. They include the
setup of the benchmark:

| | Base | Feature off | Closed | Open |
| --- | ---: | ---: | ---: | ---: |
| Instructions, median (billions) | 36.97 | 37.02 | 37.32 | 65.80 |

Feature off and closed are within 1% of the base in instructions and within 5% in time.
This benchmark cannot tell such differences from those between two builds. Without the
feature, the binary has no symbol of the inspector.

Closed, the inspector reads the clock a few times per frame to record its times. Open,
an update collects every element again, which takes most of the extra time with 1,000
rows. Frames without a change of the content reuse the elements. The lists lay out only
the rows in view.
