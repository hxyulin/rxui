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

Most of the remaining time is AppKit launching and creating the window.

## Shutdown

From `cx.exit()` in an idle application to the end of `main` took about 10 ms, of
which about 5 ms releases fonts and GPU resources. The default executor does not
wait for running background jobs.

Windows and Linux were not measured.
