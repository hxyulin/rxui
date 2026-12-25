# What a frame costs in 0.3

These are the costs of the trial of 0.3 after the work on speed of 2026-12-26. "First" is the trial
without dialogs, canvas, docking, accessibility and tables of spaces. "Before" has all of them.
"After" has all of them and the changes below.

All numbers are millions of CPU instructions of the whole process per frame on an M5 Max, as medians.
They come from `whole_frame` and `core_cost` with one codegen unit. Small differences of up to 0.005
are noise.

| Whole frame, CPU backend | First | Before | After |
| --- | ---: | ---: | ---: |
| 400 labels, one changes | 0.060 | 0.062 | 0.060 |
| 400 labels, all change | 6.05 | 6.48 | 5.60 |
| 400 labels, all get another width | 7.94 | 8.46 | 7.50 |
| 25,600 labels, all change | 414 | 440 | 414 |
| 10,000 rows, one comes or goes | 5.33 | 5.38 | 4.21 |
| Dashboard, a line chart changes | 1.10 | 1.11 | 1.00 |
| Dashboard, creation | 2.85 | 3.24 | 2.99 |
| List, scrolls by 8 pixels | 3.12 | 3.23 | 3.23 |
| List, all is drawn again at 2200x1040 | 7.60 | 8.21 | 6.35 |

| Without a backend | First | Before | After |
| --- | ---: | ---: | ---: |
| Create 400 labels | 1.97 | 2.06 | 1.67 |
| Create 6,400 rows | 39.7 | 40.8 | 27.0 |
| Create 25,600 rows | 158 | 163 | 107 |
| Pointer moves over 10,000 rows | – | 0.82 | 0.34 |

## What made the difference

- A row takes over the layout of the row before it if both have the same sizes. Debug builds compute
  each copy again and compare.
- The CPU backend draws glyphs in blocks of four pixels.
- Styles are found by a hash that is kept.
- Layout, hit test and drawing pass children that did not change with fewer calls.
- The places of closed rows are used again. Before, each round of closing and opening 1,000 rows kept
  about 400 KB. Now 733 KB stay after 100 rounds. The arrays do not shrink: about 96 bytes per element
  stay for what opens next.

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

To read all of them takes 8 ms on macOS with 1,009 faces. Then cosmic-text opens each file again for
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

One changed label costs 0.64 million instructions with wgpu on Metal, and 0.32 with the Metal backend.

| wgpu alone, with waiting for the GPU | |
| --- | ---: |
| Submit nothing | 0.15 |
| A pass that only clears | 0.43 |
| One write to a buffer through the queue, and that pass | 0.72 |

A write through the queue costs 0.3, because wgpu creates an upload buffer and a second list of commands
for it. So the backend has upload buffers of its own. They are mapped again when the GPU has read them,
and the frame copies from them in its own list. Browsers still write through the queue.

| Whole frame with wgpu | Queue | Own buffers |
| --- | ---: | ---: |
| 400 labels, none changes | 0.47 | 0.47 |
| 400 labels, one changes | 0.80 | 0.64 |
| 400 labels, all change | 2.56 | 2.36 |
| 25,600 labels, all change | 86.5 | 81.6 |
