//! A backend that draws with the CPU, into memory that the caller provides.
//!
//! A GPU driver keeps far more memory for a process than the content of a window needs. This
//! backend needs only a copy of the instances and glyphs, and it draws only the pixels that
//! change. It runs everywhere and uses no system library.
//!
//! The maths is that of `webgpu.wgsl`, in linear light. A pixel gets the same value from a full
//! frame and from one that draws only its surroundings, and on each processor.
mod area;
mod image;
mod kernel;
mod light;
mod paint;
pub(crate) mod pixels;
mod ready;
mod scene;
mod series;
mod shape;
mod simd;
mod stroke;
#[cfg(test)]
mod tests;
mod video;

use crate::{
    scene::{Backend, Counts, Frame, GlyphTexture, GlyphUpload, Nv12, VideoId},
    valid::{changed_spaces, frame_is_valid, glyphs_are_valid, picture_is_valid},
};
pub use area::Area;
use light::Light;
use paint::{Canvas, PART, Painter};
use rustc_hash::FxHashMap;
pub use scene::CpuScene;
use scene::Shift;
use series::SeriesLines;
use std::sync::Mutex;
pub use video::Converter;
use video::Picture;

/// The largest side of a target or picture. Places in it are exact in all sums.
const LIMIT: u32 = 16384;

/// Why the CPU backend could not draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CpuError {
    /// The target is smaller than the frame, or its rows do not start at whole pixels.
    InvalidTarget,
    /// A range or a glyph of the frame is outside of its buffer or texture.
    InvalidFrame,
    /// After the start or an error, a frame needs the spaces and colors.
    IncompleteFrame,
    /// A picture has an odd or unsupported size, or planes of another size.
    InvalidPicture,
}
impl std::fmt::Display for CpuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidTarget => "target does not match the frame",
            Self::InvalidFrame => "frame has a range outside of its data",
            Self::IncompleteFrame => "first frame lacks the spaces or colors",
            Self::InvalidPicture => "video picture has an invalid size",
        })
    }
}
impl std::error::Error for CpuError {}

/// The order of the bytes of a pixel. Each has 8 bits, colors are sRGB and premultiplied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Red, green, blue, alpha.
    Rgba,
    /// Blue, green, red, alpha, which window systems prefer.
    Bgra,
}
/// The memory of a window image or a picture.
#[derive(Debug)]
pub struct CpuTarget<'a> {
    /// All rows, which start at a multiple of four bytes in memory.
    pub pixels: &'a mut [u8],
    /// Bytes from one row to the next.
    pub stride: usize,
    /// The order of bytes, which has to be the same in all targets of a scene.
    pub format: Format,
    /// How many frames of the scene ago `pixels` were drawn: 1 if they show the last frame, and
    /// 0 if their content is unknown.
    pub age: usize,
    /// The target of the last frame with the same stride, if it is another one. Without it, a
    /// target with another age than 1 is drawn completely.
    pub newest: Option<&'a [u8]>,
    /// The window system puts the pixels above something else, and mixes sRGB values instead of
    /// light. Their alpha is then changed, so that black and white below them look as they do
    /// when light is mixed. It has to be the same in all targets of a scene.
    pub is_layer: bool,
}

/// The two glyph textures. Pages without a glyph take no memory.
#[derive(Debug, Default)]
struct Glyphs {
    size: usize,
    mask: Vec<u8>,
    /// Premultiplied sRGB, as red, green, blue and alpha.
    color: Vec<u8>,
}

/// What all scenes share.
#[derive(Debug)]
struct Stock {
    light: Light,
    glyphs: Glyphs,
    videos: FxHashMap<VideoId, Picture>,
    series: Mutex<SeriesLines>,
    /// Counts the uploads of glyphs.
    uploads: u64,
}
/// Draws frames with the CPU.
#[derive(Debug)]
pub struct Cpu {
    stock: Stock,
    /// One for each thread that draws, and the first for this one.
    painters: Vec<Painter>,
}
impl Default for Cpu {
    fn default() -> Self {
        Self::new()
    }
}
impl Cpu {
    /// Creates a backend without glyphs and videos.
    pub fn new() -> Self {
        Self {
            stock: Stock {
                light: Light::new(),
                glyphs: Glyphs::default(),
                videos: FxHashMap::default(),
                series: Mutex::default(),
                uploads: 0,
            },
            painters: (0..threads()).map(|_| Painter::default()).collect(),
        }
    }
    /// Says that the window system shows a video itself, below the content. Its pictures have this
    /// size in pixels. A frame then has a hole at the place of the video, so a new picture draws
    /// nothing. The target needs [`CpuTarget::is_layer`], and [`CpuScene::video_area`] tells where
    /// the picture belongs.
    pub fn set_video_below(&mut self, video: VideoId, size: [u32; 2]) {
        self.stock.videos.entry(video).or_default().put_below(size);
    }
    #[cfg(all(test, feature = "native"))]
    pub(crate) fn video_count(&self) -> usize {
        self.stock.videos.len()
    }
    fn try_draw(
        &mut self,
        scene: &mut CpuScene,
        frame: &Frame<'_>,
        target: CpuTarget<'_>,
    ) -> Result<Counts, CpuError> {
        let [width, height] = frame.size.map(|v| v as usize);
        let CpuTarget { stride, age, .. } = target;
        let bytes = height.checked_mul(stride).ok_or(CpuError::InvalidTarget)?;
        let is_valid = frame.size.iter().all(|&v| v > 0 && v <= LIMIT)
            && stride >= width * 4
            && stride.is_multiple_of(4)
            // The last row can end after its last pixel.
            && target.pixels.len() >= bytes - (stride - width * 4)
            && target.newest.is_none_or(|n| n.len() == target.pixels.len());
        if !is_valid {
            return Err(CpuError::InvalidTarget);
        }
        let cast = |_| CpuError::InvalidTarget;
        let length = target.pixels.len() / 4 * 4;
        let pixels = bytemuck::try_cast_slice_mut(&mut target.pixels[..length]).map_err(cast)?;
        let newest: Option<&[u32]> = match target.newest {
            Some(newest) => Some(bytemuck::try_cast_slice(&newest[..length]).map_err(cast)?),
            None => None,
        };
        if !frame_is_valid(frame) {
            return Err(CpuError::InvalidFrame);
        }
        scene.update(frame, self.stock.uploads, &self.stock.videos)?;
        let mut canvas = Canvas {
            pixels,
            stride: stride / 4,
            top: 0,
            format: target.format,
            is_layer: target.is_layer,
        };
        let whole = [Area::of_size(frame.size)];
        let areas = if canvas.catch_up(scene, age, newest) {
            &scene.damage.areas[..]
        } else {
            &whole
        };
        (self.stock.series.get_mut().expect("lock poisoned")).forget();
        self.paint(scene, areas, &mut canvas);
        let instances = frame.writes.iter().map(|w| w.data.end - w.data.start).sum();
        Ok(Counts {
            instances,
            bytes: u64::from(instances) * size_of::<crate::scene::Instance>() as u64
                + (changed_spaces(frame) * size_of::<crate::scene::Space>()) as u64
                + frame.colors.map_or(0, |c| size_of_val(c) as u64),
            draws: scene.items.len() as u32,
        })
    }
}
impl Cpu {
    fn paint(&mut self, scene: &CpuScene, areas: &[Area], canvas: &mut Canvas<'_>) {
        let stock = &self.stock;
        let pixels: usize = areas.iter().map(|a| a.pixels()).sum();
        if pixels < MANY_PIXELS || self.painters.len() < 2 {
            for area in areas {
                self.painters[0].paint(scene, stock, *area, canvas);
            }
            return;
        }
        let whole = areas.iter().fold(Area::NONE, |all, a| all.around(*a));
        let Area([left, top, right, bottom]) = whole;
        let skipped = (top - canvas.top) as usize * canvas.stride;
        let (format, is_layer) = (canvas.format, canvas.is_layer);
        let stride = canvas.stride;
        let parts = canvas.pixels[skipped..].chunks_mut(PART as usize * stride);
        // Parts differ much in their work, so each thread takes the next one when it is ready.
        // Areas can be next to each other, so a part has a piece of each.
        let parts = Mutex::new((top..bottom).step_by(PART as usize).zip(parts));
        let run = |painter: &mut Painter| {
            loop {
                let next = parts.lock().expect("lock poisoned").next();
                let Some((top, pixels)) = next else {
                    return;
                };
                let part = Area([left, top, right, bottom.min(top + PART)]);
                let mut canvas = Canvas {
                    pixels,
                    stride,
                    top,
                    format,
                    is_layer,
                };
                for area in areas {
                    let area = area.and(part);
                    if !area.is_empty() {
                        painter.paint(scene, stock, area, &mut canvas);
                    }
                }
            }
        };
        let (own, others) = self.painters.split_first_mut().expect("there is one");
        std::thread::scope(|scope| {
            for painter in others {
                scope.spawn(|| run(painter));
            }
            run(own);
        });
    }
}
/// Areas with fewer pixels take less time than it takes to start threads.
const MANY_PIXELS: usize = 400_000;
/// Six threads are a quarter faster than four, but the rest of the system wants cores too.
const MOST_THREADS: usize = 4;
fn threads() -> usize {
    // A system without threads, such as a browser, gives an error.
    std::thread::available_parallelism().map_or(1, |n| n.get().min(MOST_THREADS))
}
impl Canvas<'_> {
    /// Brings the target to the state after the last frame, with the pixels that only moved at
    /// their new place. Returns whether that was possible.
    fn catch_up(&mut self, scene: &CpuScene, age: usize, newest: Option<&[u32]>) -> bool {
        let whole = Area::of_size(scene.size);
        if scene.damage.areas == [whole] {
            return false;
        }
        match newest {
            None if age != 1 => return false,
            None => {}
            Some(newest) => {
                // The history has this frame too.
                let missed = match age {
                    0 => None,
                    _ => scene.history.get(1..age),
                };
                let missed: Vec<_> = match missed {
                    Some(frames) => frames.iter().flatten().copied().collect(),
                    None => vec![whole],
                };
                let is_moved =
                    |area: &Area| (scene.shift.as_ref()).is_some_and(|s| s.area.contains(*area));
                for area in missed.into_iter().filter(|a| !is_moved(a)) {
                    // This frame draws the largest of these parts again. A number that changes in
                    // each frame has nearly the same place in all.
                    let drawn = (scene.damage.areas.iter()).map(|d| d.and(area));
                    let drawn = drawn.max_by_key(|a| a.pixels()).unwrap_or_default();
                    for rest in area.without(drawn) {
                        self.copy(newest, rest, [0; 2]);
                    }
                }
            }
        }
        if let Some(shift) = &scene.shift {
            match newest {
                Some(newest) => self.copy(newest, shift.target(), shift.by),
                None => self.shift(shift),
            }
        }
        true
    }
    /// Copies an area that was `by` earlier in another target.
    fn copy(&mut self, from: &[u32], area: Area, by: [i32; 2]) {
        let Area([left, top, right, bottom]) = area;
        for y in top..bottom {
            let start = (y - by[1]) as usize * self.stride + (left - by[0]) as usize;
            let to = self.row(y, left, right);
            to.copy_from_slice(&from[start..start + to.len()]);
        }
    }
    fn shift(&mut self, shift: &Shift) {
        let Area([left, top, right, bottom]) = shift.target();
        let count = (right - left) as usize;
        let mut row = |y: i32| {
            let start = (y - shift.by[1]) as usize * self.stride + (left - shift.by[0]) as usize;
            let to = y as usize * self.stride + left as usize;
            self.pixels.copy_within(start..start + count, to);
        };
        // A row must not replace one that has yet to move.
        if shift.by[1] > 0 {
            (top..bottom).rev().for_each(&mut row);
        } else {
            (top..bottom).for_each(&mut row);
        }
    }
}

impl Backend for Cpu {
    type Scene = CpuScene;
    type Target<'a> = CpuTarget<'a>;
    type Error = CpuError;

    /// Always, because a frame has ended when [`Self::draw`] returns.
    fn ready(&mut self, _: &mut CpuScene) -> bool {
        true
    }
    fn set_glyphs(&mut self, size: u32, glyphs: &[GlyphUpload]) -> Result<(), CpuError> {
        if !glyphs_are_valid(size, glyphs, LIMIT) {
            self.stock.glyphs = Glyphs::default();
            return Err(CpuError::InvalidFrame);
        }
        let side = size as usize;
        if side != self.stock.glyphs.size {
            self.stock.glyphs = Glyphs {
                size: side,
                ..Glyphs::default()
            };
        }
        for upload in glyphs {
            self.stock.uploads += 1;
            let (texels, bytes) = match upload.texture {
                GlyphTexture::Mask => (&mut self.stock.glyphs.mask, 1),
                GlyphTexture::Color => (&mut self.stock.glyphs.color, 4),
            };
            if texels.is_empty() {
                *texels = vec![0; side * side * bytes];
            }
            let [x, y, width, _] = upload.rect.map(|v| v as usize);
            let rows = texels[y * side * bytes..].chunks_mut(side * bytes);
            let width = width * bytes;
            for (to, from) in rows.zip(upload.pixels.chunks_exact(width)) {
                to[x * bytes..][..width].copy_from_slice(from);
            }
        }
        Ok(())
    }
    fn draw(
        &mut self,
        scene: &mut CpuScene,
        frame: &Frame<'_>,
        target: CpuTarget<'_>,
    ) -> Result<Counts, CpuError> {
        let result = self.try_draw(scene, frame, target);
        scene.valid = result.is_ok();
        result
    }
    fn set_video(&mut self, video: VideoId, picture: &Nv12<'_>) -> Result<(), CpuError> {
        if !picture_is_valid(picture, LIMIT) {
            return Err(CpuError::InvalidPicture);
        }
        self.stock.videos.entry(video).or_default().replace(picture);
        Ok(())
    }
    fn remove_video(&mut self, video: VideoId) {
        self.stock.videos.remove(&video);
    }
}
