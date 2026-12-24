# Declarative core CPU baseline

Recorded on 2026-10-06 on Apple M3 Pro/macOS, Rust 1.98.1, optimized Cargo bench
profile, default layout feature. This is the historical baseline before native hosting/tasks/scrolling.
The later [host and scrolling check](host-scroll.md) records the native-host slice;
[accessibility measurements](accessibility.md) record the editing/semantics slice. Three runs use the measured source fingerprints in [elements/metadata.json](elements/metadata.json). The machine was
an interactive development machine, without CPU affinity or an isolated load;
the ranges include scheduling variation. GPU/native features were disabled.

Reproduce with:

```sh
cargo bench -p rxui --bench elements --locked
cargo bench -p rxui --bench state --locked
```

The elements benchmark warms up for 20 operations, then times 20 batches of 100
operations per case. Values below are microseconds per operation averaged inside
each batch. Median ranges span the three runs; p95 is the largest run's p95 batch
average. These are not individual-event latency percentiles.

| Workload | Labels | Median range (µs) | Largest p95 (µs) |
| --- | ---: | ---: | ---: |
| Idle prepare | 16 | 0.033–0.035 | 0.035 |
| Unchanged description rebuilt | 16 | 6.497–6.707 | 7.117 |
| Keyed reorder | 16 | 9.188–9.284 | 9.711 |
| One label changed | 16 | 9.009–9.352 | 9.621 |
| Idle prepare | 256 | 0.031–0.036 | 0.037 |
| Unchanged description rebuilt | 256 | 94.731–95.909 | 98.948 |
| Keyed reorder | 256 | 135.445–154.501 | 177.256 |
| One label changed | 256 | 131.044–141.174 | 177.665 |
| Idle prepare | 1,000 | 0.031–0.040 | 0.040 |
| Unchanged description rebuilt | 1,000 | 381.169–412.666 | 483.396 |
| Keyed reorder | 1,000 | 533.594–565.567 | 641.705 |
| One label changed | 1,000 | 518.000–633.378 | 795.347 |

The root View describes a flex column containing all labels with integer keys.
Descriptions allocate owned strings and a child collection. Unchanged-description
work conservatively dirties the root with a no-op update, then constructs,
validates and reconciles the same description. Counters verify no extra text
measurement or Taffy layout computation. Keyed reorder rotates the collection;
counter assertions verify no new or removed node identities. One-label update
changes the text for key zero, while still rebuilding the root's entire description.

Idle preparation has no child components, dirty description, changed constraints
or external measurement generation. It skips reconstruction, paint-order traversal
and layout, explaining its tiny cost. With mounted child components, idle dirty
checking scans those components. None of these idle timings includes the work
required to paint a newly acquired surface.

Text measurement is a deterministic byte-length formula, not real shaping.
Changed text triggers relevant leaf measurement, but root description construction,
reconciliation and column layout remain proportional to collection size. This
baseline is not a virtualization or large-document scalability result. It supports
continuing with measured consumer workloads and component boundaries, rather than
assuming a one-field update makes a large root description constant-time.

The matching state-runtime runs place bound listener dispatch at 46.8–54.5 ns
and update plus tracked evaluation at 230.3–239.4 ns median batch averages.
Variation and optimizer effects in these small cases prevent claiming a speedup
over the [initial state baseline](state-runtime.md). The declarative integration
has not introduced a measured order-of-magnitude increase in those state cases.

Raw results are [elements run 1](elements/elements-run-1.csv),
[run 2](elements/elements-run-2.csv), [run 3](elements/elements-run-3.csv),
and matching [state run 1](elements/state-run-1.csv),
[run 2](elements/state-run-2.csv), [run 3](elements/state-run-3.csv).
No real font shaping, rasterization, atlas uploads, GPU preparation/recording,
native event processing, presentation or allocation counts are timed here.

Independent behavior checks cover unchanged measurement/layout, keyed identity,
child dependencies, removal/disposal, focus/capture, retry after errors/panic and
reflow. An opt-in native GPU test verifies color-only changes retain geometry and
glyph uploads, records actual UI draws, and rejects stale text resources before
recording. The window example was checked for keyboard activation, resize and
background completion. These checks establish the boundaries needed for later
end-to-end UI performance measurements.

## Positions after a layout

Recorded on 2026-12-24 on macOS, Rust 1.98.1, optimized build with thin LTO, in
thousands of instructions for a whole offscreen frame. 400 labels without a fixed size
sit in 20 rows, or in rows of small nested boxes. A changed label can change its width.

After a layout, RXUI writes the bounds, clip and visibility of elements. It skips a
subtree if no box in it got another layout or scroll offset, and if its own position,
clip and visibility stayed the same. One changed label then moves only its own row.

| Labels that change | Boxes | Every element visited | Unchanged subtrees skipped |
| --- | --- | ---: | ---: |
| None | Rows | 1,412 | 1,407 |
| One | Rows | 2,202 | 1,957 |
| All | Rows | 36,247 | 36,357 |
| None | Nested | 1,468 | 1,469 |
| One | Nested | 2,320 | 1,957 |
| All | Nested | 39,935 | 39,979 |

If all labels change, the comparison finds nothing to skip and costs a little.

## Boxes before texts

Recorded on 2026-12-24 with the same setup, on Metal. Each of the 400 labels now has a
background.

A GPU draw holds only boxes or only glyphs, so a box, its text and the next box take
three draws. RXUI lets texts wait while it draws the boxes that follow, and then draws
the texts together. The pixels stay the same, because a box that touches the ink of a
waiting text makes RXUI draw the waiting texts first. The ink includes the shadow and
the decorations.

These also end the waiting:

- a clip that cuts the box or text, if the current scissor would show something else
- other rounded clips
- an image, or a custom element that does not state where it paints
- a text input, a scrollbar, a slider or a splitter
- text with links, and text so long that RXUI prepares it in parts
- an element with a visible focus ring
- an opacity layer, and the end of one
- 32 waiting texts, which bounds the comparisons for each box

A clip that cuts nothing does not count, so the cells of a table share draws. If many
containers hold both a text that fits and one that is cut, sharing would change the
scissor twice for each. RXUI counts these changes, and uses the own clip of each container
while that is cheaper. Stroked icons state where they paint. Each icon still takes one
draw, but the texts around it stay together. Filled icons end the waiting.

| Labels that change | Rows | Text right after its box | Boxes before texts |
| --- | --- | ---: | ---: |
| None | Plain | 9,513 | 2,544 |
| One | Plain | 10,077 | 3,112 |
| All | Plain | 45,225 | 38,247 |

Labels without a background stay within 1%: 1,392 instead of 1,416 if none changes, and
36,966 instead of 36,850 if all do.

Real screens gain less, because they hold fewer texts with boxes and more of other
things. These are the gallery at three scroll offsets and the dashboard example, in the
dark theme. The light theme needs the same draws, or one draw more or less while
scrolling. A frame without changes stands for one that only a caret or a pointer causes.

| Screen | Frame | GPU draws | Record | Submit | Whole frame |
| --- | --- | ---: | ---: | ---: | ---: |
| Gallery, top | No change | 109 → 77 | 737 → 778 | 1,354 → 1,089 | 2,398 → 2,174 |
| Gallery, top | One value | 109 → 77 | 737 → 777 | 1,352 → 1,086 | 11,268 → 11,062 |
| Gallery, top | Scroll | 124 → 79 | 785 → 818 | 1,484 → 1,097 | 3,789 → 3,438 |
| Gallery, middle | No change | 154 → 99 | 845 → 874 | 1,598 → 1,069 | 2,743 → 2,243 |
| Gallery, middle | One value | 154 → 99 | 846 → 874 | 1,599 → 1,072 | 11,581 → 11,090 |
| Gallery, middle | Scroll | 152 → 99 | 865 → 877 | 1,589 → 1,044 | 3,887 → 3,377 |
| Gallery, bottom | No change | 88 → 75 | 744 → 746 | 1,114 → 979 | 2,158 → 2,026 |
| Gallery, bottom | One value | 88 → 75 | 744 → 745 | 1,114 → 978 | 10,975 → 10,851 |
| Gallery, bottom | Scroll | 111 → 98 | 826 → 846 | 1,208 → 1,082 | 3,414 → 3,304 |
| Dashboard | No change | 70 → 31 | 1,524 → 1,540 | 809 → 683 | 2,370 → 2,259 |
| Dashboard | One value | 70 → 31 | 1,524 → 1,541 | 814 → 688 | 5,026 → 4,916 |
| Dashboard | Scroll | 70 → 32 | 1,528 → 1,544 | 808 → 686 | 6,005 → 5,892 |
| Dashboard | New samples | 70 → 31 | 1,524 → 1,541 | 817 → 691 | 6,078 → 5,970 |

Preparation is the rest of a frame and stays the same.

Cells that clip their texts are the hardest case. Each of these frames has 400 cells of
40 × 18 without a background, and nothing changes. Cells that all cut their text gain
nothing and pay 2% for the comparison.

| Texts in each cell | GPU draws | Whole frame |
| --- | ---: | ---: |
| One that fits | 400 → 1 | 2,528 → 1,319 |
| One, cut in every fourth cell | 400 → 201 | 2,578 → 2,022 |
| One that is cut | 400 → 400 | 2,714 → 2,780 |
| One that fits and one that is cut | 403 → 405 | 3,430 → 3,528 |
| Two that fit around one that is cut | 403 → 405 | 3,549 → 3,686 |
