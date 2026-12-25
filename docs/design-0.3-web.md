# RXUI 0.3 in a browser

Status: first design. The measurements and corrections follow with the trial.

## Backend

These ways can show the content of a canvas:

| Way | For | Against |
| --- | --- | --- |
| CPU backend and `putImageData` | Small download, no GPU setup, only changed pixels are copied | One thread, and a large change costs time per pixel |
| CPU backend and `createImageBitmap` | No copy into a canvas | It is asynchronous, always takes the whole picture, and needs a second one for the next frame |
| wgpu with WebGPU | Large changes are cheap | Setup is asynchronous, and not every browser has it |
| wgpu with WebGL2 | Runs in nearly all browsers | wgpu brings its validation and shader translation, and there are no storage buffers |
| Shared memory and workers for the CPU | More threads | The page needs special headers, and Rust needs a nightly standard library |

The trial builds the first, third and fourth way and measures them. Bitmaps are measured in plain
JavaScript only. Shared memory is rejected, because most pages cannot set these headers.

`Rendering` stays as on other systems: `Auto`, `Cpu` or `Gpu`. `Gpu` tries WebGPU, then WebGL2, then
the CPU, because it is a wish.

## Host

A browser has no loop that RXUI could own. Each event is a call from outside, and the page goes on
after it. So the host is a set of listeners, and a frame is one `requestAnimationFrame`.

| Part | Shared | Reason |
| --- | --- | --- |
| `Renderer`, `Canvas`, `AnyBackend`, `VideoStream` | Yes | They know no window system |
| `Host`, `Shell`, `HostError`, `Report` | No | They contain winit |
| Pointer and keys | No | They translate events of winit |
| Pacing, surfaces | No | The browser paces, and one bitmap is enough |

winit runs in browsers too. It is rejected, because it has no text input there, takes over the
canvas, and gives no clipboard events. 0.2 came to the same result.

- **Frames.** A change asks for one animation frame. An idle page asks for none. A hidden tab gets
  none from the browser, so nothing is drawn there.
- **Resizing** draws inside of the `ResizeObserver`, before the browser shows the page. Otherwise it
  stretches the old picture for one frame.
- **Pointer** events with capture. A finger that moves scrolls, unless an element captured the
  pointer.
- **Clipboard.** The browser gives the text only in its own `copy`, `cut` and `paste` events. So the
  host leaves these shortcuts to the browser and gives the key to the core in the event.
- **Input method** through a hidden text field, as in 0.2.
- **Tab** leaves the canvas at both ends, as in 0.2.

## Threads and clocks

One thread is enough for the core, if nothing blocks and nothing starts threads.

## Video

A `<video>` of the page lies below the canvas, and the canvas is transparent there. The browser
decodes, scales and mixes it, and a new picture runs no code of RXUI.

## Accessibility

Browsers read elements, not pixels. As in 0.2, the host keeps invisible elements over the canvas.
The core has to provide the changes; see the design of accessibility.
