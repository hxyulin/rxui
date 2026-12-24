# Live dashboard frames

The `dashboard` benchmark times whole frames of a debugging tool that shows live
charts, value tables and logs. Data arrives on every frame, and the view is rebuilt
from it. The report compares `434e650` with the benchmark added ("before") with
`84db6c7` ("after").

At 120 frames per second a frame has 8.33 ms.

## How it was measured

Recorded on 2026-12-24 on an Apple M5 Max with 18 CPUs and 128 GB, macOS 27.2, Metal and
Rust 1.100.1, on mains power. The window is 1280×820 at scale 2 and has no surface. CPU time
covers the data update, `Ui::prepare`, `UiPainter::prepare`, encoding and submission.
Frame time also waits for the GPU. Neither includes presentation.

Each run times 300 frames per scenario. Builds alternate within each scenario, for five
rounds. Tables show the median of the five runs and their range. The raw files record
the run and the load average, which stayed between 1.6 and 7.4.

```sh
cargo bench -p rxui --bench dashboard --features rendering -- --system-fonts --frames 300 --lines segments
cargo bench -p rxui --bench dashboard --features rendering -- --system-fonts --frames 300 --lines trace
cargo bench -p rxui --bench dashboard --features rendering -- --system-fonts --frames 300 --paced workspace
```

Scenario names select what runs. `--lines` chooses how charts draw: `segments` builds
line segments on the CPU, `points` sends every sample to a `PointBuffer`, and `trace`
uses `Trace`. `--paced` waits for the next 120 Hz tick between frames.

Raw data: [before](dashboard/before.csv), after [with charts](dashboard/after-segments.csv),
[without charts](dashboard/after.csv), [with `Trace`](dashboard/after-trace.csv),
[with raw points](dashboard/after-points.csv), and [paced](dashboard/paced.csv).

## Scenarios

- `charts_*`: 1, 4 or 12 charts with four lines each, ten seconds of history and a
  two-second view.
- `history_zoom`, `history_pan`: a long history that zooms or pans.
- `crosshair`: a cursor moves over the charts.
- `rows_*`: 100 or 1,000 values, of which a few or all change.
- `cells_400_one`, `cells_400_all`: 400 labels, each a view of its own, of which one or
  all change.
- `logs_tail`, `logs_back`: a growing log, followed or scrolled back.
- `workspace`: four charts, 32 changing values and a log in docked panels. `_burst`
  sends four batches of samples per frame. `_unchanged` redraws without new data.
  `_splitter` drags a divider and `_resize` resizes the window.
- `containers_live`: 80 cards that each pick a layout with `cx.container_width`.
  `containers_splitter` drags a divider so that the cards cross that breakpoint.

## Results

### CPU time per frame, p50 (ms)

| Scenario | Before | After | After, with `Trace` |
| --- | --- | --- | --- |
| `charts_1` | 0.65 (0.64–0.65) | 0.39 (0.39–0.40) | 0.12 (0.12–0.12) |
| `charts_4` | 2.53 (2.52–2.54) | 1.46 (1.44–1.47) | 0.35 (0.35–0.35) |
| `charts_12` | 7.42 (7.29–7.46) | 4.21 (4.13–4.21) | 0.97 (0.97–0.97) |
| `history_zoom` | 1.48 (1.47–1.51) | 1.35 (1.32–1.38) | 0.17 (0.17–0.18) |
| `history_pan` | 2.17 (2.16–2.17) | 1.90 (1.88–1.91) | 0.32 (0.32–0.32) |
| `crosshair` | 2.65 (2.63–2.66) | 1.49 (1.48–1.50) | 0.38 (0.38–0.38) |
| `workspace` | 6.70 (6.54–6.72) | 2.14 (2.12–2.17) | 0.99 (0.97–1.00) |
| `workspace` at 60 Hz | 6.71 (6.56–7.08) | 2.14 (2.11–2.14) | 0.99 (0.97–0.99) |
| `workspace_burst` | 6.66 (6.53–7.11) | 2.14 (2.12–2.48) | 0.98 (0.98–1.23) |
| `workspace_unchanged` | 1.50 (1.49–1.76) | 1.50 (1.49–1.67) | 0.48 (0.48–0.56) |
| `workspace_splitter` | 6.93 (6.81–6.96) | 2.59 (2.56–4.81) | 1.42 (1.40–1.62) |
| `workspace_resize` | 6.54 (6.45–6.60) | 2.47 (2.44–2.51) | 1.31 (1.29–1.32) |
| `rows_100_few` | 0.39 (0.38–0.41) | 0.38 (0.38–0.39) | — |
| `rows_100_all` | 1.73 (1.73–1.73) | 0.54 (0.54–0.54) | — |
| `rows_1000_few` | 0.38 (0.38–0.39) | 0.38 (0.38–0.38) | — |
| `rows_1000_all` | 1.74 (1.73–1.86) | 0.54 (0.54–0.58) | — |
| `logs_tail` | 9.26 (9.06–9.28) | 1.10 (1.08–1.11) | — |
| `logs_back` | 10.50 (10.28–11.42) | 1.22 (1.20–1.23) | — |
| `containers_live` | 5.47 (5.29–5.93) | 1.45 (1.43–1.76) | — |
| `containers_splitter` | 6.50 (6.36–6.53) | 2.54 (2.52–2.56) | — |

### CPU time per frame, p99 (ms)

| Scenario | Before | After | After, with `Trace` |
| --- | --- | --- | --- |
| `charts_1` | 0.71 (0.69–0.72) | 0.44 (0.42–0.46) | 0.16 (0.14–0.17) |
| `charts_4` | 2.74 (2.62–2.75) | 1.54 (1.53–1.64) | 0.42 (0.41–0.43) |
| `charts_12` | 7.72 (7.53–8.06) | 4.39 (4.36–4.62) | 1.08 (1.06–1.16) |
| `history_zoom` | 3.80 (3.79–3.84) | 3.66 (3.62–3.67) | 2.62 (2.60–2.86) |
| `history_pan` | 2.34 (2.27–2.37) | 1.97 (1.96–2.04) | 2.04 (2.00–2.07) |
| `crosshair` | 2.81 (2.76–2.86) | 1.57 (1.54–1.67) | 0.43 (0.42–0.44) |
| `workspace` | 7.03 (6.95–7.24) | 2.36 (2.21–2.48) | 1.05 (1.04–1.28) |
| `workspace` at 60 Hz | 7.01 (6.80–7.47) | 2.31 (2.22–2.39) | 1.05 (1.03–1.08) |
| `workspace_burst` | 6.92 (6.82–7.49) | 2.38 (2.20–3.81) | 1.14 (1.04–1.44) |
| `workspace_unchanged` | 1.59 (1.55–1.93) | 1.58 (1.56–1.88) | 0.56 (0.50–0.64) |
| `workspace_splitter` | 7.46 (7.18–7.48) | 2.70 (2.67–5.73) | 2.01 (1.99–2.18) |
| `workspace_resize` | 7.15 (7.04–7.49) | 2.70 (2.63–2.76) | 1.47 (1.44–1.87) |
| `rows_100_few` | 0.52 (0.51–0.63) | 0.44 (0.44–0.45) | — |
| `rows_100_all` | 1.82 (1.78–1.92) | 0.57 (0.57–0.58) | — |
| `rows_1000_few` | 0.41 (0.40–0.49) | 0.41 (0.41–0.42) | — |
| `rows_1000_all` | 1.93 (1.79–2.11) | 0.58 (0.57–0.65) | — |
| `logs_tail` | 9.67 (9.45–10.11) | 1.19 (1.14–1.35) | — |
| `logs_back` | 11.06 (10.73–13.18) | 1.39 (1.26–1.46) | — |
| `containers_live` | 6.05 (5.99–6.62) | 1.58 (1.54–1.87) | — |
| `containers_splitter` | 7.50 (7.30–7.71) | 2.87 (2.77–3.08) | — |

### Frame time including the GPU, p99 (ms)

| Scenario | Before | After | After, with `Trace` |
| --- | --- | --- | --- |
| `charts_1` | 1.08 (1.07–1.11) | 0.78 (0.75–0.80) | 0.46 (0.44–0.48) |
| `charts_4` | 3.96 (3.73–4.04) | 2.68 (2.67–2.74) | 0.88 (0.87–0.88) |
| `charts_12` | 10.81 (10.62–11.07) | 6.44 (6.36–7.36) | 1.99 (1.98–2.03) |
| `history_zoom` | 5.74 (5.65–5.76) | 5.55 (5.52–5.61) | 3.91 (3.89–4.23) |
| `history_pan` | 4.04 (3.61–5.33) | 3.30 (3.27–3.49) | 3.22 (3.14–3.27) |
| `crosshair` | 4.39 (4.00–4.49) | 2.72 (2.71–3.04) | 0.88 (0.88–0.90) |
| `workspace` | 8.94 (8.84–9.13) | 3.44 (3.32–4.27) | 1.65 (1.56–2.85) |
| `workspace` at 60 Hz | 8.93 (8.69–9.35) | 3.35 (3.31–4.04) | 1.58 (1.54–1.60) |
| `workspace_burst` | 8.88 (8.61–9.35) | 4.07 (3.30–5.82) | 1.85 (1.56–2.96) |
| `workspace_unchanged` | 2.75 (2.74–3.71) | 2.76 (2.73–3.63) | 1.20 (0.95–2.15) |
| `workspace_splitter` | 9.34 (9.21–9.41) | 3.88 (3.86–8.14) | 3.23 (3.09–4.10) |
| `workspace_resize` | 9.09 (8.86–9.32) | 3.80 (3.75–4.38) | 2.13 (2.03–2.99) |
| `rows_100_few` | 0.83 (0.82–1.34) | 0.75 (0.74–0.76) | — |
| `rows_100_all` | 2.76 (2.74–2.89) | 0.90 (0.90–0.90) | — |
| `rows_1000_few` | 0.71 (0.70–1.16) | 0.71 (0.70–0.75) | — |
| `rows_1000_all` | 2.89 (2.75–3.21) | 0.92 (0.90–1.33) | — |
| `logs_tail` | 10.97 (10.78–11.32) | 1.61 (1.57–1.95) | — |
| `logs_back` | 12.29 (12.05–13.70) | 2.02 (1.67–2.10) | — |
| `containers_live` | 7.71 (7.53–7.75) | 2.62 (2.57–3.03) | — |
| `containers_splitter` | 9.39 (9.08–9.49) | 3.87 (3.79–4.52) | — |

### Frames over 8.33 ms (%)

| Scenario | Before | After | After, with `Trace` |
| --- | --- | --- | --- |
| `charts_12` | 100.0 (100.0–100.0) | 0.0 (0.0–0.0) | 0.0 (0.0–0.0) |
| `workspace` | 52.0 (26.3–55.3) | 0.0 (0.0–0.0) | 0.0 (0.0–0.0) |
| `workspace` at 60 Hz | 52.0 (25.7–100.0) | 0.0 (0.0–0.0) | 0.0 (0.0–0.0) |
| `workspace_burst` | 45.7 (29.3–87.0) | 0.0 (0.0–0.0) | 0.0 (0.0–0.0) |
| `workspace_splitter` | 90.0 (71.0–93.7) | 0.0 (0.0–0.0) | 0.0 (0.0–0.0) |
| `workspace_resize` | 34.0 (27.0–50.7) | 0.0 (0.0–0.0) | 0.0 (0.0–0.0) |
| `logs_tail` | 100.0 (100.0–100.0) | 0.0 (0.0–0.0) | — |
| `logs_back` | 100.0 (100.0–100.0) | 0.0 (0.0–0.0) | — |
| `containers_splitter` | 37.7 (33.7–43.3) | 0.0 (0.0–0.0) | — |

Scenarios that never exceeded the budget are left out of the last table.

`rows_100_few`, `rows_1000_few` and, without `Trace`, `workspace_unchanged` did not change
beyond the spread.

## Unchanged frames, 2026-12-24

A window whose content looks the same no longer draws. `workspace_unchanged` evaluates
the view and finds nothing to repaint. It takes 0.31 ms of CPU time instead of 1.58 ms,
and no GPU time instead of 1.2 ms. `rows_1000_few` changes rows that are scrolled out of
view, so it draws nothing either: 0.24 ms instead of 0.38 ms of CPU time. Each number is
the p50 of one unpaced run of 300 frames.

`workspace_hover` moves the pointer between two rows of the signal tree, so a frame is
drawn for a small change. Before, it uploaded all chart lines again. Now each frame
uploads only the bytes that differ from the last one. The table has the p50 times in ms,
as the median of four interleaved runs and their range, on a machine with other load.

| `workspace_hover` | Before | After |
| --- | --- | --- |
| Submission, with uploads | 0.62 (0.59–0.75) | 0.23 (0.18–0.30) |
| CPU time per frame | 1.40 (1.36–1.64) | 1.11 (0.94–1.41) |
| CPU time per frame, with `Trace` | 0.23 | 0.23 |

A drawn frame still repaints the whole window. With `Trace` that takes 0.1 ms to encode
and 0.1 ms to submit. Repainting only a part would need a copy of every window's content
in GPU memory.

## Small changes and memory, 2026-12-24

A frame that changes one label still draws the whole window, so its cost depends on how
cheaply everything else is drawn again. Three changes help:

- Neighboring labels of up to 42 glyphs become one GPU draw.
- Painting an element looks it up once instead of about ten times.
- On GPUs that share memory with the CPU, such as those of Apple silicon, RXUI writes
  vertices directly into buffers the GPU reads. Before, wgpu copied each upload with a
  GPU command.

CPU time per frame, as the lowest p50 of three interleaved runs of 400 frames, and
instructions per frame:

| Scenario | CPU before (ms) | CPU after (ms) | Instructions before (M) | After (M) |
| --- | --- | --- | --- | --- |
| `cells_400_one` | 0.26 | 0.17 | 6.4 | 3.8 |
| `cells_400_all` | 0.53 | 0.44 | 12.7 | 10.1 |
| `workspace_hover` | 0.89 | 0.84 | 23.5 | 21.4 |
| `workspace` | 2.29 | 1.80 | 98.5 | 84.5 |

184 frames from all scenarios have the same pixels before and after.

The direct writes also save memory, because the Metal driver keeps about 130 MB for as
long as an application copies uploads. The table has the memory footprint of a release
build with a 1100×520 window at scale 2, from one run each:

| Window | Before (MB) | After (MB) |
| --- | --- | --- |
| 400 labels, one changes 120 times per second | 402 | 267 |
| 400 labels, all change 120 times per second | 403 | 268 |
| Idle for 14 seconds | 65 | 48 |

A window of the same size drawn with Metal alone takes 228 MB while it animates. Idle
memory is lower because RXUI no longer keeps the shaping data of every installed font.
All builds still reach about 410 MB for a moment while they start.

`Trace` used to append new points to a buffer of its own, which needs a copy, since the
GPU can be reading that buffer. It now keeps its points in main memory, and each draw
uploads those in view. A window with 16 live traces went from 387 to 272 MB. The scenarios
with live traces take 2 to 16% less CPU time. Where only the view or something else changes,
a trace costs about 1 µs more per draw. 96 frames have the same pixels before and after.

`PointBuffer` still copies. An application that updates one on every frame does not save
the 130 MB.

## What made the difference

- Generic monospace text resolved its font again for every word by scanning every
  fixed-pitch font on the system. It now resolves once to an installed face. In an
  earlier comparison on a busier machine this alone cut the p50 CPU time of `workspace`
  from 8.5–10.4 ms to 4.6–5.0 ms.
- A list with a fixed row height was described again for each appended row. Logs gain
  most from this and the font change.
- Changed labels each created their own buffer and staging copy. Small labels now upload
  in one write.
- Round line joins use three triangles instead of eight.
- `Trace` reduces samples to a few points per pixel and reads only new ones.

## Paced frames

Unpaced frames run back to back. An application at 120 frames per second sleeps between
frames, and the same work then takes longer, probably because macOS lowers the CPU speed.
In the same build, `workspace` with `Trace` takes 0.99 ms of CPU time unpaced and
3.0–4.7 ms paced. Less work per frame can even take longer. Compare builds with the
unpaced tables, and judge the frame budget with this one. Values are the median of three
runs and their range.

| Scenario | Build | CPU p99 (ms) | Frame p99 (ms) | Over 8.33 ms (%) |
| --- | --- | --- | --- | --- |
| `charts_12` | Before | 8.64 (7.52–10.90) | 11.86 (10.60–14.39) | 100.0 (100.0–100.0) |
| `charts_12` | After | 5.44 (5.06–7.41) | 8.27 (7.80–10.82) | 0.7 (0.0–37.0) |
| `charts_12` | After, with `Trace` | 4.29 (2.92–4.67) | 8.58 (8.31–11.43) | 2.0 (1.0–3.7) |
| `workspace` | Before | 7.30 (6.98–10.12) | 9.20 (8.91–12.27) | 56.0 (53.0–100.0) |
| `workspace` | After | 3.58 (2.92–5.93) | 5.50 (4.83–9.81) | 0.0 (0.0–3.0) |
| `workspace` | After, with `Trace` | 5.31 (5.08–5.47) | 7.75 (7.46–7.82) | 0.0 (0.0–0.0) |
| `workspace_splitter` | Before | 7.07 (7.07–7.13) | 9.08 (9.05–9.17) | 78.3 (75.0–79.0) |
| `workspace_splitter` | After | 5.43 (5.39–5.45) | 7.76 (7.74–7.86) | 0.0 (0.0–0.0) |
| `workspace_splitter` | After, with `Trace` | 6.29 (5.98–6.65) | 8.74 (8.35–9.13) | 2.0 (1.3–3.0) |
| `workspace_resize` | Before | 7.54 (6.89–7.77) | 9.48 (8.84–9.67) | 33.0 (25.0–54.0) |
| `workspace_resize` | After | 5.50 (5.47–5.71) | 7.81 (7.67–7.86) | 0.0 (0.0–0.0) |
| `workspace_resize` | After, with `Trace` | 6.21 (6.18–6.35) | 8.51 (8.51–8.67) | 2.7 (1.7–4.0) |
| `containers_splitter` | Before | 9.67 (7.23–10.14) | 11.69 (9.20–12.23) | 66.0 (33.7–72.0) |
| `containers_splitter` | After | 5.82 (4.35–6.48) | 7.57 (5.88–8.34) | 0.3 (0.0–1.3) |

After the changes, p99 is inside the budget or within a few percent of it. The
unpaced frame time shows the headroom of the hardware, not of a running application. A
machine half as fast would need the unpaced p99 to stay below about 4 ms. `workspace`
with `Trace` meets that at 1.65 ms.

## How to draw chart lines

Medians of p50 / p99 in ms:

| Scenario | Time | Segments | Raw points (one run) | `Trace` |
| --- | --- | --- | --- | --- |
| `charts_1` | CPU | 0.39 / 0.44 | 0.15 / 0.34 | 0.12 / 0.16 |
| `charts_1` | Frame | 0.73 / 0.78 | 1.06 / 1.47 | 0.41 / 0.46 |
| `charts_4` | CPU | 1.46 / 1.54 | 0.38 / 0.50 | 0.35 / 0.42 |
| `charts_4` | Frame | 2.08 / 2.68 | 1.41 / 2.30 | 0.80 / 0.88 |
| `charts_12` | CPU | 4.21 / 4.39 | 0.95 / 1.09 | 0.97 / 1.08 |
| `charts_12` | Frame | 5.92 / 6.44 | 3.56 / 4.19 | 1.89 / 1.99 |
| `history_zoom` | CPU | 1.35 / 3.66 | 0.20 / 1.01 | 0.17 / 2.62 |
| `history_zoom` | Frame | 2.09 / 5.55 | 3.78 / 6.96 | 0.69 / 3.91 |
| `history_pan` | CPU | 1.90 / 1.97 | 0.36 / 0.51 | 0.32 / 2.04 |
| `history_pan` | Frame | 3.13 / 3.30 | 4.55 / 4.76 | 0.92 / 3.22 |

- Segments cost CPU time for every visible sample on every frame.
- Raw points are cheap on the CPU, but the GPU draws every sample. Zooming and panning a
  long history takes longer per frame than with segments.
- `Trace` has the shortest frames in every row. Its p99 CPU time is above that of raw
  points in `history_pan` and `history_zoom`, where it reads the samples around the view
  again.

Images of noise, sine waves, zigzags, gaps, single samples, steps and large timestamps
look the same as segments when `Trace` draws with round joins. Bevel joins thin out
noise, and miter joins add spikes. Reduction and GPU storage belong in RXUI. Axes,
legends, cursors and units belong in the application.

## Tried and dropped

- An iterator over samples in `TraceSource`. Reading by index was faster.
- A margin of one view width on each side of a `Trace`. Reading it again took longer.
- Bevel and miter joins as the recommended style, for the reasons above.

## Remaining costs

Rebuilding, reconciling and laying out the whole view on every tick is now the largest
part of a workspace frame. Text measurement and command submission follow.

## Not measured

Presentation. The display was locked during the measurements, so no window could
present frames. These numbers do not show what frame rate a window reaches.
