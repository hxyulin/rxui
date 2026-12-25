# Hardware video without copies

Status: design, before the prototype.

This page belongs to "Live video and overlays" in the [design of 0.3](design-0.3.md). A picture from a
hardware decoder should reach the screen without a copy through the CPU, also when RXUI draws the
interface with the CPU.

## The API

A decoder has a small set of buffers and uses them again and again. So there are two steps:

```rust,ignore
// Once for each buffer of the decoder.
let buffer = video.import(&Dmabuf { size, format, modifier, planes, colors })?;
// For each picture. `frame` is whatever keeps the buffer from being used again.
video.show(&buffer, frame);
```

- On Linux the source is a `Dmabuf`: borrowed file descriptors, offsets, strides, the DRM format and
  modifier, and the colors. On macOS it is a `CVPixelBuffer`, which has all of this in it.
- `import` answers whether the picture can be shown. Its error says why not.
- `show` never fails and never waits. `frame` is a value of the application, such as the frame of the
  decoder. RXUI drops it when nobody reads the buffer any more. This gives the buffer back.
- `send(picture)` stays. It copies, and works everywhere. Both can be mixed in one stream.

RXUI knows no decoder library. The application writes the few lines that turn a frame of its library
into a `Dmabuf`.

## Who has a buffer

RXUI has at most three pictures of a stream in one window: one that waits, one on the screen, and
the one before it until the window system lets go. A picture that is replaced before it was shown goes
back at once. A decoder needs three buffers more than it uses itself. With fewer, it has to wait for
the next return, which comes without a further call of `show`.

`frame` is dropped on the UI thread, or on the thread that calls `show`. So it has to be `Send`, and
its `Drop` must not take long.

## Fences

- The compositor waits for the fence that the kernel keeps in a dmabuf.
- A GPU backend does not. The thread of the writer waits for it before the picture goes to the UI
  thread.
- A driver without such fences needs a finished picture. A fence in a file of its own can be waited
  for in the same way by the application.

## Refusal

The application learns it from `import`, with a reason:

| Reason | What the application can do |
| --- | --- |
| The format or the modifier is not known | Ask for `formats()` and let the decoder write one of these, or copy |
| The colors cannot be told | Let the decoder's video processor change them, accept a small error, or copy |
| The window system has no place for it, as X11 with the CPU | Copy |
| The memory cannot be read, as that of another card | Copy |

RXUI does not copy by itself. It would need a decoder library or a GPU to read memory in tiles, and
a silent copy hides the cost.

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
