# Images and video

## Images

```rust
use rxui::*;

struct Photo {
    photo: Value<Option<Image>>,
}

impl View for Photo {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.image(&self.photo)
            .fit(ImageFit::Cover)
            .width(320.)
            .height(200.)
            .radius(theme::RADIUS)
            .accessibility_label("The harbor in the morning");
    }
}

let checker = [255, 255, 255, 255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255, 255];
let image = Image::from_rgba([2, 2], checker).expect("four bytes for each pixel");
let view = Entity::new(Photo { photo: Value::new(Some(image)) });
```

- `image.crop([x, y, width, height])` copies a rectangle measured in pixels from the top left.
  It returns an error if any part lies outside the image or a side is zero. Keep the result for repeated use.
- `Image::from_rgba([width, height], pixels)` takes pixels. `Image::decode(&bytes)` reads a PNG or JPEG file, and
  needs the feature `image-decoding`.
- **Decode in a [task](tasks.md).** An `Image` can go to other threads.
- An image is a handle, and its pixels never change. For a new picture, set a `Value` to another image.
- `ImageFit` is `Contain` by default. `Cover` fills the space and cuts, and `Fill` stretches.
- One pixel of the image is one logical pixel, unless the element has a size.
- `c.image(..)` draws an image in a [canvas](drawing.md).

**Limits.** `Image::decode` refuses a picture with more than `Image::MAX_DECODED_PIXELS`, which are 67 million.
RXUI ignores color profiles and the rotation in the metadata of a photo. An animated file shows its first
picture.

## A wgpu viewport inside a desktop window

Enable the `wgpu` feature. RXUI still draws the window with the [selected renderer](application.md#the-cpu-or-the-gpu).
On macOS that can be native Metal. An image can sit between two RXUI layers in a canvas, take a rounded
clip and stay on screen while the renderer changes. The [viewport example](../crates/rxui/examples/viewport.rs)
draws a triangle with a shader and a target with RXUI. Try its CPU and GPU buttons.

```sh
cargo run -p rxui --features wgpu --example viewport
```

For a sharp image, use `c.size().map(|side| (side * c.scale_factor()).round() as u32)` for the
target size. Skip zero sizes. Reading the scale also redraws the canvas when the window moves
between displays with different pixel densities.

Use `rxui::render::wgpu` for the matching wgpu types. On the UI thread, `Rendering::wgpu_device()`
returns the active device and queue on Linux and Windows when wgpu draws the window. On native Metal or
CPU it returns `None`. Use your own device there. A custom shader still needs a working adapter even when the
window uses the CPU. Keep an ordinary image or a canvas drawing as a fallback if the app must run without one.

1. Render to a texture with `RENDER_ATTACHMENT | COPY_SRC`. Use `Rgba8UnormSrgb` or `Bgra8UnormSrgb`.
   Clear to opaque or premultiply alpha in linear light. Resolve multisampling into a single-sample 2D target.
2. Submit the work. Then call `Image::from_wgpu(&device, &queue, &target)?`. With a texture view, pass
   `view.texture()` to copy the underlying texture. RXUI copies the whole first level of a single-layer texture.
3. Draw the result with `ui.image(&image)` or `c.image(&image, rect, radius)`.
   Draw overlay marks afterwards. Put independently changing overlays on another canvas in a `ui.stack()`.

**Cost.** Each new image owns a GPU copy. The call waits for that copy so that the native queue can
safely sample it and the producer can reuse its target. Full-resolution sampling stays on the GPU with
the same wgpu device or the same underlying Metal device. CPU drawing, another device, cropping and
building smaller levels each need pixels in memory. They share one lazy readback per image.
For live content, size the target to the viewport in physical pixels. Reuse the pipeline and render target
on a worker. Create a [writer](tasks.md) on the UI thread with `let writer = picture.writer()` where
`picture` is a `Value<Option<Image>>`. Move the writer to the worker and call `writer.set(Some(image))`
after each changed frame. Only the latest image reaches the next UI frame.
If a smaller level will be needed, call `image.prepare()` before sending. Recheck the device after a renderer
switch or device loss. An image keeps its original device alive until the last handle goes away.

**Other hosts.** If the engine owns the window, [embed RXUI](embedding.md) on its device.
Both texture APIs require the same major version of wgpu. For an older engine, copy rows to a buffer
on its device, remove row padding and convert to straight RGBA before calling `Image::from_rgba`.
Browsers can use RGBA images or an embedded view. The blocking snapshot API is desktop only.

## Video

A video stream has two ends. The view shows the stream, and a thread sends the pictures:

```rust
use rxui::{video::{Picture, VideoStream}, *};
use std::rc::Rc;

struct Camera {
    stream: Rc<VideoStream>,
}

impl View for Camera {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.video(&self.stream).height(180.);
    }
}

let (stream, writer) = video::stream();
std::thread::spawn(move || {
    let size = [64, 64];
    let gray = Picture { size, luma: vec![128; 64 * 64], chroma: vec![128; 64 * 32] };
    writer.send(gray);
});
let camera = Entity::new(Camera { stream });
```

- A `Picture` has one byte of brightness for each pixel, and two bytes of color for each four pixels. Video decoders
  call this format NV12.
- `WindowOptions::video` fills a whole window with a stream, below all elements. The example
  [`hud`](../crates/rxui/examples/hud.rs) does it.
- A new picture runs no code of the view.
- RXUI contains no decoder and plays no sound.
- `video::stream()` needs the feature `native`.

**From a hardware decoder,** a picture can reach the screen without a copy. `writer.import(..)` takes a
`CVPixelBuffer` on macOS and a dmabuf on Linux, but nothing on Windows yet, and `writer.show(..)` shows it. `import` returns an error if the
system cannot show the format. Then copy the picture with `send`.

**With the CPU on macOS and Wayland,** a window shows only one stream at a time. Use `Rendering::Gpu` for several.

**In a browser,** put a `<video>` below the canvas, and call `WebCanvas::above_page()`.
