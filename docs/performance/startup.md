# Startup and shutdown

Recorded 2026-12-24 on an Apple M-series Mac, macOS 27.2, release profile, with
other builds running (load average about 6). Times are medians in milliseconds from
the start of `main` in the `counter_window` example with 1,009 installed font faces.
Temporary marks in the host recorded each step. The old and new binaries ran
alternately, 12 times each. For the empty shader cache, each of 6 runs used a new
executable name, because Metal keeps its cache per name.

| Step | Before | After | Before, empty shader cache | After, empty shader cache |
| --- | ---: | ---: | ---: | ---: |
| Platform launch finished | 62 | 61 | 86 | 90 |
| Native window created | 91 | 85 | 126 | 118 |
| GPU ready | 105 | 85 | 178 | 119 |
| Fonts and painter ready | 157 | 88 | 239 | 122 |
| First frame submitted | 183 | 98 | 278 | 136 |

"Before" is `f078d07`, which also used wgpu 30.

## What runs when

- `Application::run` starts installed-font discovery on its own thread before it
  builds the event loop. The first window waits for it only if it is still running.
  `.font(...)` turns discovery off.
- On macOS the runner creates the GPU device on another thread while AppKit
  launches. Every Metal device can present to any window. Other platforms choose the
  adapter from the first window's surface, so they create the device after it.
- On macOS and Windows a new window's first frame is submitted before the window is
  shown. Before this change, the window was shown about 24 ms before its first frame.
  Linux shows the window first.
- The desktop `Application` creates the pipelines for boxes, lines, paths and text on
  three threads. On macOS they start before the native window is created, elsewhere as soon
  as the window has its surface. The first window waits for only the pipelines it draws
  with. Opacity layers and later windows with another format create theirs on the main thread.
  An application that passes its own device with `.graphics(...)` gets no such threads.

Most of the remaining time is AppKit launching and creating the window.

## Pipelines at the first launch

macOS compiles a shader once and keeps the result for later launches. The cache seems to
follow the shader, not the application: a renamed copy of a program was slow only once. The
"empty shader cache" columns above therefore probably show shaders that were in the cache.

Recorded 2026-12-25 on an Apple M5 Max, macOS 27.2, release profile, load average about 10.
Each number is the median of 5 processes, in milliseconds from the creation of the painter
to the submission of the first frame, offscreen. For the first launch, each run changed a
constant in the shaders so that nothing was in the cache.

| Screen | First launch, before | First launch, after | Later launch, before | Later launch, after |
| --- | ---: | ---: | ---: | ---: |
| Gallery | 385 | 155 | 16.9 | 14.9 |
| Dashboard | 382 | 134 | 9.7 | 7.9 |
| One label | 374 | 132 | 5.8 | 4.1 |

When the threads start about 45 ms before the frame is prepared, the main thread spends about
80 ms in preparing and recording a dashboard or a label at the first launch, not 380 ms. CPU
time and peak memory changed by at most 2 ms and 1 MB. The compiler runs in a system
process, which these numbers do not include.

Before, the first frame created 7 pipelines one after another. Now it creates 5: those for
text drawn as distance fields wait for their first use. Of the 5, the gallery draws with
all, the dashboard with 3 and the label with 1.

In a real window, recorded on the same Mac while its screen was locked: medians of 6 launches
in milliseconds, from `Application::run` to the submission of the first frame. "After" also
contains the other changes since `8ced77b`, such as generating glyphs on several threads.

| Example | First launch, before | First launch, after | Later launch, before | Later launch, after |
| --- | ---: | ---: | ---: | ---: |
| `gallery` | 260 | 188 | 82 | 75 |
| `counter_window` | 261 | 184 | 77 | 71 |

The native window was created after 60 to 63 ms in all cases, so creating pipelines at the
same time did not delay it.

The same programs on an M3 Pro laptop with macOS 27.2 and its screen in use, medians of 8
launches:

| Example | First launch, before | First launch, after | Later launch, before | Later launch, after |
| --- | ---: | ---: | ---: | ---: |
| `gallery` | 348 | 236 | 142 | 135 |
| `counter_window` | 341 | 240 | 133 | 128 |

There the window was created 3 to 7 ms later, after 117 to 124 ms.

## Shutdown

From `cx.exit()` in an idle application to the end of `main` took about 10 ms, of
which about 5 ms releases fonts and GPU resources. The default executor does not
wait for running background jobs.

Windows and Linux were not measured.
