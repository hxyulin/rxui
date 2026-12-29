# What a frame costs in 0.3

The [latest desktop measurements](#closed-inspector-on-axiom) cover the cost of changing 400 labels.
The first table records the trial of 0.3 at `dfe152e` on 2026-12-26. All numbers are millions of CPU
instructions of the whole process per frame, as medians. They come from the tools `whole_frame` and
`core_cost` with one codegen unit. Small differences of up to 0.005 are noise. With wgpu on macOS they
are up to 0.04.

## Release budgets

Run `crates/rxui/tests/release_budget.sh` from the workspace root on Apple Silicon with `jq`.
The script builds the default features with one release codegen unit.
It also runs [the complete 400-label CPU frame](#changing-400-labels-on-axiom) in three processes.
At least two process medians must meet the existing three-million-instruction target.
The baseline is `cb9d03d2` on an M5 Max with Rust 1.101.0.

| Measure | Baseline | Limit |
| --- | ---: | ---: |
| Change one of 400 labels, thousands of instructions | 9.9 | 12 |
| Change all 400, thousands of instructions | 674.6 | 760 |
| Live heap bytes per row when adding 25,600 rows | 454 | 510 |
| `counter` executable bytes | 7,107,440 | 8,000,000 |

On 2026-12-29, the full CPU frame measured 2.952 million instructions in each of three runs
after the controls and renderer changes. The two core medians and bytes per row matched the baseline at the precision shown.
The counter grew by 224 bytes to 7,107,664 bytes.

The candidate at `fbfb849b` passed the same check on 2026-12-29. The three complete CPU frames
measured 2.876, 2.875 and 2.875 million instructions. The core medians were 9.9 thousand for one
label and 669.8 thousand for all 400. Live memory grew by 454 bytes per row. The counter was
7,107,824 bytes. These offscreen results precede the pointer cancellation change.
The [comparison with 0.2](native-comparison.md#rxui-02-and-03-before-rc1) measures live Linux windows separately.

`core_cost` uses fixed-width glyphs and measures only the core. It includes the cost of reading
the instruction counter. The row figure is the increase in live allocations after showing the rows,
divided by the row count. The executable excludes the app bundle. A missing or zero measurement fails
the check. Compare with the same compiler and linker when investigating a size change.

## Whole frames

On an M5 Max:

| | Target | CPU | Metal | wgpu |
| --- | ---: | ---: | ---: | ---: |
| 400 labels, one changes | 0.5 | 0.056 | 0.31 | 0.68 |
| 400 labels, one gets another width | 0.6 | 0.18 | 0.37 | 0.73 |
| 400 labels, all change | 3 | 4.46 | 1.90 | 2.27 |
| 400 labels, all get another width | | 6.55 | 3.09 | 3.54 |
| 25,600 labels, all change | | 406 | 75 | 75 |
| 10,000 rows, one comes or goes | | 3.90 | 4.20 | 4.45 |
| Dashboard, one number changes | | 0.063 | 0.33 | 0.64 |
| Dashboard, a line chart changes | | 1.12 | 0.80 | 1.16 |
| Dashboard, creation | | 3.11 | 3.36 | 3.88 |
| List, scrolls by 8 pixels | | 3.16 | 0.35 | 0.70 |
| List, all is drawn again at 2200x1040 | | 5.62 | 0.33 | 0.52 |

On Linux with an Intel chip and its own graphics. Only instructions of the program count there, and
not those of the system:

| | Target | CPU | wgpu |
| --- | ---: | ---: | ---: |
| 400 labels, one changes | 0.5 | 0.029 | 0.12 |
| 400 labels, one gets another width | 0.6 | 0.14 | 0.16 |
| 400 labels, all change | 3 | 4.96 | 1.99 |
| 400 labels, all get another width | | 7.64 | 3.40 |
| 10,000 rows, one comes or goes | | 4.50 | 4.59 |
| Dashboard, one number changes | | 0.036 | 0.12 |
| Dashboard, a line chart changes | | 1.29 | 0.64 |
| Dashboard, creation | | 3.20 | 3.23 |
| List, scrolls by 8 pixels | | 1.54 | 0.14 |
| List, all is drawn again at 2200x1040 | | 8.02 | 0.11 |

wgpu misses two targets on macOS, where the Metal backend is there for that. On Linux it meets all of
them. The reason is [the price of a frame](#what-wgpu-costs) on Metal.

The core alone, with a stand-in for text and without a backend:

| | Instructions |
| --- | ---: |
| Create 400 labels | 1.67 |
| Create 6,400 rows | 26.9 |
| Create 25,600 rows | 107 |
| One label changes | 0.010 |
| A pointer moves over 10,000 rows | 0.34 |

## Checking the desktop changes on Axiom

On 2026-12-27, Axiom (M5 Max) ran the same tests at `0b8666fe` and `dc7b1946`.
These are medians of three process medians in millions of instructions. The middle run
reversed the order of the two builds. Each `whole_frame` case uses a fixed backend, draws
offscreen and counts through the wait for the GPU. [Live switches](cpu-and-gpu-0.3.md#checking-a-live-switch)
have a separate test.

| Whole frame | CPU before | CPU after | Metal before | Metal after |
| --- | ---: | ---: | ---: | ---: |
| One of 400 labels changes | 0.054 | 0.054 | 0.314 | 0.315 |
| All 400 labels change | 4.653 | 4.661 | 2.214 | 2.223 |
| One key in an input | 0.068 | 0.069 | 0.332 | 0.332 |
| The caret blinks | 0.044 | 0.044 | 0.310 | 0.309 |
| One dashboard number changes | 0.063 | 0.063 | 0.316 | 0.318 |
| A dashboard chart changes | 1.038 | 1.039 | 0.782 | 0.782 |

Updating every label costs about 0.2% more on the CPU and 0.4% more with Metal.
At those revisions only Metal met the target of three million instructions for this case. The other differences
are within the noise noted above. With the stand-in for text in `core_cost`, updating all 400
labels rose from 0.701 to 0.709 million instructions. Creating them rose from 1.688 to 1.701 million.
Separating the code for inherited colors into another function saved only about 0.001 million
instructions per full update in a follow-up trial, so the implementation keeps one function.

To reproduce the comparison, run the following in each checkout on macOS, three times.
The indices select the rows of the table in order. Use the default font and frame counts.

```sh
CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 cargo build -p rxui --locked --release --example core_cost --example whole_frame
target/release/examples/core_cost
for backend in CPU Metal; do
    for index in 1 2 12 13 18 19; do
        target/release/examples/whole_frame "$index" "$backend"
    done
done
```

## Changing 400 labels on Axiom

On 2026-12-27 the CPU backend used **2.970 million instructions** to update all 400 fixed-width labels.
The budget is 3 million. Three separate processes reported 2.969, 2.970 and 2.971 million.
Each updated 400 texts and 3,151 instances in one draw. The margin is 1% on this machine.

These are medians of three process medians on Axiom (M5 Max), with `c4a1b835` as the baseline.
Use the build and run commands above with the indices below. The middle run reversed the order.
The counters measure instructions across the process, including driver work, in millions per frame.
The Metal columns measure CPU instructions while using Metal.

| Index | Whole frame | CPU before | CPU after | Metal before | Metal after |
| ---: | --- | ---: | ---: | ---: | ---: |
| 1 | One of 400 labels changes | 0.055 | 0.046 | 0.325 | 0.323 |
| 2 | All 400 labels change | 4.662 | 2.970 | 2.232 | 1.780 |
| 3 | One label changes width | 0.186 | 0.131 | 0.383 | 0.368 |
| 4 | All 400 change width | 7.160 | 4.795 | 3.772 | 2.922 |
| 6 | One of 25,600 labels changes | 0.379 | 0.384 | — | — |
| 9 | New video frame under a HUD | 0.032 | 0.032 | — | — |
| 12 | One key in an input | 0.069 | 0.068 | 0.343 | 0.341 |
| 13 | The caret blinks | 0.044 | 0.044 | 0.319 | 0.320 |
| 18 | One dashboard number changes | 0.064 | 0.055 | 0.327 | 0.327 |
| 19 | A dashboard chart changes | 1.040 | 0.987 | 0.794 | 0.796 |
| 21 | A list scrolls by 8 pixels | 3.134 | 3.147 | — | — |
| 24 | Full list redraw at 2200×1040 | 5.560 | 4.414 | — | — |

Changing all 400 labels costs 36.3% fewer instructions on CPU and 20.3% fewer with Metal.
The core reuses up to 1,024 glyph placements and skips paragraph building for single ASCII
words with known glyph pairs. The CPU backend groups adjacent writes to the same chunk.
Where earlier draws have left the background untouched it copies cached glyph pixels directly.
Changing one label among 25,600 costs 0.005 million more. Scrolling by 8 pixels costs 0.013 million more.
The budget on row 2 applies to fixed widths. Resizing all labels also requires layout.

## Closed inspector on Axiom

On 2026-12-27, updating all 400 fixed-width labels on the Apple M5 Max took
**2.960 million instructions** with the CPU renderer. With `devtools` and a closed
on-demand inspector it took **2.988 million**, an increase of 0.95%. Both fit the
three-million budget. The feature alone added 0.91%.

| Configuration | Whole CPU frame | Core with fixed text metrics |
| --- | ---: | ---: |
| No devtools | 2.960 | 0.6756 |
| Feature enabled, inspector absent | 2.987 | 0.7009 |
| On demand, closed | 2.988 | 0.7009 |
| Continuous history, closed | — | 1.3399 |

Each number is the median of three process medians in millions of instructions.
`whole_frame` uses real text and offscreen CPU buffers. `core_cost` uses fixed
metrics and stops at the scene. The columns are separate experiments. In the
core alone the on-demand overhead was 3.7%. A single changed label took 0.046
million instructions for a whole frame without devtools and 0.047 with the
on-demand inspector. The printed precision is too coarse to decide a 1% target
on that case.

Before these changes the core took 0.7088 without devtools, 0.7621 with the
feature alone and about 1.395 with continuous history. Writes now share one
thread-local lookup for the queue epoch, value count and tracing mode. An
already ordered queue with distinct entries skips sorting and deduplication.
The tree holds the result of paint and layout marks. The inspector can retain
names and locations without collecting causal links while closed.

To reproduce the comparison on macOS, start each case in a new process.
Use cases 0 and 1 in place of 2 for no changes and one change.

```sh
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 RXUI_DEVTOOLS=0
cargo build -p rxui --locked --release --example core_cost --example whole_frame
target/release/examples/core_cost --grid
target/release/examples/whole_frame 2 CPU
cargo build -p rxui --locked --release --example core_cost --example whole_frame --features devtools
target/release/examples/core_cost --grid
target/release/examples/core_cost --grid --on-demand
target/release/examples/core_cost --grid --install
target/release/examples/whole_frame 2 CPU
RXUI_INSPECTOR=on-demand target/release/examples/whole_frame 2 CPU
```

## Where 400 changed labels go

In the original trial this frame used 4.46 million instructions on the CPU. Nothing was laid out, because
the labels had fixed sizes. The parts, rounded:

| Part | Instructions |
| --- | ---: |
| Bindings write 400 texts | 0.2 |
| Shape the texts and write 2,331 glyphs into the scene | 1.36 |
| Compare the instances, and collect the 20 areas that changed | 0.8 |
| Fill the background, and find what is in each area | 0.3 |
| Draw the glyphs, about 740 for each | 1.7 |

A glyph has 7x10 pixels, so 740 instructions are about ten per pixel. The savings above come from several parts of the frame.
No single part of the original frame accounted for all of them.

A glyph above one color is kept as pixels that only have to be copied, up to 128 KB for each thread that
draws. This does not help where texts overlap. The 25,600 labels are on rows of 0.4 pixels, and cost 6 %
more by it.

## What made the difference

- A row takes over the layout of the row before it if both have the same sizes. Debug builds compute
  each copy again and compare.
- The CPU backend copies glyphs that it has drawn above the same color before, and draws others in blocks
  of four pixels.
- Plain English text finds its line breaks without the tables of Unicode.
- Styles are found by a hash that is kept.
- Layout, hit test and drawing pass children that did not change with fewer calls. A child that is up to 8
  pixels outside of its parent does not change this. Most of them are there for the border of the focus.
- The places of closed rows are used again. The arrays do not shrink: about 96 bytes per element stay for
  what opens next.

## Dear changes of an application

These are the changes of whole applications that cost the most, before and after a round of work on
2026-12-26. The numbers are millions of instructions of all threads with the CPU backend, at scale 2.

| | Apple silicon, before | After | x86-64, before | After |
| --- | ---: | ---: | ---: | ---: |
| A readout with a shadow follows the pointer above a page of text | 12.8 | 5.7 | 18.0 | 6.8 |
| A timeline of bars gets new events | 57 | 48 | | |
| A timeline of bars scrolls by 3 pixels | 32 | 20 | | |
| Four charts move, each with several lines | 46 | 45 | 65 | 59 |
| A key in a text area with 10,000 characters, core | 4.3 | 1.4 | | |
| The first frame of a dashboard | 82 | 73 | | |

- A shadow keeps its blurred corners as a table, also if its box is shorter than the blur.
- The backend moves pixels only if this saves work. It stops the search for that once the page below costs
  more than it saves.
- A box without radii and a border, such as a bar, has its own short way.
- An edit in a text of several paragraphs keeps the places of the others.
- The outline of a glyph is scaled and hinted once per frame, for all of its up to 16 images.

A text that is one very long line is laid out as a whole for each key: about 800 instructions per
character.

## A window that nobody uses

It draws no frame, has no timer and wakes no thread. Tests check this for each ready-made control, at
rest and after its use, after an animation, and with an open tooltip. Only `spinner()` and the
caret of an input with the focus go on.

On Axiom (M5 Max), an isolated redraw used to leave the display link running for eight more
refreshes. This made a blinking caret exceed the idle limit. As of `494052e0`, a single change
after a pause needs no further callbacks. A burst of frames or a video still keeps the link active
across short gaps.

The `wakes` test counts event loop wake-ups for two seconds before and after changing a label at
20 Hz for two seconds. In one run with the old pacing it counted 115 and 94 in the quiet periods.
With the change it counted 11 and 15. The limit stayed at 60 per quiet period. Both runs drew
44 frames during the updates. This is a check of a visible window with a focused input.
Repeat it with `RXUI_TEST_NATIVE_WINDOW=1 cargo test -p rxui --features devtools --test wakes`.

A window, a dialog and a popup with 15 controls were opened and closed 1,000 times each. After the first
100 rounds, the memory of the core and of the text engine grew by 144 bytes in each case.

## Compile time and size

The example `contacts` has a list with a search, details, commands and undo in 176 lines, of which 32 are
tests. It uses the default features and `window`. Times are seconds on an M5 Max without a shared cache:

| | Debug | Release |
| --- | ---: | ---: |
| From nothing | 15.0 | 21.5 |
| After a change in one line | 0.42 | 0.70 |
| Size without symbols | 21.2 MB | 5.5 MB |

The closest example of 0.2 is `command_palette`, a dialog with a filtered list in 125 lines. It takes 20.8
and 23.6 seconds from nothing, and 0.48 and 0.62 after a change. In release it has 11.0 MB.

The program contains 40,000 lines of LLVM IR, of 1,500 functions. No generic function stands out. The largest
group is the sorting of the rows by the application.

## Memory of a small window

A window of 400x300 with 20 labels and the CPU backend takes 4.1 MB, of which 2.1 MB are the
process before `main`. The two pictures take 0.9 MB, and the images of glyphs 0.5 MB.

It took 11.5 MB when the program read the system font into memory, because the file has 7.5 MB. Use
`Engine::load_font_file`, which maps the file.

## The first frame

The time from the start of `main` to the end of the first frame of that window, without the window
system:

| Backend | First run | Later runs |
| --- | ---: | ---: |
| CPU | 1.9 ms | 0.9 ms |
| Metal | 145 ms | 31 ms |
| wgpu | 250 ms | 37 ms |

"First run" is the first one of a new program file. With the GPU, nearly all of the time is the device
and the compilation of shaders. macOS needs 14 ms only to give the Metal device to a process. The
pipeline for videos is created with the first video. With wgpu, a new program saves 42 ms before its
first frame by that.

### The installed fonts

To read all of them takes 8 ms on macOS with 1,009 faces. Then `rxui-text` opens each file again for
each new weight, which takes 4 to 9 ms. So the engine opens only the files of the families that text
uses, which it finds by their names. All others are read for the first text with a character, a weight
or a slope that is missing. That text is right in its first frame, and no other text changes.

Milliseconds from the start of `main` to the end of the first frame:

| | Before | After |
| --- | ---: | ---: |
| macOS, dashboard with three weights, no window, installed fonts | 40 | 3.1 |
| The same with one font file (equal instructions) | 2.3 | 2.6 |
| Linux, small window, CPU | 30 | 21 |
| Linux, small window, wgpu | 63 | 55 |
| Linux, small window, CPU, font files not in memory | 163 | 37 |
| Linux, small window, CPU, with Chinese text | 29 | 28 |
| The same, font files not in memory | 172 | 165 |

Linux has 521 fonts and a headless compositor. About 14 ms of a window there are the creation of the
window in winit, and 2 ms the answer of the desktop about its settings.

The first text that needs all fonts makes its frame longer: about 10 ms, or 130 ms if the files are not
in memory. A thread that reads them from the start would hide this, but every application would pay for
it.

## What wgpu costs

On macOS, one changed label costs 0.64 to 0.68 million instructions with wgpu, and 0.31 with the Metal
backend. The core needs 0.014 of them. A frame in which nothing changes costs 0.51 already, so no change
in RXUI can bring a changed label below the target of 0.5.

| wgpu alone, with waiting for the GPU | |
| --- | ---: |
| Submit nothing | 0.15 |
| A pass that only clears | 0.43 |
| One write to a buffer through the queue, and that pass | 0.72 |

A write through the queue costs 0.3, because wgpu creates an upload buffer and a second list of commands
for it. So the backend has upload buffers of its own. They are mapped again when the GPU has read them,
and the frame copies from them in its own list. Browsers still write through the queue.
