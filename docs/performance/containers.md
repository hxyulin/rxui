# Container cost

CPU cost of `Ui::prepare` with a [container](../layout.md#containers-content-chosen-from-its-own-size)
around every row, against the same rows without one. A row has five children when it is
wide and three when it is compact.

```sh
cargo bench -p rxui --bench containers
```

Recorded on 2026-12-24 on Apple M5 Max, macOS 27.2 and Rust 1.100.1. The benchmark
measures text with a stub and does no GPU work, so real text adds to both sides.
Batches alternate between the variants. Each run takes about five seconds. Values are
the median of eight runs in µs, with the lowest and highest run. The load average was
3 to 7, and one slow run sets most of the upper ends. The ratios are taken within
each run, so they vary less.

| Case, 200 rows | Without | With containers | Ratio |
| --- | ---: | ---: | ---: |
| First frame | 1,399 (1,284–2,067) | 2,008 (1,851–2,953) | 1.44 (1.42–1.44) |
| Nothing changed | 0.14 (0.13–0.17) | 10.4 (9.9–17.7) | 76 (72–106) |
| Resize, no breakpoint crossed | 393 (361–642) | 586 (539–1,001) | 1.49 (1.48–1.56) |
| Resize, `select` returns the width | 393 (361–642) | 1,630 (1,530–3,096) | 4.19 (4.06–4.82) |
| Every row crosses its breakpoint | 849 (769–1,336) | 1,578 (1,477–2,483) | 1.86 (1.80–1.92) |
| Owner updated | 438 (411–773) | 650 (619–1,189) | 1.49 (1.48–1.54) |
| Owner updated, rows are entities | 438 (411–773) | 103 (96–182) | 0.24 (0.23–0.24) |

In the crossing case the page without containers picks the variant from
`cx.window_size()`.

Medians per container, from the difference between the two sides:

| Case | 1 row | 20 rows | 200 rows |
| --- | ---: | ---: | ---: |
| Nothing changed | 0.06 µs | 0.05 µs | 0.05 µs |
| Resize, no breakpoint crossed | 0.9 µs | 1.0 µs | 1.0 µs |
| Every row crosses its breakpoint | 3.5 µs | 3.7 µs | 3.7 µs |

## What this means

- At rest a container costs one check for changes.
- A resize costs more because a container adds two elements to lay out: itself and the
  slot that holds its content.
- Select a breakpoint, not the width. Content that is built for every width costs
  about three times as much to resize.
- A crossing lays out twice, first with the old content to find the width. In a profile
  of 200 rows that cross together, the two layouts take 28% each and building the
  content takes 34%.
- An update of the owner builds the content of all its containers again. `build` gets
  the owner's state and may capture data, so RXUI cannot know that the result would be
  the same. Rows in entities of their own are left alone.

The [dashboard report](dashboard.md) has whole frames with 80 containers and real text.
