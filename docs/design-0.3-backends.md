# RXUI 0.3 backends and windows

Part of the [0.3 design](design-0.3.md). Status: built in `crates/rxui-core` for macOS, Linux and
[browsers](design-0.3-web.md).

This page says which backend suits which application, and how windows on macOS and Linux get their pictures.

## The choice

| Platform | Backend | Reason |
| --- | --- | --- |
| macOS 14 or newer | The CPU, or Metal | The CPU needs much less memory. Metal is better for large windows that change completely, and keeps wgpu out of the program |
| Linux | The CPU, or wgpu | The CPU needs much less memory and starts faster. wgpu is better for large windows that change completely |
| Browsers | The CPU, or WebGPU, or WebGL2 | The CPU has the smallest download: 755 KB with Brotli, against 811 KB with WebGPU and 1,432 KB with WebGL2 |
| Windows | The CPU, or wgpu | The GPU path uses Direct3D 12. A real Windows desktop still needs testing |

The application chooses a renderer at startup with `App::rendering` and at run time with `Cx::set_rendering`.

| Choice | Meaning |
| --- | --- |
| `Auto` | The default. RXUI takes what suits the platform. This is the CPU on macOS, on Linux and in browsers |
| `Adaptive` | On desktop, start on the CPU, switch to the GPU during sustained large redraws, and return to the CPU after a quiet period |
| `Cpu` | Little memory and a fast start |
| `Gpu` | For windows where much changes all the time, such as live charts on a sixth of a large window |

A rule for the choice: multiply the physical pixels that change in a frame by the frames per second.
Below 25 million the CPU is better, and above 100 million the GPU. Between them, the CPU needs less
memory and the GPU less time. The [measurements](performance/cpu-and-gpu-0.3.md) have the details.

The choice belongs to the application and not to a window, because the driver keeps its memory once
for the whole process. It is a wish: without a usable GPU, RXUI draws with the CPU. An application
with its own GPU drawing in a window needs `Gpu`. A [live switch](application.md#the-cpu-or-the-gpu) prepares the new device
while the existing renderer draws. The host replaces the outputs together and uploads the glyph atlas again.
The same entities and windows survive the change.

### A backend on wgpu-hal

The slice had a trial backend on wgpu-hal. These are frames on Linux in which one of 400 labels
changes. Instructions count only the program, because the machines do not count the kernel. CPU time
includes it.

| | Intel, wgpu-hal | Intel, wgpu | NVIDIA, wgpu-hal | NVIDIA, wgpu |
| --- | ---: | ---: | ---: | ---: |
| Million instructions | 0.055 | 0.131 | 0.043 | 0.111 |
| CPU time in µs | 15 | 31 | 9 | 17 |

RXUI 0.2 needs 1.31 and 1.38 million instructions there. wgpu-hal saves at most 16 µs per frame and
2.4 MB in the program. It needs about 2,000 lines with 47 `unsafe` blocks, and old computers need
wgpu for OpenGL anyway. So it is not worth a third backend.

### The CPU against wgpu on Linux

The CPU backend on the same computers, against wgpu. No window is part of this. A compositor also has
to copy the changed pixels of a window that the CPU drew, see [Windows on Linux](#windows-on-linux).
CPU time is in µs per frame and counts all threads.

| | Intel laptop chip, CPU | Intel, wgpu | AMD desktop chip, CPU | NVIDIA, wgpu |
| --- | ---: | ---: | ---: | ---: |
| Memory, 1100x520, MB | 10 | 94 and 36 on the GPU | 10 | 146 |
| Memory, 3840x2160, MB | 73 | 93 and 69 on the GPU | 74 | 144 |
| Start to the first frame, ms | 8 to 12 | 36 to 39 | 7 | 119 to 122 |
| One of 400 labels | 6 | 30 | 2 | 15 |
| All 400 labels | 394 | 132 | 276 | 96 |
| List scrolls by 8 pixels, 2200x1040 | 614 | 33 | 268 | 14 |
| New 1080p picture below a HUD | 3,948 | 244 | 2,124 | 130 |
| Everything, 1920x1080 | 2,370 | 66 | 1,186 | 10 |
| Everything, 3840x2160 | 10,882 | 121 | 4,344 | 10 |

The NVIDIA driver does not tell how much memory is on the GPU. A frame of the CPU takes 2.8 ms for
everything at 3840x2160 on the Intel chip, because four threads share the work.

## Windows on macOS

A window on macOS is drawn with Metal or with the CPU. On the CPU, RXUI creates no Metal device.

This is a HUD in a visible window on an M3 Pro at 120 Hz, as medians of two runs of six seconds.
Both looked the same to a person, also while resizing and scrolling:

| | Video, CPU | Video, Metal | One label per refresh, CPU | One label per refresh, Metal |
| --- | ---: | ---: | ---: | ---: |
| Memory while drawing, MB | 78 | 190 | 73 | 177 |
| CPU time per frame on all cores, ms | 1.50 | 2.73 | 1.14 | 1.76 |
| UI thread per frame, ms | 0.24 | 0.58 | 0.35 | 0.15 |
| Input until the frame is handed over, ms | 10.3 | 8.2 | 8.3 | 8.0 |
| Frames per second | 65 | 68 | 119 | 120 |

No picture was lost. CPU time includes the making of the video, but not the window server or the
GPU, and energy is not measured. The first frame came after 135 to 154 ms with the CPU and 114 to
154 ms with Metal, so the CPU does not start faster here. This leaves out the first run of the
program, which took 345 ms. A window that changes completely in each frame costs much more on the
CPU, so such an application should ask for the GPU.

- **Surfaces.** The CPU draws into two `IOSurface`s per window, and a third one if the window server
  still uses both. If none is free, the change waits for the next refresh. A hidden window keeps
  only the surface that it shows.
- **Colors.** Surfaces and the Metal layer have the sRGB color space. An opaque pixel differs by at
  most 2 of 255 between both.
- **Video.** The video of a window is a layer below the content. The thread of the writer copies a
  picture into an NV12 surface, and the UI thread only shows it. The HUD is not drawn again. The
  surface needs the matrix of BT.709 and the transfer function of sRGB. Without them, the window
  server takes BT.601.
- **Mixing.** The window server mixes sRGB values, and the backends mix light. So the CPU backend
  changes the alpha of what is above a video. Black and white below then look the same as in linear
  light, and values between them come close. These are the largest differences, in steps of 255,
  for a gray above any other gray:

  | Content above the video | Usual sRGB and alpha | Changed alpha |
  | --- | ---: | ---: |
  | Black, half transparent | 61 | 4 |
  | Dark panel, 90% opaque | 46 | 11 |
  | White, half transparent | 60 | 18 |

- **Pacing.** The system does not tell when a surface was on the screen. A late frame stays unknown,
  so a frame keeps 3 ms free before the end of its refresh, and not 2. No refresh is left out to
  empty a queue, because a newer surface replaces an older one.

Metal does not have the video layer. Its shaders would have to change the alpha after all else is
mixed, which needs one more pass.

## Windows on Linux

Windows on Linux are drawn with the CPU or with wgpu. Input, popups, the content and the renderer are shared
with macOS. Surfaces, pacing and the clipboard are not.

- **Surfaces.** On Wayland, the CPU draws into shared memory and tells the compositor what changed.
  The compositor copies this part once. A window has as many buffers as the compositor keeps: one
  under GNOME, and two under KWin.
- **Crates.** `softbuffer` does not fit on Wayland. It always has two buffers, and the UI thread waits
  until one is free. It has no alpha, and it commits the window itself, so a video could not change
  together with the content. So the host uses `wayland-client` on the connection of winit. On X11,
  `softbuffer` does what we need.
- **Pacing.** The frame callback of the compositor starts the next frame, for wgpu too. An idle window
  draws nothing, and a minimized one gets no callback. The UI thread never waits for the compositor or
  the GPU. wgpu therefore uses the present mode `Mailbox`. With `Fifo`, the driver would wait. X11 has
  no callback, so a timer with the rate of the screen takes its place.
- **Video.** With the CPU, the video is a surface of its own below the content, and the compositor
  scales it. A new picture does not draw the HUD again. Both change in one commit.
- **Formats of a video.** No single way works everywhere:

  | Compositor | NV12 in shared memory | NV12 as a dmabuf | Can be told that it is BT.709 |
  | --- | --- | --- | --- |
  | GNOME 46 | Yes, taken as BT.601 | Yes | No |
  | KWin 6.8 | No | Yes, in rows without tiles | Yes |

  The host uses shared memory if it can, and changes the planes to BT.601 if the compositor cannot be
  told the matrix. Otherwise it writes the planes into a simple buffer of a graphics card
  (`/dev/dri/card*`), which needs no driver in the process. KWin on NVIDIA also took such a buffer of
  another card. If that fails too, the CPU converts the picture. In screenshots, the colors of all
  ways differ from those of wgpu by at most 2 of 255 for 99% of the pixels.
- **Clipboard.** GNOME 46 has no protocol for clipboard managers, so `arboard` works there only through
  X11. `smithay-clipboard` works with the keys of the window. Pasting waits for the program that has
  the text.

These are windows on two workstations: one with an Intel i7-1360P and GNOME, and one with a Ryzen 9
9950X3D, NVIDIA graphics and KWin. Each compositor was a separate one with a virtual output. Each load
ran twice for 7 s with 60 changes per second. CPU time is in ms per second, for the application and
then for the compositor. With an idle window, both together need at most 4.
Memory counts half of each buffer that the application shares with the compositor.

| CPU time | Intel, CPU | Intel, wgpu | NVIDIA, CPU | NVIDIA, wgpu |
| --- | ---: | ---: | ---: | ---: |
| **1920x1080** | | | | |
| HUD over 1080p video | 46 + 48 | 46 + 20 | 22 + 29 | 40 + 26 |
| HUD, one label | 18 + 18 | 24 + 16 | 14 + 31 | 25 + 24 |
| List scrolls by 8 pixels | 36 + 63 | 25 + 14 | 33 + 49 | 28 + 27 |
| Controls and dashboard | 18 + 18 | 27 + 18 | 18 + 35 | 29 + 28 |
| Two small windows | 17 + 18 | 35 + 25 | 15 + 34 | 27 + 28 |
| **3840x2160** | | | | |
| HUD over 1080p video | 47 + 46 | 46 + 19 | 18 + 17 | 31 + 17 |
| HUD, one label | 17 + 18 | 27 + 16 | 9 + 19 | 17 + 15 |
| List scrolls by 8 pixels | 142 + 287 | 24 + 17 | 130 + 134 | 24 + 22 |
| Controls and dashboard | 16 + 16 | 26 + 16 | 15 + 32 | 29 + 29 |

| HUD over 1080p video | Intel, CPU | Intel, wgpu | NVIDIA, CPU | NVIDIA, wgpu |
| --- | ---: | ---: | ---: | ---: |
| UI thread, µs per frame | 14 | 404 | 21 | 390 |
| Memory, MB | 17 to 20 | 87 to 90 | 22 to 25 | 120 |
| GPU memory of the application, MB | 0 | 74 | 0 | 65 |
| First frame on the screen, ms | 37 | 65 | 33 | 184 |
| GPU time, application + compositor, ms per second | 0 + 16 | 65 + 6 | unknown | unknown |
| Memory at 3840x2160, MB | 31 to 34 | 87 to 90 | 59 to 62 | 117 |
| GPU memory at 3840x2160, MB | 0 | 175 | 0 | 131 |

- **HUD over video.** Both ways keep 60 frames per second. KWin missed no refresh. The CPU leaves the
  GPU nearly free, which matters next to a video decoder or a game.
- **Scrolling a large window** is the weak case of the CPU. At 3840x2160 the whole window changes, and
  the copy in the compositor costs twice as much as the drawing on Intel. This takes 0.43 of a core
  there, and 29 of 810 changes had no frame of their own. Such an application should ask for `Gpu`.
- **The compositor needs memory too.** GNOME needs 24 MB more with the CPU at 1920x1080, and 36 MB
  more at 3840x2160. The memory of KWin was too uneven to compare.
- **Converting pictures** on the CPU works, but it is expensive. On the machine with KWin, it needs 88
  ms per second in the application and 33 in the compositor, against 10 to 15 and 10 to 13 with planes.

Some numbers may differ on a real screen. The virtual output of GNOME has no refreshes and takes each
frame at once, so missed refreshes are unknown there, and a thread changed the values 60 times per
second. The time from a frame to the screen is that of a virtual output too. A real screen can also
show the video or a wgpu window directly, without mixing. Another program used the NVIDIA GPU during
a part of the runs at 3840x2160. Processors run slower when they have little to do, so CPU times below
about 40 ms can differ by a factor of two between runs.

The host is not tested with a real screen, with screens of different rates, or with an input method.
Compositors other than these two are not tested either. Old X11 desktops are not measured. A window on
X11 only ran through Xwayland.

`/dev/udmabuf` would turn shared memory into a dmabuf without a graphics card. It is the cleaner way,
but the test users could not open it. A hardware decoder can give its dmabuf to the video surface
without any copy. On the Intel machine, the application then needs 40 ms per second and not 238.

## Shaders

Shaders must not need optional GPU features, such as unpacking half floats, which software
Vulkan drivers do not have. The wgpu backend runs on all platforms. Tests compare its pixels
with those of the others.

**The width of an edge.** A shader asks how much the distance to an edge changes from one pixel to the next.
With `fwidth`, a GPU may answer once for four pixels, and Intel GPUs do. Rounded corners then differ by several
steps of a color. So the shaders use `fwidthFine`, which asks for each pixel. WebGL2 has no such question, so
corners there can still differ on such a GPU.

**Boxes without radii.** The cover of a pixel is the part of its column times the part of its row that the box
covers. The distance to the edge is not used. In 0.2 it made some corner pixels up to a quarter paler, and which
ones depended on whether the row and the column are even. Now all corners are the same, also after a move by an
odd number of pixels. The CPU backend can therefore move the pixels of such boxes when a list scrolls, even if
they start between two pixels, as the bars of a chart do.

**Glyphs without a filter.** A glyph with one texel per pixel is on whole pixels, so each pixel is in the middle of
a texel. The shaders read this texel without a filter, which could only add an error. Scaled glyphs need the filter.

**Rare wrong pixels on an Intel GPU.** With the same input, about one picture in ten thousand had one pixel with
another color. The cause is not known. Two cases were in letters, and the one with known values was one step
of a color away. A third was a pixel of the background that became darker, which no glyph in a light color can do.
Data that is missing or old would change more than one pixel, so a mistake of RXUI is unlikely but not
excluded. Reading glyphs without a filter is not proven to help: in the same time, the shaders with the filter had
one case in 19,934 pictures and those without it none in 19,479.

**Dark shadows.** An Intel GPU also rounds a little differently when it blends dark shadows. One test therefore
allows a few pixels more that are two steps away, on all systems but macOS.

With the `wgpu` feature, [a viewport](images.md#a-wgpu-viewport-inside-a-desktop-window) submits its
own drawing first. `Image::from_wgpu` waits for a private texture copy before publishing the image.
Native Metal can sample that copy directly on the same physical device. The test in `metal_webgpu`
overwrites the source and checks a clipped image between two layers on wgpu, native Metal and CPU.
