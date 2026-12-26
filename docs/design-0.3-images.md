# Images

Status: built in `crates/rxui-core` for all backends.

An image is a picture in full color, such as a map, a photo or a logo. An icon in one color stays an
[icon](design-0.3-style.md), and moving pictures are a [video](design-0.3-video.md).

## The API

```rust,ignore
let map = Image::from_rgba8(width, height, pixels)?;   // sRGB, alpha not multiplied
let photo = Image::decode(&bytes)?;                    // PNG or JPEG, feature `image-decoding`

ui.image(&self.map)                 // `Image`, `Option<Image>`, or a `Value` or `Derived` of one
    .fit(ImageFit::Cover)           // `Contain` if nothing is said, `Cover` or `Fill`
    .width(200.)
    .radius(8.)
    .opacity(0.9)
    .accessibility_label("Map of the field");
ui.bind_image(|this| this.maps.with(|maps| maps.get(this.at.get()).cloned()));

c.image(&self.logo, [x, y, width, height], radius);    // in a canvas
```

- **It is a handle.** A clone shares the pixels, and two images are equal if one is a clone of the other. The
  pixels never change. An image that changes is a `Value<Image>` that gets a new one.
- **It can come from a task.** `Image` can go to other threads. `decode` does all slow work, also the smaller
  copies. For an image from pixels, `prepare` makes them. If nobody did, the first frame that needs them does.
- **Its size takes part in layout.** One pixel is one logical unit. With one side given, or with less room, the
  image keeps its proportions. `Value<Option<Image>>` with `None` has no size and draws nothing.
- **A list row** has the same two functions. The closure of `bind_image` gets the row too.
- **Accessibility.** An image with a label is an image for a screen reader. Without one it is decoration, which
  a screen reader leaves out.
- **Errors.** `from_rgba8` fails with `ImageError::InvalidSize` if the bytes do not fit the size. `decode` fails with
  `ImageError::Decode`, or with `ImageError::TooLarge` if the image has more than 67 million pixels.

## How it is drawn

An image is an instance of the scene like a box. So it is above and below other elements as its order says, it
moves with a scroll area, and clips and opacity work as for a box. The padding and the border of the element are
around it.

**Small copies.** An image that is shown with fewer pixels than it has would flicker and lose thin lines. So RXUI
makes copies with half of the size, a quarter and so on. Their colors are averaged as light, not as sRGB values.
The CPU makes them for all backends, so all backends show the same. A picture mixes the two copies between which
its size is. At one texel per pixel nothing is mixed, and the pixels are those of the image.

**Own textures, no atlas.** Each image has a texture of its own on a GPU. Glyphs share one, because there are
hundreds of small ones. For images, own textures are better:

- The memory goes back when the last window stops to show the image. An atlas would have holes.
- An image that changes each second only replaces its own texture.
- Small copies need no space around them, and an image can be as large as the GPU permits.
- A texture has only the one or two sizes that are shown. A photo of 24 million pixels as a small preview takes
  the memory of the preview on the GPU.

The price is one more draw call for each image, and one for what follows it. If a GPU limits a texture to fewer
pixels, it gets the largest copy that fits. The CPU backend reads the pixels of the image itself.

**The CPU keeps the scaled pixels.** To scale an image costs far more than to copy its pixels. So from the second
frame on, the CPU backend keeps the final pixels of an image that it scales.

- It keeps them for opaque images at full opacity. All others are mixed with what is below them in each frame.
- It only makes the rows that a frame needs.
- They stay valid if the image moves by whole pixels. Another size or a move by a part of a pixel needs new ones.
- They go when the window stops to show the image, or shows another one in its place.
- Each window keeps at most 64 of them, with at most as many pixels as the window has. An image above these limits
  is scaled again when it is drawn.

**Without images** a window has one check of an empty map per frame.

## What it costs

Thousands of instructions per frame on a Mac with Apple silicon at a scale of 1. "Moves" means that the image is
drawn at another place in each frame.

| Frame | CPU | Metal |
| --- | --- | --- |
| A new opaque image with 512 x 512 pixels, shown as it is | 1,000 | 1,700 |
| A new one, shown with 200 x 200 pixels | 17,000 | 15,700 |
| It moves, as it is | 1,000 | 280 |
| It moves, with 200 x 200 pixels | 100 | 280 |
| 64 images with 48 x 48 pixels move, as they are | 1,200 | 460 |
| 64 images with 256 x 256 pixels move, shown with 48 x 48 | 1,000 | 460 |

- The small copies of a new image are most of the second line. In a task, they cost no frame time.
- The CPU numbers of the moving images are those with kept pixels. The first frame that scales an image of
  200 x 200 needs 2,100. The 64 images need 9,900.
- In 1,100 new images of 512 x 512 that come and go on four backends, the memory of the process stays at 53 to
  57 MB.
- A small program without images gets 83 kB larger, from 6.95 to 7.03 MB.
- `image-decoding` adds the crate `image` with its decoders for PNG and JPEG, as in 0.2.

## Files from others

A small file can say that it holds a very large image. A PNG file of 10 KB can become hundreds of megabytes.
`decode` reads the size first. It refuses an image with more than `Image::MAX_DECODED_PIXELS`, which is 67,108,864 or
8,192 x 8,192, before it reserves memory for the pixels. So a harmful file can do this at most:

- It keeps 340 MB, which is 256 MB and a third more for the smaller copies. For a moment `decode` needs up to 800 MB.
  Texts and the color profile of a PNG file may take 64 MB in addition.
- It keeps one thread busy for seconds. `decode` can not be stopped. A task keeps this away from the frames.

An application that takes files from others should check the size of a file, and should not decode many at the same
time. The limit counts pixels and not sides, so a long and narrow image is no error. A photo with 100 million pixels
is above the limit. For such images, use a library of your choice and `from_rgba8`, which has no limit.

## Limits

- Pixels are sRGB with 8 bits. A color profile in a file is ignored.
- The rotation in the metadata of a photo is ignored.
- Animated files show their first picture.
- An image shows its middle with `Cover`. No function chooses another part.
- All pixels stay in the memory of the process while a handle exists, because a new or lost GPU device needs them.
- A larger image than its pixels is smooth. Hard pixels cannot be chosen.
