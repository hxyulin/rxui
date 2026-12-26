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
