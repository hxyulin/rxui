//! Images: pixels in full color that elements show.
#[cfg(any(target_os = "macos", feature = "wgpu"))]
use crate::scene::Draw;
use crate::{
    cpu::pixels,
    record::Prop,
    value::{Derived, Value},
};
#[cfg(any(target_os = "macos", feature = "wgpu"))]
use rustc_hash::FxHashMap;
#[cfg(any(target_os = "macos", feature = "wgpu"))]
use std::rc::{Rc, Weak};
use std::{
    fmt,
    ops::Range,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

#[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
mod gpu;

enum Pixels {
    Memory(Vec<u8>),
    #[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
    Gpu(Box<gpu::Snapshot>),
}

/// A picture in full color, such as a photo, a map or a logo. [`Ui::image`](crate::Ui::image) and
/// [`Canvas::image`](crate::Canvas::image) show it.
///
/// It is a handle: a clone is cheap and shares the pixels. It can go to other threads, so a task can
/// make it. Two images are equal if one is a clone of the other. The pixels never change. For
/// new ones, make another image.
///
/// ```
/// # extern crate rxui_core as rxui;
/// use rxui::Image;
/// let red = Image::from_rgba([2, 1], vec![255, 0, 0, 255, 255, 0, 0, 255]).unwrap();
/// assert_eq!(red.size(), [2, 1]);
/// assert_eq!(red, red.clone());
/// ```
#[derive(Clone)]
pub struct Image(Arc<Data>);
struct Data {
    #[cfg_attr(
        not(any(target_os = "macos", feature = "wgpu")),
        allow(dead_code, reason = "only textures need it")
    )]
    id: u64,
    size: [u32; 2],
    /// Premultiplied sRGB, as red, green, blue and alpha.
    pixels: Pixels,
    is_opaque: bool,
    /// Copies with half of the size, a quarter and so on, down to one pixel.
    smaller: OnceLock<Vec<Level>>,
}
#[derive(Debug)]
pub(crate) struct Level {
    pub size: [u32; 2],
    pub pixels: Vec<u8>,
}
static NEXT: AtomicU64 = AtomicU64::new(0);

impl Image {
    /// Makes an image with this width and height of rows without padding. Each pixel has red, green, blue and alpha as sRGB,
    /// not multiplied with the alpha. A `Vec` is not copied.
    ///
    /// One pixel is one logical unit, unless the element has another size.
    ///
    /// # Errors
    ///
    /// Fails if a side is zero, or if there are not `width * height * 4` bytes.
    pub fn from_rgba(
        [width, height]: [u32; 2],
        pixels: impl Into<Vec<u8>>,
    ) -> Result<Self, ImageError> {
        let mut pixels = pixels.into();
        let needed = (width as usize)
            .checked_mul(height as usize)
            .and_then(|count| count.checked_mul(4));
        if needed != Some(pixels.len()) || pixels.is_empty() {
            return Err(ImageError::InvalidSize);
        }
        let is_opaque = pixels::premultiply(&mut pixels);
        Ok(Self::premultiplied([width, height], pixels, is_opaque))
    }
    fn premultiplied(size: [u32; 2], pixels: Vec<u8>, is_opaque: bool) -> Self {
        Self(Arc::new(Data {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            size,
            pixels: Pixels::Memory(pixels),
            is_opaque,
            smaller: OnceLock::new(),
        }))
    }
    fn pixels(&self) -> &[u8] {
        match &self.0.pixels {
            Pixels::Memory(bytes) => bytes,
            #[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
            Pixels::Gpu(snapshot) => snapshot.pixels(),
        }
    }
    /// Copies a rectangle of pixels, measured from the top left. The whole image shares
    /// its pixels with the original. For repeated drawing, keep the result.
    ///
    /// # Errors
    ///
    /// Returns [`ImageError::InvalidSize`] for an empty rectangle or one outside the image.
    pub fn crop(&self, [x, y, width, height]: [u32; 4]) -> Result<Self, ImageError> {
        let [w, h] = self.size();
        if width == 0 || height == 0 || width > w.saturating_sub(x) || height > h.saturating_sub(y)
        {
            return Err(ImageError::InvalidSize);
        }
        if [width, height] == [w, h] {
            return Ok(self.clone());
        }
        // The source already fits in memory, so a contained rectangle does too.
        let stride = w as usize * 4;
        let start = y as usize * stride;
        let left = x as usize * 4;
        let right = left + width as usize * 4;
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        for row in self.pixels()[start..]
            .chunks_exact(stride)
            .take(height as usize)
        {
            pixels.extend_from_slice(&row[left..right]);
        }
        let opaque = self.0.is_opaque || pixels[3..].iter().step_by(4).all(|&a| a == 255);
        Ok(Self::premultiplied([width, height], pixels, opaque))
    }
    /// The pixels without the alpha in their colors, as [`Self::from_rgba`] takes them.
    #[cfg(all(
        any(target_os = "linux", windows, target_os = "macos"),
        feature = "native"
    ))]
    pub(crate) fn straight_pixels(&self) -> Vec<u8> {
        let mut pixels = self.pixels().to_vec();
        pixels::unmultiply(&mut pixels);
        pixels
    }
    /// The most pixels that [`Self::decode`] takes: 67,108,864, such as 8,192 x 8,192.
    #[cfg(feature = "image-decoding")]
    pub const MAX_DECODED_PIXELS: u64 = 1 << 26;
    /// Reads a file in the format PNG or JPEG, and does the work of [`Self::prepare`].
    ///
    /// A photo needs many milliseconds. Do this in a task, so that no frame waits for it.
    ///
    /// # Files from others
    ///
    /// A small file can say that it holds a very large image. So this reads the size first, and
    /// refuses an image with more than [`Self::MAX_DECODED_PIXELS`] before it reserves memory for
    /// the pixels. An image at the limit keeps 340 MB, and needs up to 800 MB for a moment. What a
    /// PNG file holds beside the pixels, such as texts and a color profile, may take 64 MB.
    ///
    /// A harmful file below the limits can still use that memory, and a processor for seconds. The
    /// work can not be stopped. So check the size of the file, and do not read many such files at
    /// the same time. If your application needs smaller images only, compare [`Self::size`] and
    /// drop those that are larger. For larger images, read the file with a library of your choice
    /// and use [`Self::from_rgba`].
    ///
    /// # Errors
    ///
    /// Fails with [`ImageError::TooLarge`] above the limit, and with [`ImageError::Decode`] if the
    /// bytes are not such a file.
    #[cfg(feature = "image-decoding")]
    pub fn decode(bytes: &[u8]) -> Result<Self, ImageError> {
        use image_codec::ImageDecoder as _;
        const BESIDE_PIXELS: u64 = 64 << 20;
        let failed = |error: image_codec::ImageError| ImageError::Decode(Arc::new(error));
        let mut reader = image_codec::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|error| failed(error.into()))?;
        let mut limits = image_codec::Limits::no_limits();
        limits.max_alloc = Some(BESIDE_PIXELS);
        reader.limits(limits);
        let decoder = reader.into_decoder().map_err(failed)?;
        let (width, height) = decoder.dimensions();
        if u64::from(width) * u64::from(height) > Self::MAX_DECODED_PIXELS {
            return Err(ImageError::TooLarge {
                size: [width, height],
            });
        }
        let decoded = image_codec::DynamicImage::from_decoder(decoder)
            .map_err(failed)?
            .into_rgba8();
        let image = Self::from_rgba([width, height], decoded.into_raw())?;
        image.prepare();
        Ok(image)
    }
    /// Width and height in pixels.
    pub fn size(&self) -> [u32; 2] {
        self.0.size
    }
    /// Makes the smaller copies that an image needs where it is shown with less pixels than it
    /// has. They need a third more memory. Otherwise the first frame that needs them makes them,
    /// which takes some milliseconds per million pixels. So call this in the task that makes a
    /// large image.
    pub fn prepare(&self) {
        self.smaller();
    }
    fn smaller(&self) -> &[Level] {
        self.0.smaller.get_or_init(|| {
            let mut levels: Vec<Level> = Vec::new();
            loop {
                let (size, pixels) = match levels.last() {
                    Some(last) => (last.size, last.pixels.as_slice()),
                    None => (self.0.size, self.pixels()),
                };
                if size == [1; 2] {
                    return levels;
                }
                let (size, pixels) = pixels::halved(size, pixels);
                levels.push(Level { size, pixels });
            }
        })
    }
    /// Differs from that of all other images.
    #[cfg_attr(
        not(any(target_os = "macos", feature = "wgpu")),
        allow(dead_code, reason = "only textures need it")
    )]
    pub(crate) fn id(&self) -> u64 {
        self.0.id
    }
    pub(crate) fn is_opaque(&self) -> bool {
        self.0.is_opaque
    }
    /// How many sizes there are: the image itself and its smaller copies.
    pub(crate) fn level_count(&self) -> u32 {
        self.0.size[0].max(self.0.size[1]).ilog2() + 1
    }
    /// The size and the pixels after halving the size `level` times.
    pub(crate) fn level(&self, level: u32) -> ([u32; 2], &[u8]) {
        match level.checked_sub(1) {
            None => (self.0.size, self.pixels()),
            Some(at) => {
                let level = &self.smaller()[at as usize];
                (level.size, &level.pixels)
            }
        }
    }
    /// The levels for an image that is shown with this many of its pixels per pixel of the window:
    /// one, or two between which the size is.
    pub(crate) fn levels_for(&self, texels: f32) -> Range<u32> {
        let last = self.level_count() - 1;
        // This also takes what is not a number.
        let halvings = texels.max(1.).log2().min(last as f32);
        let near = halvings.round();
        if (halvings - near).abs() < 1. / 256. {
            return near as u32..near as u32 + 1;
        }
        halvings as u32..halvings as u32 + 2
    }
}
impl PartialEq for Image {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for Image {}
impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [width, height] = self.0.size;
        write!(f, "Image({width} x {height})")
    }
}

/// How an image fits into an element with another shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImageFit {
    /// All of the image, as large as it can be. The rest of the element stays free.
    #[default]
    Contain = 0,
    /// Fills the element. What is left of the image on two opposite sides is cut off.
    Cover,
    /// Fills the element with all of the image, which changes its proportions.
    Fill,
}
impl ImageFit {
    pub(crate) fn of_code(code: u32) -> Self {
        match code {
            1 => Self::Cover,
            2 => Self::Fill,
            _ => Self::Contain,
        }
    }
    /// Where an image goes in an area with this size, as left, top, width and height, and the
    /// share of the image that shows on each axis. That is the middle of the image.
    pub(crate) fn place(self, image: [u32; 2], [w, h]: [f32; 2]) -> ([f32; 4], [f32; 2]) {
        let image = image.map(|v| v as f32);
        let [x, y] = [w / image[0], h / image[1]];
        match self {
            Self::Contain => {
                let size = image.map(|v| v * x.min(y));
                let left = [(w - size[0]) * 0.5, (h - size[1]) * 0.5];
                ([left[0], left[1], size[0], size[1]], [1.; 2])
            }
            Self::Cover => {
                let most = x.max(y);
                ([0., 0., w, h], [x / most, y / most])
            }
            Self::Fill => ([0., 0., w, h], [1.; 2]),
        }
    }
}

/// Why there is no image.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum ImageError {
    /// A side is zero, or the number of bytes does not fit the size.
    InvalidSize,
    /// The texture cannot be copied or the graphics device failed.
    #[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
    Gpu(String),
    /// The bytes are not a PNG or JPEG file that can be read.
    #[cfg(feature = "image-decoding")]
    Decode(Arc<dyn std::error::Error + Send + Sync>),
    /// The image in a file has more pixels than [`Image::MAX_DECODED_PIXELS`].
    #[cfg(feature = "image-decoding")]
    TooLarge {
        /// Width and height that the file states.
        size: [u32; 2],
    },
}
impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            #[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
            Self::Gpu(message) => write!(f, "cannot copy the texture: {message}"),
            Self::InvalidSize => f.write_str("the size of an image does not fit its pixels"),
            #[cfg(feature = "image-decoding")]
            Self::Decode(error) => write!(f, "cannot read an image: {error}"),
            #[cfg(feature = "image-decoding")]
            Self::TooLarge { size: [w, h] } => write!(
                f,
                "an image of {w} x {h} pixels is above the limit of {} pixels",
                Image::MAX_DECODED_PIXELS
            ),
        }
    }
}
impl std::error::Error for ImageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            #[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
            Self::Gpu(_) => None,
            Self::InvalidSize => None,
            #[cfg(feature = "image-decoding")]
            Self::TooLarge { .. } => None,
            #[cfg(feature = "image-decoding")]
            Self::Decode(error) => Some(&**error),
        }
    }
}

/// What a GPU backend makes of images: a texture for each image and size that a scene shows.
///
/// Only the scenes keep the textures. So one ends with the first frame of a scene that does not show
/// it, or with the scene.
#[cfg(any(target_os = "macos", feature = "wgpu"))]
#[derive(Debug)]
pub(crate) struct Textures<T>(FxHashMap<(u64, u32, u32), Weak<T>>);
#[cfg(any(target_os = "macos", feature = "wgpu"))]
impl<T> Default for Textures<T> {
    fn default() -> Self {
        Self(FxHashMap::default())
    }
}
#[cfg(any(target_os = "macos", feature = "wgpu"))]
impl<T> Textures<T> {
    /// Replaces the textures of a scene by those of its next frame, one for each image in the draw
    /// list. `make` gets an image, its first level and the number of levels. No level is
    /// larger than `limit`.
    pub fn follow<E>(
        &mut self,
        draws: &[Draw],
        scene: &mut Vec<Rc<T>>,
        limit: u32,
        mut make: impl FnMut(&Image, u32, u32) -> Result<T, E>,
    ) -> Result<(), E> {
        let mut next = Vec::new();
        let count = self.0.len();
        for draw in draws {
            let Draw::Image { image, levels, .. } = draw else {
                continue;
            };
            let [width, height] = image.size();
            let mut levels = levels.clone();
            while width.max(height) >> levels.start > limit {
                levels = levels.start + 1..levels.start + 2;
            }
            let count = levels.end - levels.start;
            let known = self.0.entry((image.id(), levels.start, count)).or_default();
            next.push(match known.upgrade() {
                Some(texture) => texture,
                None => {
                    let texture = Rc::new(make(image, levels.start, count)?);
                    *known = Rc::downgrade(&texture);
                    texture
                }
            });
        }
        *scene = next;
        if self.0.len() > count {
            self.0.retain(|_, texture| texture.strong_count() > 0);
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.0.values().filter(|t| t.strong_count() > 0).count()
    }
}

impl From<&Image> for Prop<Option<Image>> {
    fn from(image: &Image) -> Self {
        Some(image.clone()).into()
    }
}
impl From<Image> for Prop<Option<Image>> {
    fn from(image: Image) -> Self {
        Some(image).into()
    }
}
impl From<&Option<Image>> for Prop<Option<Image>> {
    fn from(image: &Option<Image>) -> Self {
        image.clone().into()
    }
}
macro_rules! followed {
    ($($source:ty)*) => {$(impl From<$source> for Prop<Option<Image>> {
        fn from(value: $source) -> Self {
            let value = value.clone();
            Self::bound(move || Some(value.get()))
        }
    })*};
}
followed!(&Value<Image> Value<Image> &Derived<Image> Derived<Image>);

const _: () = {
    const fn can_change_threads<T: Send + Sync>() {}
    can_change_threads::<Image>();
};

#[cfg(all(test, any(target_os = "macos", feature = "wgpu")))]
mod tests {
    use super::*;

    fn draw(image: &Image, levels: Range<u32>) -> Draw {
        let image = image.clone();
        Draw::Image {
            image,
            instances: 0..1,
            levels,
        }
    }
    #[test]
    fn a_texture_lives_as_long_as_a_scene_shows_it() {
        let image = |side: u32| {
            let pixels = vec![255; (side * side * 4) as usize];
            Image::from_rgba([side, side], pixels).unwrap()
        };
        let (large, small) = (image(64), image(8));
        let mut textures = Textures::default();
        let (mut one, mut other) = (Vec::new(), Vec::new());
        let mut made = Vec::new();
        let mut follow = |scene: &mut Vec<Rc<[u32; 2]>>, draws: &[Draw]| {
            let make = |_: &Image, first, count| {
                made.push([first, count]);
                Ok::<_, ()>([first, count])
            };
            textures.follow(draws, scene, 32, make).unwrap();
            (std::mem::take(&mut made), textures.count())
        };
        // No level is larger than the limit. Two elements share a texture.
        let both = [draw(&large, 0..2), draw(&small, 0..1), draw(&small, 0..1)];
        assert_eq!(follow(&mut one, &both), (vec![[1, 1], [0, 1]], 2));
        assert_eq!(follow(&mut other, &both[1..2]), (vec![], 2));
        assert_eq!(follow(&mut one, &both[..1]), (vec![], 2));
        assert_eq!(follow(&mut other, &[]), (vec![], 1));
        assert_eq!(follow(&mut one, &[draw(&large, 2..4)]), (vec![[2, 2]], 1));
        assert_eq!(follow(&mut one, &[]), (vec![], 0));
        for _ in 0..1000 {
            follow(&mut one, &[draw(&image(8), 0..1)]);
        }
        assert!(textures.0.len() <= 2, "old names are forgotten");
    }
}
