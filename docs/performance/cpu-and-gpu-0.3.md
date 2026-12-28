# CPU or GPU for large, busy windows

RXUI 0.3 can draw a window with the CPU or with the GPU. This report measures both with a
dashboard that has live charts, tables and logs. It describes the trial of 0.3 at `0d2a465`.
Two causes of slow frames are gone since then, see [what changed](#what-changed-since-then).

- Use the GPU for a window in which charts or other large areas change in every refresh.
- Keep the CPU as the default. It needs 70 to 190 MB less memory, and most windows change little.

At 120 frames per second a frame has 8.33 ms.

## Adaptive rendering

`Rendering::Adaptive` uses the upper end of the range below. It adds the damaged physical pixels of
all desktop windows. Two successive half-second samples must each have at least five frames and a rate
of at least 100 million pixels per second. On the GPU there is no damage map. Five seconds without
a sample reaching eight frames per second returns the application to the CPU. Occasional caret blinks
can still let it switch back. These are initial heuristics. The original dashboard measurements predate this policy.

To try it, run the [dashboard](../../crates/rxui/examples/dashboard.rs) with `cargo run -p rxui --release
--example dashboard` and add `--features wgpu` on Linux and Windows. Increase the window size and set
the rate to 60. The active renderer appears beside the selector. Pause to let it return to the CPU.
A manual selection disables the policy.

### Preparing a live switch

During a CPU to GPU switch the current renderer keeps drawing. The worker creates the device
and queue and compiles the base pipelines. On wgpu it prepares both supported sRGB formats
because the choice depends on the surface. When a window already uses rounded clips the worker
also compiles that variant. The UI thread attaches the surfaces, recreates local caches and
uploads the glyph atlas. Initial startup and device recovery still run synchronously.

### Checking a live switch

Run `RXUI_TEST_SWITCH=gpu cargo test -p rxui --features wgpu --test switching` on a desktop.
On Linux, prefix the Cargo command with `crates/rxui/tests/in_kwin.sh` for a virtual Wayland
session. Set `RXUI_TEST_SWITCH=cpu RXUI_GPU=rxui-no-such-adapter` for the failed-device case on Linux.
The test opens two windows, changes renderer twice in each direction, then leaves adaptive mode
on the GPU to check its quiet deadline. It checks that both windows draw again without remounting.

The time printed by this test ends when the application receives the renderer change. It includes
device preparation, during which the CPU can draw. It excludes presentation of the first new frame.
On Talos (RTX 5090, virtual Wayland), returning to the CPU took about 28 ms when the UI thread
released the device. Moving final device release to a worker brought the two return times in
a later run to 3.8 and 3.5 ms. The GPU requests took 123 and 146 ms. The X11 path under XWayland
still took 23 to 25 ms to return to the CPU. These debug runs show why a switch is not guaranteed
to fit in one refresh. They do not measure lost frames or driver memory after a switch.

## The rule

Multiply the pixels that change per frame by the frames per second in which they change.
Count physical pixels. A 1440x900 window at scale 2 has 5.2 million.

| Changed pixels per second | Choice |
| --- | --- |
| Below 25 million | The CPU. It costs at most 8 to 15 % of a core for charts |
| 25 to 100 million | The CPU for less memory, the GPU for less CPU time |
| Above 100 million | The GPU. The CPU would need a third of a core or more |

In a 1440x900 window at scale 2, 25 million is the whole window five times a second.
100 million is a sixth of the window in every refresh at 120 Hz.

The limits come from charts, which need 3 ms of CPU time per million pixels on the M5 Max and
6 ms on the Intel chip, there with the compositor. They are rounded. Two things move them:

- Samples count too. At 120 frames per second, stay below about 100,000 visible samples in
  all charts together on the CPU. Above that a frame of the Intel chip takes too long even if
  the charts are small. This limit is interpolated between 48,000 and 240,000 samples. Since
  `Series` thins its samples, only up to four per column of pixels count.
- Plain areas are cheaper. A new color for a whole window takes 0.5 ms on the M5 Max.

A chart does not have to move in every refresh. When the charts of the usual screen move four
times a second, the CPU needs an eighth of the time per frame on the M5 Max.

## How it was measured

Recorded on 2026-12-25 and 2026-12-26 with release builds. All data is made up. The program is
not part of the repository.

| Machine | GPU drawing | What ran |
| --- | --- | --- |
| Apple M5 Max | Metal | Without a window, three rounds. Other programs were building at the same time |
| Intel laptop chip with its own graphics | wgpu | In a window at 120 Hz in GNOME without a screen, two rounds. Without a window, one round |
| AMD desktop chip with an NVIDIA card | wgpu | In a window at 60 Hz in KWin without a screen, and without a window, two rounds |

Each run draws for a few seconds at a fixed rate. Tables show the median of the rounds. CPU time counts
all threads. The UI thread is measured from the new data until the frame is handed over.

- **Usual**: two charts with two lines of 5,000 samples each, eight watched values with small
  charts, a tree and a panel with settings.
- **Heavy**: six charts with four lines of 10,000 samples each, 32 watched values, a log with
  120 new lines per second, a table with 40 rows and six lanes with 720 boxes. Everything is live.
- **Heavy, thinned**: the same, with the minimum and maximum of every ten samples.
- **Scroll**, **resize** and **switch**: the heavy screen while a log scrolls by 24 pixels in each
  frame, while the window gets another size in each frame, and in the frames that show another page.

"Jump" means that charts move four times a second instead of in every frame.

## Time per frame

1440x900 at scale 2, on the M5 Max. The UI thread shows the median and the 99th percentile. The
last column is what 120 frames per second leave of the UI thread's time at the median.

| | UI thread, CPU | UI thread, Metal | All threads, CPU | All threads, Metal | GPU time, Metal | Free, CPU and Metal |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Usual | 1.3 / 1.9 | 0.06 / 0.18 | 3.4 | 0.19 | 2.2 | 7.0 and 8.3 |
| Usual, jump | 0.2 / 1.6 | 0.05 / 0.15 | 0.4 | 0.16 | 2.1 | 8.1 and 8.3 |
| Heavy | 5.3 / 6.6 | 0.18 / 0.50 | 12.7 | 0.35 | 4.6 | 3.1 and 8.2 |
| Heavy, thinned | 2.5 / 7.7 | 0.18 / 0.49 | 7.1 | 0.35 | 2.5 | 5.9 and 8.2 |
| Scroll | 1.6 / 6.5 | 0.15 / 0.54 | 2.0 | 0.36 | 0.8 | 6.8 and 8.2 |
| Resize | 5.4 / 10.7 | 0.54 / 0.80 | 14.3 | 1.26 | 3.9 | 2.9 and 7.8 |
| Switch | 2.5 / 9.0 | 0.41 / 0.54 | – | – | – | 5.9 and 7.9 |

All times are in ms. The GPU may run at a low clock under such a light load, so its times are upper
limits rather than its speed.

The size matters less than the content. This is the UI thread in ms, as median and 99th percentile:

| CPU, M5 Max | 1440x900 at 2 | 1920x1080 at 2 | 2560x1440 at 1 | 3840x2160 at 1 |
| --- | ---: | ---: | ---: | ---: |
| Usual | 1.3 / 1.9 | 1.3 / 2.9 | 1.1 / 1.4 | 1.2 / 2.7 |
| Heavy | 5.3 / 6.6 | 6.3 / 9.6 | 4.5 / 6.9 | 5.6 / 8.5 |
| Heavy, thinned | 2.5 / 7.7 | 3.2 / 5.1 | 2.4 / 4.2 | 3.7 / 6.1 |
| Resize | 5.4 / 10.7 | 5.5 / 6.0 | 5.2 / 5.9 | 5.6 / 6.0 |

With Metal the 99th percentile was below 1.4 ms in all cases and sizes.

## In a window on Linux

The Intel chip at 120 Hz. CPU time is in ms per second, so 1,000 is one core. It contains about
16 ms for the timer of the test. Memory is the program and the part on the GPU.

| | App, CPU | App, wgpu | Compositor, CPU | Compositor, wgpu | Frames per second, CPU and wgpu | Memory in MB, CPU and wgpu |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| **1440x900 at 2** | | | | | | |
| Nothing changes | 17 | 17 | 0 | 3 | – | 25 and 82 + 124 |
| Usual | 562 | 48 | 195 | 33 | 120 and 110 | 26 and 85 + 129 |
| Usual, jump | 75 | 45 | 69 | 23 | 120 and 110 | 26 and 85 + 129 |
| Heavy | 2,058 | 86 | 238 | 31 | 82 and 74 | 41 and 89 + 133 |
| Heavy, thinned | 1,495 | 68 | 305 | 24 | 120 and 110 | 32 and 87 + 131 |
| Scroll | 442 | 64 | 198 | 33 | 120 and 112 | 28 and 89 + 131 |
| **3840x2160 at 1** | | | | | | |
| Usual | 1,037 | 56 | 477 | 49 | 120 and 93 | 32 and 85 + 177 |
| Heavy | 2,051 | 88 | 327 | 33 | 55 and 48 | 67 and 90 + 198 |
| Heavy, thinned | 1,860 | 86 | 412 | 44 | 71 and 84 | 47 and 88 + 181 |
| Scroll | 723 | 105 | 271 | 45 | 120 and 103 | 38 and 89 + 183 |

- With all samples, neither way reaches 120 frames per second on this chip. The CPU needs 9 ms
  per frame, and the GPU does not keep up either. Thinned samples solve both at 1440x900.
- wgpu lost frames that the UI thread did not cause: at scale 2 a gap of about 110 ms came every
  1.3 s. The cause is [the desktop without a screen](#the-gaps-with-wgpu), so the rates of wgpu in
  this table are too low.
- While resizing, both ways were late in most frames: 12 ms at the median, and 17 ms with the CPU
  or 26 ms with wgpu at the 99th percentile. This was measured without a window.

The desktop chip at 60 Hz reached 60 frames per second in all cases. At 1440x900 and scale 2 the thinned heavy screen
took 784 + 92 ms per second for the app and the compositor with the CPU, and 60 + 19 with wgpu.

## In a window on a laptop

The same screens in a visible window on an M3 Pro, on battery, at 1440x900 and scale 2 with 120 Hz.
Each ran once for 5 seconds. The first number is the CPU backend, and the second is Metal.

| Screen | UI thread p50, ms | UI thread p99, ms | CPU time of the application, ms per s | Window server, ms per s | Frames per s | Memory, MB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Usual | 4.4 / 0.2 | 8.4 / 0.5 | 1,388 / 162 | 463 / 441 | 119.5 / 119.5 | 93 / 211 |
| Usual, charts jump | 1.5 / 0.2 | 6.5 / 0.5 | 303 / 171 | 471 / 439 | 115.4 / 119.6 | 93 / 206 |
| Heavy, all samples | 6.3 / 0.4 | 7.5 / 1.0 | 1,838 / 148 | 460 / 453 | 119.9 / 119.4 | 110 / 219 |
| Heavy, thinned | 4.8 / 0.4 | 6.3 / 1.7 | 1,376 / 196 | 453 / 445 | 120.0 / 119.8 | 100 / 208 |
| Log scrolls | 4.6 / 0.4 | 7.6 / 2.4 | 968 / 213 | 467 / 437 | 119.7 / 119.9 | 96 / 206 |

- Both keep about 120 frames per second. With the CPU, the UI thread is close to the limit of 8.33 ms.
  The time between two frames was at times too long: 26 and 24 times in the first two screens,
  against 3 and 2 with Metal.
- The window server needs about the same time for both. So it does not pay for the pixels that the
  CPU wrote.

## Memory

Without a window, 1440x900 at scale 2 on the M5 Max takes 56 MB with the CPU and 240 MB with
Metal. 3840x2160 takes 81 and 257 MB. Most of the difference is memory of the Metal driver.

## What this leaves out

- **Missed refreshes on a real screen on Linux.** The rates there come from compositors without a screen.
- **Energy.** The GPU draws for 2 to 5 ms per frame in the screens above, and its energy is not measured.
- **Three drawables.** A window with Metal has up to three drawables, the test had one. That adds up
  to about 40 MB at 2880x1800 as an estimate.
- **Smaller Macs.** Chips below the M3 Pro are slower and have fewer cores. None was measured.
- **Quiet conditions.** Other work ran on the M5 Max, which mostly raises the 99th percentile.

## The gaps with wgpu

GNOME caused them, and only because its desktop had no screen.

- A window of 100 lines that only clears itself with wgpu has the same gaps, with `Mailbox` and
  `Fifo` and with one or two waiting images. At scale 1, or with a small window, it has none.
- In a gap, the last frame of the application is with the compositor, which answers 110 ms later.
  Its threads sleep, and the GPU runs a single piece of its work for 97 ms.
- The log of the driver tells why. Without a screen, GNOME draws frames but does not send the
  commands to the GPU. The driver sends them when its buffer is 99 % full, after about 150 frames.
- With a recorder of the screen, which takes each frame, GNOME sends one small piece per frame. The
  gaps are gone.

A real screen takes each frame too, so an application does not have to do anything. No run on a
real screen confirms this yet. A test without a screen needs such a recorder. With it, wgpu shows the usual, the thinned and the
scrolling screen at 120 frames per second at 1440x900 and scale 2.

## What changed since then

Both changes came after the measurements above. The numbers are for 1440x900 at scale 2.

**Areas join by a rising price.** The CPU redraws a limited number of areas per frame. With more, it
joined the newest one with its nearest neighbor, and the result could cover the charts. Now each area
has to be worth more until few enough are left. Millions of instructions per frame on the M5 Max,
at most 24 areas before and 32 after:

| | Before | After |
| --- | ---: | ---: |
| Heavy, jump | 89 | 17 |
| Heavy, thinned, jump | 43 | 11 |
| Heavy, thinned | 76 | 68 |
| Scroll | 24 | 22 |
| Usual | 26 | 26 |

**A series thins its samples.** From eight samples per column of pixels on, the scene gets four
points per column. They keep the lowest and the highest sample of each half column. The backends do
not know about this, so all of them gain. Compared with all samples and the areas above:

| Heavy screen with all samples | Before | After |
| --- | ---: | ---: |
| CPU, million instructions, M5 Max | 177 | 116 |
| CPU, jump | 17 | 14 |
| CPU, resize | 203 | 136 |
| Metal, million instructions | 1.6 | 2.0 |
| Metal, resize | 13 | 24 |
| wgpu, frames per second, Intel chip | 73 | 118 |
| CPU, frames per second, Intel chip | 87 | 113 |

These charts have about 12 samples per column, which become 6 points. More samples gain more. Charts
with fewer than eight samples per column are drawn as before, and cost the same.

The picture is not completely the same. A peak keeps its height, but can be a quarter of a pixel
beside its place, and a line with noise gets a little lighter. Compared with all samples, for white
lines on black, as the mean difference of the pixels of the line in levels of 255:

| | Mean difference |
| --- | ---: |
| Smooth and steep waves | below 1 |
| Gaps in a wave | 1 to 8 |
| A wave with noise | 5 to 17 |
| Steps and single peaks | 7 to 25 |
| All samples, but moved by a quarter of a pixel | 19 to 49 for steps, 21 to 31 with noise |

In the heavy screen, 2 % of all pixels differ, and 0.1 % by more than 32 levels.
