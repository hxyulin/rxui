//! What the core gives to a backend for one frame.
//!
//! The backend keeps instances and tables between frames. A frame has only what changed, and
//! the list of draws. Positions are in logical pixels with y down.
use crate::image::Image;
pub use crate::rounds::{RoundClip, Rounds};
use std::ops::Range;

/// One box, glyph or shape. All kinds share a format, a buffer and a shader.
///
/// The fields are described for a box and a glyph. [`Kind`] tells what a shape of a canvas has
/// in them.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Instance {
    /// Left, top, width and height within the [`Space`].
    pub rect: [f32; 4],
    /// For a box, the radii from the top left, clockwise. For a glyph, left, top, width and
    /// height in texels of the glyph texture.
    pub shape: [f32; 4],
    /// Fill, or the color of a glyph; see [`Color`].
    pub color: Color,
    /// Color of the border of a box. A shadow does not use it.
    pub border_color: Color,
    /// Width of the border inside `rect`, or the standard deviation of a shadow.
    pub border: f32,
    /// Index of the [`Space`] in the low 24 bits, and the [`Kind`] in the high 8 bits.
    pub space_kind: u32,
}
impl Instance {
    /// Positions of a [`Kind::Triangle`] in its space, in vertex order.
    pub fn triangle_positions(&self) -> [[f32; 2]; 3] {
        let [x, y, u, v] = self.rect;
        [[x, y], [u, v], [self.shape[0], self.shape[1]]]
    }
    /// Paints of a [`Kind::Triangle`], in the order of [`Self::triangle_positions`].
    pub fn triangle_colors(&self) -> [Color; 3] {
        let third = Color(self.shape[2] as u32 | (self.shape[3] as u32) << 16);
        [self.color, self.border_color, third]
    }
    /// Normalized image coordinates of a [`Kind::TexturedTriangle`].
    pub fn triangle_uvs(&self) -> [[f32; 2]; 3] {
        self.triangle_colors()
            .map(|v| [(v.0 & 65535) as f32 / 65535., (v.0 >> 16) as f32 / 65535.])
    }
    /// Packs the index of a space and a kind for [`Self::space_kind`].
    pub const fn pack(space: u32, kind: Kind) -> u32 {
        space & 0x00ff_ffff | (kind as u32) << 24
    }
    /// How many numbers [`Self::data`] holds.
    pub const DATA: usize = 11;
    /// An entry of the kind [`Kind::Empty`] with numbers for the shape before it. What is left
    /// is zero.
    ///
    /// # Panics
    /// If there are more than [`Self::DATA`] numbers.
    pub fn data(numbers: &[f32]) -> Self {
        let mut entry = Self::default();
        let words: &mut [f32; 12] = bytemuck::cast_mut(&mut entry);
        words[..Self::DATA][..numbers.len()].copy_from_slice(numbers);
        entry
    }
    /// The numbers of [`Self::data`].
    pub fn numbers(&self) -> &[f32; Self::DATA] {
        let words: &[f32; 12] = bytemuck::cast_ref(self);
        words.first_chunk().expect("there are more")
    }
}

/// What an [`Instance`] draws.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Draws nothing. Unused room of an element has this kind, which is also all zeros.
    Empty = 0,
    /// A rounded box with an optional border.
    Box = 1,
    /// The shadow of a rounded box. `rect` is the box, not the blurred area.
    Shadow = 2,
    /// Coverage from the glyph texture, in `color`.
    Glyph = 3,
    /// Premultiplied color from the color glyph texture.
    ColorGlyph = 4,
    /// A line in `color`. `shape` has both ends from the left top of `rect`, which is around the
    /// whole line. `border` is the width. A negative width means flat ends instead of round ones.
    Line = 5,
    /// A part of a ring in `color`. `rect` is around the whole circle with half of the width.
    /// `shape` has the angle of the middle and half of the sweep, in radians from the right,
    /// clockwise. Half of the sweep is more than 0 and at most pi. `border` is as for a line.
    Arc = 6,
    /// Lines from point to point. `shape` has the number of points, and 1 if the last point
    /// joins the first. Then `color` fills the shape. `border_color` and `border` are for the
    /// line. Entries of [`Instance::data`] with x and y of each point from the left top of
    /// `rect` follow in the buffer. Positive `shape[2..4]` scale local coordinates into
    /// an optional 8×8 stroke grid after the points. Its 13 data entries hold
    /// five masks each, low and high halves as floats. Bit i selects group i
    /// of four endpoints (eight for paths over 128 points).
    Path = 7,
    /// A line in `color` through samples at equal steps, cut at `rect`. `shape` has the x of the
    /// place 0, the step from one place to the next, the value at the top of `rect`, and the height of 1. `border` is
    /// the width.
    ///
    /// One entry of [`Instance::data`] follows with the length of the ring, the place of the
    /// oldest sample in it, the number of samples, and the place on the line of the oldest one.
    /// Then the entries of the ring follow.
    /// A sample of [`GAP`] or more is missing.
    Series = 8,
    /// A rounded box with a gradient from `color` to `border_color`. It goes down, or to the right
    /// if `border` is positive. A negative value gives a radial gradient. Colors mix in premultiplied linear light.
    /// For one band of a multistop fill, `shape` is `[radius, -1, start, end]`.
    /// Its interval excludes the end unless it is the final band.
    Gradient = 9,
    /// The image of a [`Draw::Image`] in a rounded box. `shape` has the radii. `color` and
    /// `border_color` have the bits of two floats: the share of the width and of the height of the
    /// image that shows, which is its middle.
    Image = 10,
    /// Triangle with the first two positions in `rect` and the third in `shape.xy`.
    /// The first two colors use the usual fields. The third color is stored in
    /// `shape.zw` as two exact 16-bit integers, low half first.
    Triangle = 11,
    /// A triangle sampling the image of a [`Draw::Image`]. Each paint word
    /// stores two normalized 16-bit coordinates with U in the low half.
    TexturedTriangle = 12,
}
/// The smallest value of a [`Kind::Series`] that means that there is no sample.
pub const GAP: f32 = 1e30;

/// A color of your own, or one of the [`theme`](crate::theme) by its name.
///
/// ```
/// # extern crate rxui_core as rxui;
/// use rxui::{Color, theme};
/// const ORANGE: Color = Color::hex(0xff8800);
/// assert_eq!(ORANGE, Color::rgb(255, 136, 0));
/// let pale = ORANGE.with_alpha(0.5);
/// let text = theme::TEXT_MUTED;
/// ```
// The lowest 24 bits are red, green, blue in 8 bits each from the lowest, as sRGB, and then follows
// alpha in 7 bits. With the highest bit set, the 24 bits are an index into [`Frame::colors`], and
// the 7 bits are what is missing of the alpha there. So a name without an alpha has zeros.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Color(pub(crate) u32);
impl Color {
    /// No color. Nothing is drawn.
    pub const NONE: Self = Self(0);
    /// A color with an alpha, each from 0 to 255 as sRGB. The lowest bit of `a` is lost.
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self(r as u32 | (g as u32) << 8 | (b as u32) << 16 | ((a >> 1) as u32) << 24)
    }
    /// An opaque color, each part from 0 to 255 as sRGB.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 255)
    }
    /// The same color with another alpha, from 0 to 1. For a color of the theme, which has an alpha
    /// there, this is a share of that. The result still follows the theme:
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// use rxui::{Theme, theme};
    /// let pale = theme::ACCENT.with_alpha(0.);
    /// assert_eq!(Theme::dark().color(pale)[3], 0.);
    /// ```
    #[must_use]
    pub const fn with_alpha(self, alpha: f32) -> Self {
        let alpha = (alpha.clamp(0., 1.) * 127. + 0.5) as u32;
        match self.0 >> 31 {
            0 => Self(self.0 & 0xff_ffff | alpha << 24),
            _ => Self(self.0 & 0x80ff_ffff | (127 - alpha) << 24),
        }
    }
    /// An opaque color from its sRGB bytes, such as `0xff8800`.
    pub const fn hex(color: u32) -> Self {
        Self::rgba((color >> 16) as u8, (color >> 8) as u8, color as u8, 255)
    }
    /// The straight sRGB color, for a theme.
    pub(crate) fn straight(self, theme: &[[f32; 4]]) -> [f32; 4] {
        if self.0 >> 31 != 0 {
            let index = (self.0 & 0xff_ffff) as usize;
            let [r, g, b, a] = theme.get(index).copied().unwrap_or_default();
            return [r, g, b, a * self.share()];
        }
        let part = |shift: u32, most: u32| (self.0 >> shift & most) as f32 / most as f32;
        [part(0, 255), part(8, 255), part(16, 255), part(24, 127)]
    }
    /// The color of the theme with an index into [`Frame::colors`].
    #[doc(hidden)]
    pub const fn theme(index: u32) -> Self {
        assert!(index < 1 << 24, "a theme cannot have so many colors");
        Self(1 << 31 | index)
    }
    /// Which part of the alpha in the theme a color of it has.
    pub(crate) const fn share(self) -> f32 {
        1. - (self.0 >> 24 & 127) as f32 / 127.
    }
    /// The number of a color of the theme.
    pub(crate) const fn theme_index(self) -> Option<u32> {
        if self.0 >> 31 == 1 {
            Some(self.0 & 0xff_ffff)
        } else {
            None
        }
    }
    /// Straight sRGB of a color that is not one of the theme.
    pub(crate) fn srgb(self) -> [f32; 4] {
        let [r, g, b, a] = self.0.to_le_bytes();
        let [r, g, b] = [r, g, b].map(|v| f32::from(v) / 255.);
        [r, g, b, f32::from(a) / 127.]
    }
}

/// Where a group of instances is: a scroll area, an opacity group or a scaled canvas.
///
/// Scrolling and animation change only this. A position `p` is shown at `offset + p * scale`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Space {
    /// Added after scaling, in logical pixels of the window.
    pub offset: [f32; 2],
    /// Scale of positions and sizes.
    pub scale: f32,
    /// Multiplies the alpha of each instance. Instances that overlap show through each other;
    /// a group that must not do that needs a layer of its own, which RXUI leaves out.
    pub opacity: f32,
    /// Left, top, right and bottom of the visible area, in logical pixels of the window.
    pub clip: [f32; 4],
}

/// New content for a range of instances.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Write {
    /// First instance in the buffer of the backend.
    pub at: u32,
    /// The new content in [`Frame::data`].
    pub data: Range<u32>,
}

/// One entry of the draw list, from back to front.
#[derive(Clone, Debug, PartialEq)]
pub enum Draw {
    /// A range of instances.
    Instances(Range<u32>),
    /// The current picture of a video, scaled into `rect` of a space with its aspect kept.
    Video {
        /// The stream.
        video: VideoId,
        /// Left, top, width and height within the space.
        rect: [f32; 4],
        /// Index of the space.
        space: u32,
    },
    /// Consecutive [`Kind::Image`] or [`Kind::TexturedTriangle`] instances sharing the same pixels.
    Image {
        /// The pixels, also those of smaller copies.
        image: Image,
        /// Nonempty range of instances in drawing order.
        instances: Range<u32>,
        /// The copies that this size needs: one, or two between which it is. 0 is the image itself,
        /// and each next one has half of the size.
        levels: Range<u32>,
    },
}
/// Names a video stream of a backend. An application can use the numbers below 2³¹.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VideoId(pub u32);

/// What [`Ui::video`](crate::Ui::video) can show.
pub trait VideoSource {
    /// The name of the stream in the backend.
    fn video_id(&self) -> VideoId;
}
impl VideoSource for VideoId {
    fn video_id(&self) -> VideoId {
        *self
    }
}
impl<T: VideoSource + ?Sized> VideoSource for std::rc::Rc<T> {
    fn video_id(&self) -> VideoId {
        (**self).video_id()
    }
}

/// Brightness and color planes of one picture, 8 bits, BT.709 in limited range.
#[derive(Clone, Copy, Debug)]
pub struct Nv12<'a> {
    /// Width and height in pixels, both even.
    pub size: [u32; 2],
    /// `width * height` bytes.
    pub luma: &'a [u8],
    /// `width * height / 2` bytes, blue and red difference in turn.
    pub chroma: &'a [u8],
}

/// Which glyph texture an upload is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlyphTexture {
    /// One byte of coverage per texel.
    Mask,
    /// Four bytes of premultiplied sRGB per texel.
    Color,
}
/// A rectangular update to a glyph texture. It can overwrite earlier texels, including
/// transparent ones. Uploads take effect in order for subsequent draws. Backends must
/// preserve the pixels visible to submissions that are still reading the texture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlyphUpload {
    /// The texture.
    pub texture: GlyphTexture,
    /// Left, top, width and height in texels.
    pub rect: [u32; 4],
    /// Rows without padding.
    pub pixels: Vec<u8>,
}

/// Everything a backend needs for one frame.
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a> {
    /// Size of the target in physical pixels.
    pub size: [u32; 2],
    /// Physical pixels per logical pixel.
    pub scale_factor: f32,
    /// Straight sRGB color behind everything.
    pub background: [f32; 4],
    /// Instances that the buffer has to hold. A larger buffer keeps the old content.
    pub instances: u32,
    /// Changed ranges, which do not overlap.
    pub writes: &'a [Write],
    /// Content for `writes`.
    pub data: &'a [Instance],
    /// All spaces.
    pub spaces: &'a [Space],
    /// The spaces that are new or changed, as ranges in order and without overlap. A few others
    /// can be between them. A backend that lacks other spaces can take them from `spaces`.
    pub changed_spaces: &'a [Range<u32>],
    /// The round corners that cut what is in the spaces, one list for each of them. None if the
    /// window has no such corner, which lets a backend use its shorter way.
    pub rounds: Option<&'a Rounds>,
    /// All colors of the theme as straight sRGB, if one changed.
    pub colors: Option<&'a [[f32; 4]]>,
    /// What to draw, from back to front.
    pub draws: &'a [Draw],
}

/// Work of the last frame. It is the same on each computer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Instances written, without those written again for another buffer.
    pub instances: u32,
    /// Bytes sent to the GPU, including those written again.
    pub bytes: u64,
    /// Draw calls.
    pub draws: u32,
}

/// Draws frames into a target, which each backend defines.
///
/// One backend serves all windows of a thread. The windows share its glyph textures and videos,
/// and each has a [`Self::Scene`] of its own. The host does these steps for one window before it
/// starts with the next, because a window can empty the glyph textures for all:
///
/// 1. `Window::frame` writes the scene and draws new glyph images.
/// 2. [`Self::set_glyphs`] gets these images.
/// 3. [`Self::draw`] draws the scene.
pub trait Backend {
    /// The instances and tables of one window. A new one is empty.
    type Scene: Default;
    /// A window image or a texture.
    type Target<'a>;
    /// What went wrong.
    type Error: std::error::Error + 'static;

    /// Whether [`Self::draw`] can start now without waiting for the GPU.
    fn ready(&mut self, scene: &mut Self::Scene) -> bool;
    /// Adds glyph images to the textures. `size` is the side length of each texture. If it
    /// differs from the last call, `glyphs` has the whole content again.
    ///
    /// After an error, the images count as lost, and the next call has to contain all of them.
    fn set_glyphs(&mut self, size: u32, glyphs: &[GlyphUpload]) -> Result<(), Self::Error>;
    /// Applies the changes and draws. After an error, the changes count as lost, and the next
    /// frame of this scene has to contain everything.
    ///
    /// An error can come from an earlier frame, also from one of another scene.
    fn draw(
        &mut self,
        scene: &mut Self::Scene,
        frame: &Frame<'_>,
        target: Self::Target<'_>,
    ) -> Result<Counts, Self::Error>;
    /// Replaces the picture of a video. The next [`Self::draw`] shows it.
    fn set_video(&mut self, video: VideoId, picture: &Nv12<'_>) -> Result<(), Self::Error>;
    /// Forgets the picture of a video, because its stream has ended in all windows. Frames that
    /// still run keep what they read. The same name can come back with [`Self::set_video`].
    ///
    /// A backend without this method keeps the last picture of each stream.
    fn remove_video(&mut self, video: VideoId) {
        let _ = video;
    }
}

const _: () = {
    assert!(size_of::<Instance>() == 48);
    assert!(size_of::<Space>() == 32);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unused_room_is_all_zeros() {
        assert_eq!(
            Instance::default().space_kind,
            Instance::pack(0, Kind::Empty)
        );
    }
    #[test]
    fn colors_and_theme_entries_differ() {
        assert_eq!(Color::rgba(1, 2, 3, 255).0 >> 31, 0);
        assert_eq!(Color::theme(7).0, 0x8000_0007);
        let half = Color::theme(7).with_alpha(0.5);
        assert_eq!((half.theme_index(), half.0 >> 24), (Some(7), 0x80 | 63));
        assert_eq!(half.with_alpha(1.), Color::theme(7));
    }
}
