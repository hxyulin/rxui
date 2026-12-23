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

Recorded on 2026-12-24 on Apple M5 Max and macOS 27.2. `Base` is the commit before the
inspector, with the same benchmark. Values are the median of 1,000 frames in µs, and
the lowest of five interleaved runs, because other work was running on the machine
(load average 7 to 11).

| Rows | Case | Base | Feature off | Closed | Open |
| ---: | --- | ---: | ---: | ---: | ---: |
| 100 | idle | 42.9 | 43.6 | 41.7 | 74.8 |
| 100 | pointer | 44.6 | 44.7 | 43.0 | 80.2 |
| 100 | update | 84.5 | 85.5 | 85.7 | 194.2 |
| 1,000 | idle | 184.8 | 188.7 | 190.7 | 244.8 |
| 1,000 | pointer | 198.5 | 205.2 | 203.0 | 313.6 |
| 1,000 | update | 604.6 | 614.0 | 621.0 | 1,691.3 |

The instructions that a whole run retires vary less than its times. They include the
setup of the benchmark:

| | Base | Feature off | Closed | Open |
| --- | ---: | ---: | ---: | ---: |
| Instructions, median of five runs (billions) | 36.97 | 37.02 | 36.78 | 71.52 |

Feature off and closed are within 1% of the base in instructions and within 4% in time.
This benchmark cannot tell such differences from those between two builds. Without the
feature, the binary has no symbol of the inspector.

Closed, the inspector reads the clock a few times per frame to record its times. Open,
an update collects every element again, which takes most of the extra time with 1,000
rows. Frames without a change of the content reuse the elements.
