# Hardware video without copies

Status: built in `crates/rxui-slice` for macOS and Linux.

This page belongs to "Live video and overlays" in the [design of 0.3](design-0.3.md). A picture from a
hardware decoder reaches the screen without a copy through the CPU, also when RXUI draws the
interface with the CPU.

## The API

A decoder has a small set of buffers and uses them again and again. So there are two steps:

```rust,ignore
// Once for each buffer of the decoder.
let buffer = writer.import(&Dmabuf { size, format, planes: &planes, colors: Some(colors) })?;
// For each picture. `frame` is whatever keeps the buffer from being used again.
writer.show(&buffer, frame)?;
```

- On Linux the source is a `Dmabuf`: borrowed file descriptors, offsets, strides, the DRM format and
  modifier, and the colors. On macOS it is a `CVPixelBuffer`, which has all of this in it.
- `import` answers whether the picture can be shown. Its error says why not.
- `show` returns `Result<(), VideoError>`. `frame` is a value of the application, such as the frame of the decoder. RXUI
  drops it when it does not need the buffer any more.
- `send(picture)` stays. It copies, and works everywhere. Both can be mixed in one stream.
- `formats()` lists what the window takes, on Linux.

On macOS, import each picture anew. It is cheap there, and a `CVPixelBuffer` that the application keeps
does not go back to its pool.

## In a window

```rust,ignore
let (stream, writer) = video::stream();   // an `Rc<VideoStream>` for a view
ui.video(&self.stream).height(180.);   // an element as any other
```

An element shows the stream with its aspect. It can be clipped, scrolled and faded, and others can be
above or below it. A new picture runs no code of the view. The view keeps the stream.

Each stream has a `VideoId`. `video::stream()` gives numbers from 2³¹ on. A program with a renderer of its own calls
`VideoStream::new(VideoId(n), ..)` and chooses smaller numbers, so the two never meet.

| Backend | Where the picture is | A new picture | Videos in a window |
| --- | --- | --- | --- |
| Metal, wgpu | In the content | A frame of the GPU | Any number |
| CPU on macOS and Wayland | In a layer below the content, which has a hole there | No drawing | One |
| CPU on X11 | In the content, with a copy | The CPU draws its pixels | Any number |

`WindowOptions::video` fills the window, below all elements. With the CPU on macOS and Wayland, it uses
the same layer, so such a window has no room for an element with a video.

**No black area.** Before the first picture, the element shows what is behind it. It does the same, and
the log has one error, for

- a stream that was dropped or belongs to another host,
- a second video in a window that can show only one.

**What several layers would need:** a list of layers for each window in the order of the elements, a
picture size and a place for each, and a rule for videos that overlap. The holes work for any number.
On Wayland, each layer is one more subsurface.

**The hole.** The content and the place of the layer change together. If a picture has another size, it
waits for the frame that changes the hole. On Wayland, a subsurface has whole logical pixels, so the
picture is up to one pixel larger than the hole on each side, and the content covers that. The window
system mixes sRGB values, so a faded video differs a bit from the GPU backends: by 27 of 255 at most in
the test with half of the opacity.

RXUI knows no decoder library. The application writes the few lines that turn a frame of its library
into a `Dmabuf`. The example does this for libavcodec in a program of its own.

## Who has a buffer

RXUI has at most three pictures of a stream: one that waits, one on the screen, and the one before
it until the window system lets go. A picture that is replaced before it was shown goes back at once.

| Buffers for RXUI | Result on Linux |
| --- | --- |
| 1 | Playback stops, because the only picture stays on the screen |
| 2 | 60 pictures per second; the decoder waits for each buffer |
| 3 | The same |
| More | The decoder never waits |

`frame` is dropped on the UI thread, or on the thread that calls `show`. So it has to be `Send`, and
its `Drop` must not take long. Do not show a buffer again before its `frame` was dropped.

When a buffer returns depends on the system:

- **Wayland:** after `wl_buffer.release`.
- **A GPU backend:** after the last frame that reads the buffer has finished.
  Metal waits for outstanding decoder reads when the backend closes.
- **Layers on macOS:** as soon as the layer has the next picture. The window server may still read the
  old one. A `CVPixelBufferPool` knows this and does not hand out such a surface. An application with
  surfaces of its own has to ask `IOSurfaceIsInUse`.

## Fences

- The compositor waits for the fence that the kernel keeps in a dmabuf.
- Vulkan does not. With a GPU backend, `show` waits for the fence, for at most one second. This is on
  the thread of the writer. Both planes share that deadline. On timeout or a fence error,
  `show` returns `VideoError::Timeout` or `VideoError::Fence`. It drops the rejected frame and leaves
  the previous picture in place.
- NVIDIA's driver has no such fences. The picture has to be finished before `show`.
- An application with a fence in a file of its own waits for it before `show`. Explicit sync
  (`wp_linux_drm_syncobj_v1`) can later be a field next to the picture. It is not built.

## Refusals

The application learns about format and memory refusals from `import`:

| `VideoError` | Meaning | What the application can do |
| --- | --- | --- |
| `NoPlace` | The window system has no place for it, as X11 with the CPU | Copy, or use a GPU backend |
| `Format` | The format or the modifier is not known | Let the decoder write one of `formats()`, or copy |
| `Colors` | The system cannot be told these colors | Let the decoder's video processor change them, pass `None`, or copy |
| `Memory` | The memory cannot be read | Copy |
| `Invalid` | The description is wrong, as an odd size | Correct it |

RXUI does not copy by itself. It would need a decoder library or a GPU to read memory in tiles, and
a silent copy hides the cost.

The colors matter in practice. GNOME 46 cannot be told about BT.709 and assumes BT.601. The video
processor of the GPU changes the picture without a CPU copy. With `colors: None`, strong colors are
wrong: a green of (14, 223, 4) becomes (31, 255, 13).

## GPU backends

- **Metal** makes a texture from each plane of the `IOSurface`. It takes BT.709 with limited range.
- **wgpu 31** makes a texture from a dmabuf with one plane, on Vulkan. RXUI makes two, one for
  brightness and one for color. wgpu does not tell which modifiers a GPU reads, so RXUI asks Vulkan
  through `ash`, which wgpu uses too. No fork is needed.
- NVIDIA's driver imports memory in rows without an error but reads zeros. RXUI does not offer rows
  there.
- The memory has to be of the GPU that draws. An AMD driver accepted memory of another card and lost
  the device when it drew. A dmabuf does not tell its card, so RXUI cannot refuse this.

## Results

H.264, 1080p with 60 pictures per second, below the HUD example. The numbers are CPU time in
milliseconds per second, as the range of two runs. "All" is the application, the decoder and the
compositor. The copying way has one more copy in the test decoder, which takes about 28 ms on Intel
and 12 to 17 ms on NVIDIA. An application with the decoder inside does not have it.

| System | Interface | Way | Application | Compositor | All |
| --- | --- | --- | ---: | ---: | ---: |
| GNOME, Intel | CPU | Copy | 76–79 | 63–66 | 238–239 |
| GNOME, Intel | CPU | No copy, colors changed | 12–13 | 14 | 39–41 |
| GNOME, Intel | CPU | No copy, `colors: None` | 13–14 | 12–13 | 34–36 |
| GNOME, Intel | wgpu | Copy | 82–84 | 26–27 | 204–207 |
| GNOME, Intel | wgpu | No copy | 22–24 | 13–15 | 43–48 |
| KWin, NVIDIA | CPU | Copy | 29–36 | 13–17 | 75–89 |
| KWin, NVIDIA | CPU | No copy | 7–12 | 15–25 | 30–48 |
| KWin, NVIDIA | wgpu | Copy | 37–39 | 12–14 | 78–84 |
| KWin, NVIDIA | wgpu | No copy | 19–27 | 17–23 | 45–62 |

The video processor costs GPU time on Intel: 237 ms per second in the decoder, against 121 without it
and 73 with the copy. HEVC is similar in CPU time: 255 to 44 on Intel, and 88 to 59 on NVIDIA.

Both compositors ran without a monitor, so none of them could put a picture on a hardware plane.

Decoder and compositor can use different cards. KWin on NVIDIA refused the tiles of an AMD decoder. It
showed rows, without a CPU copy.

## 10 bit and HDR

They are refused with `Format` today. The API needs this for them:

- the formats P010 on Linux and `x420` on macOS, which `DmabufFormat` and `CVPixelBuffer` can name;
- a matrix for BT.2020, a transfer function and the brightness of the mastering display in `Colors`;
- a refusal when the compositor or the GPU backend cannot show them, which `VideoError::Colors` covers.

The steps `import` and `show` stay the same.

## Limits

- A stream is made before the host runs.
- A picture begins at the left top corner of its memory. Other crops need two more numbers.
- The backend frees the last picture of a stream with the next frame of any window after the stream was
  dropped and no window shows it. A backend of an application does this in `Backend::remove_video`.
- A buffer belongs to the stream that imported it. Two windows need two imports.
- AMD as decoder and drawing GPU was tested with memory in rows, not with a real decoder.
- On Intel, memory in rows was tested in the same way. The decoder there always wrote tiles.
- No test had a monitor, a hardware plane or a real camera link.

## What was considered

- **A picture that owns its file descriptors, sent each time.** The compositor would import each
  picture again.
- **A callback when a buffer returns.** A value that is dropped does the same, cannot be forgotten, and
  is what decoder libraries for Rust already have.
- **RXUI copies when it cannot show.** See above.
- **RXUI makes the buffers and the decoder writes into them.** Few decoders accept that.
- **`create_immed` for the import.** It is faster, but the compositor may end the connection when it
  refuses. `create` answers.
- **Waiting for the answer in the UI thread.** The import waits for the compositor, so it belongs to
  the thread of the decoder.
