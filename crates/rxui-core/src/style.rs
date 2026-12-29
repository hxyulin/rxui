//! How elements look and how they take part in layout. Equal styles are stored once.
use crate::{
    icon,
    scene::Color,
    text::{FontFamily, FontStyle},
    theme,
};
use std::{
    collections::HashMap,
    fmt,
    hash::{BuildHasherDefault, Hasher},
};

/// Where children are across the direction of a row or column, or one child in its place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum Align {
    /// At the left or top.
    #[default]
    Start,
    /// In the middle.
    Center,
    /// At the right or bottom.
    End,
}
impl Align {
    /// The number in a style, where zero means that nothing was chosen.
    pub(crate) const fn code(self) -> u32 {
        self as u32 + 1
    }
    /// The part of the free room that is before the child.
    pub(crate) const fn share(code: u32) -> f32 {
        match code {
            2 => 0.5,
            3 => 1.,
            _ => 0.,
        }
    }
}
/// How a row or column uses room that its children leave.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
#[non_exhaustive]
pub enum Justify {
    /// After the last child.
    #[default]
    Start,
    /// Before and after the children.
    Center,
    /// Before the first child.
    End,
    /// Between the children.
    SpaceBetween,
}

/// A length in logical pixels, or the name of one, such as
/// [`theme::ROW_HEIGHT`](crate::theme::ROW_HEIGHT). Each `f32` can become one.
///
/// A name cannot be used for calculations. [`Theme::size`](crate::Theme::size) gives its number.
///
/// It is stored as a number. A name is a NaN with a mark in its bits. What an application gives goes
/// through `clean`, so it is never a name.
#[derive(Clone, Copy)]
pub struct Size(pub(crate) f32);
/// The high bits of a name. The highest one is set, so a color that is not a name never has them.
const NAME: u32 = 0xffd5_5300;
impl Size {
    /// A length in logical pixels, for a constant. Elsewhere, a plain number is enough.
    pub const fn new(size: f32) -> Self {
        Self(clean(size))
    }
    pub(crate) const fn name(number: u32) -> Self {
        assert!(number < 256, "a name has 8 bits");
        Self(f32::from_bits(NAME | number))
    }
    pub(crate) const fn number(self) -> Option<u32> {
        named(self.0.to_bits())
    }
    pub(crate) fn resolve(self, sizes: &[f32]) -> f32 {
        self.number().map_or(self.0, |at| sizes[at as usize])
    }
}
/// A number of the application for a style. Each NaN becomes the usual one, because others could be
/// a name. Zero divided by zero gives the usual one, but data from outside can have any.
pub(crate) const fn clean(number: f32) -> f32 {
    if number.is_nan() { f32::NAN } else { number }
}
/// The number of the size that a word of a style names.
const fn named(word: u32) -> Option<u32> {
    if word & 0xffff_ff00 == NAME {
        Some(word & 0xff)
    } else {
        None
    }
}
impl From<f32> for Size {
    fn from(size: f32) -> Self {
        Self(clean(size))
    }
}
/// Two names are equal if they are the same name.
impl PartialEq for Size {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits() || self.0 == other.0
    }
}
impl fmt::Debug for Size {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.number().and_then(|at| theme::SIZES.get(at as usize)) {
            Some((name, _)) => f.write_str(name),
            None => self.0.fmt(f),
        }
    }
}

/// The shadow of a box or of a text.
///
/// ```
/// # extern crate rxui_core as rxui;
/// use rxui::{Color, Shadow};
/// const LIFTED: Shadow = Shadow::new(Color::rgba(0, 0, 0, 120)).offset([0., 3.]).blur(8.);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub(crate) color: Color,
    pub(crate) offset: [Size; 2],
    pub(crate) blur: Size,
    pub(crate) spread: Size,
}
impl Shadow {
    /// A sharp shadow directly below. Without an offset, a blur or a spread, nothing of it shows.
    pub const fn new(color: Color) -> Self {
        const ZERO: Size = Size(0.);
        Self {
            color,
            offset: [ZERO; 2],
            blur: ZERO,
            spread: ZERO,
        }
    }
    /// Moves it to the right and down.
    pub const fn offset(self, [x, y]: [f32; 2]) -> Self {
        Self {
            offset: [Size::new(x), Size::new(y)],
            ..self
        }
    }
    /// The width of the soft edge, half inside and half outside, as in CSS.
    pub const fn blur(self, blur: f32) -> Self {
        Self {
            blur: Size::new(blur),
            ..self
        }
    }
    /// Makes it larger on all sides.
    pub const fn spread(self, spread: f32) -> Self {
        Self {
            spread: Size::new(spread),
            ..self
        }
    }
}

/// Two colors that change into each other, for [`background`](crate::Element::background).
///
/// ```
/// # extern crate rxui_core as rxui;
/// use rxui::{Gradient, theme};
/// const PANEL: Gradient = Gradient::down(theme::RAISED, theme::SURFACE);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gradient {
    pub(crate) colors: [Color; 2],
    /// A flag in [`Look::changes`].
    pub(crate) direction: u32,
}
impl Gradient {
    /// From the center to the ellipse touching all four sides. Beyond it the
    /// end color stays constant. A square gives a circular gradient.
    pub const fn radial(center: Color, edge: Color) -> Self {
        Self {
            colors: [center, edge],
            direction: Look::RADIAL,
        }
    }
    pub(crate) fn code(direction: u32) -> f32 {
        match direction {
            Look::RIGHT => 1.,
            Look::RADIAL => -1.,
            _ => 0.,
        }
    }

    /// From the top to the bottom.
    pub const fn down(top: Color, bottom: Color) -> Self {
        Self {
            colors: [top, bottom],
            direction: Look::DOWN,
        }
    }
    /// From the left to the right.
    pub const fn right(left: Color, right: Color) -> Self {
        Self {
            colors: [left, right],
            direction: Look::RIGHT,
        }
    }
}

/// Where a text that is too long is cut. See [`ellipsis`](crate::Element::ellipsis).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum Ellipsis {
    /// The end is missing.
    #[default]
    End,
    /// The start is missing, which suits a path whose last part matters most.
    Start,
    /// The middle is missing, which suits a name with an ending that matters.
    Middle,
}

/// What a text is, which sets its size and weight. See
/// [`text_role`](crate::Element::text_role).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextRole {
    /// Small text beside something.
    Caption,
    /// Usual text.
    #[default]
    Body,
    /// The smallest heading.
    Subheading,
    /// The heading of a section.
    Heading,
    /// The title of a page or a dialog.
    Title,
}
impl TextRole {
    pub(crate) fn size(self) -> Size {
        match self {
            Self::Caption => theme::CAPTION,
            Self::Body => theme::BODY,
            Self::Subheading => theme::SUBHEADING,
            Self::Heading => theme::HEADING,
            Self::Title => theme::TITLE,
        }
    }
    pub(crate) fn is_heading(self) -> bool {
        matches!(self, Self::Subheading | Self::Heading | Self::Title)
    }
}

/// The size of an element along one axis.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Length {
    pub kind: u32,
    /// For [`Self::FIT`], the least size, which any other size replaces.
    pub value: f32,
}
impl Length {
    pub const FIT: u32 = 0;
    pub const FIXED: u32 = 1;
    pub const FILL: u32 = 2;
    pub const SHRINK: u32 = 3;
    pub const FRACTION: u32 = 4;
    pub const fn new(kind: u32, value: f32) -> Self {
        Self { kind, value }
    }
    /// The size if the content does not matter. A size that needs a limit is like
    /// [`Self::FIT`] where there is none.
    pub fn exact(self, limit: f32) -> Option<f32> {
        match self.kind {
            Self::FIXED => Some(self.value),
            Self::FILL if limit.is_finite() => Some(limit),
            Self::FRACTION if limit.is_finite() => Some(limit * self.value),
            _ => None,
        }
    }
}

/// What layout reads. All fields are plain numbers, so that styles compare as bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct LayoutStyle {
    pub size: [Length; 2],
    pub min: [f32; 2],
    pub max: [f32; 2],
    /// Left, top, right, bottom.
    pub padding: [f32; 4],
    /// Left, top, right, bottom.
    pub margin: [f32; 4],
    /// Added to the place in a stack.
    pub offset: [f32; 2],
    pub gap: f32,
    /// [`Align::code`] of the children across the direction, or of the text, or zero.
    pub align: u32,
    pub justify: u32,
    /// [`Align::code`] of this element in each axis, or zero.
    pub align_self: [u32; 2],
    /// Row height of a virtual list, or the room between the lines of a wrap container.
    pub row_height: f32,
    /// Columns in a grid. Zero lets a wrap choose line breaks.
    pub columns: u32,
    /// Size of the canvas of `ui.scaled`.
    pub canvas: [f32; 2],
    pub font_size: f32,
    /// A factor of the font size.
    pub line_height: f32,
    pub weight: u32,
    /// The [`FontFamily`], with [`Self::ITALIC`] and other flags.
    pub font: u32,
    /// Numbers of the icons before and after a text, or zero.
    pub icons: [u32; 2],
    pub icon_size: f32,
}
/// What only painting reads.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Look {
    pub background: Color,
    pub color: Color,
    pub border_color: Color,
    pub hover_background: Color,
    pub pressed_background: Color,
    pub shadow_color: Color,
    /// Color of the border with the keyboard focus.
    pub focus_border: Color,
    /// Left, top, right, bottom.
    pub borders: [f32; 4],
    /// From the top left, clockwise.
    pub radii: [f32; 4],
    /// Blur of the shadow, as in CSS.
    pub shadow: f32,
    pub shadow_offset: [f32; 2],
    pub shadow_spread: f32,
    /// The second color of a gradient.
    pub background_end: Color,
    pub opacity: f32,
    pub translate: [f32; 2],
    /// The element has a space of its own, so that opacity and translation change only that.
    pub grouped: u32,
    /// Content outside of the element is cut.
    pub clip: u32,
    /// Whether it can have the keyboard focus: 0 if its kind can, 1 for yes and 2 for no. With
    /// [`Self::DEFAULT_BUTTON`], if it is the one of its dialog, and other flags.
    pub focusable: u32,
    /// The element and its content get no input.
    pub disabled: u32,
    /// The stream of a video, or how an image fits.
    pub video: u32,
    /// The fill color or the border follows something, so a box keeps its place while it is
    /// invisible. With other flags.
    pub changes: u32,
}
impl Look {
    /// A flag in [`Self::changes`]: the background becomes [`Self::background_end`] at the bottom.
    pub const DOWN: u32 = 2;
    /// Another flag there: at the right.
    pub const RIGHT: u32 = 4;
    /// Both direction bits encode a radial fill.
    pub const RADIAL: u32 = Self::RIGHT | Self::DOWN;
    /// Another flag there: the shadow is that of the text.
    pub const TEXT_SHADOW: u32 = 8;
    /// Another flag there: the borders differ.
    pub const SIDES: u32 = 16;
    /// Another flag there, which only [`Styles`] sets: a text with this style draws letters and nothing
    /// else, unless it has the focus, moves its colors or has several styles.
    pub const BARE: u32 = 32;
    /// The application chose a text color, even if it chose the theme default.
    pub const TEXT_COLOR: u32 = 64;
    pub fn has_text_color(&self) -> bool {
        self.changes & Self::TEXT_COLOR != 0
    }
    /// Sets the border of one side. Others stay, unless all had the same one before.
    pub fn border_side(&mut self, side: usize, width: Size) {
        if self.changes & Self::SIDES == 0 {
            self.borders = [0.; 4];
            self.changes |= Self::SIDES;
        }
        self.borders[side] = width.0;
    }
    /// Whether a border on one side touches a round corner, which it does not follow.
    #[cfg(debug_assertions)]
    pub fn cuts_corner(&self) -> bool {
        self.changes & Self::SIDES != 0
            && (0..4).any(|side| {
                self.borders[side] != 0. && Self::ends(side).iter().any(|c| self.radii[*c] != 0.)
            })
    }
    /// The corners at the ends of a side.
    pub const fn ends(side: usize) -> [usize; 2] {
        [[0, 3], [0, 1], [1, 2], [3, 2]][side]
    }
    pub fn set_shadow(&mut self, shadow: Shadow) {
        self.shadow_color = shadow.color;
        self.shadow_offset = shadow.offset.map(|o| o.0);
        (self.shadow, self.shadow_spread) = (shadow.blur.0, shadow.spread.0);
    }
    /// A flag in [`Self::focusable`], because each field makes every style longer.
    pub const DEFAULT_BUTTON: u32 = 4;
    /// Another flag there: Enter and Space click it, and it ends clicks.
    pub const PRESSABLE: u32 = 8;
    /// Another flag there: the pointer goes through the element and its content.
    pub const NO_POINTER: u32 = 16;
    /// Another flag there: the element and its content get no input, but look as always.
    pub const INERT: u32 = 32;
    /// Where the number of a cursor starts there, with zero for none.
    pub const CURSOR: u32 = 8;
    /// The bits of the cursor.
    pub const CURSORS: u32 = 0xff << Self::CURSOR;
    /// Tab does not stop at the element, although it can have the focus.
    pub const NO_TAB: u32 = 1 << 16;
    /// Pointer targets come from the uppermost canvas layer with a hit.
    pub const CANVAS_LAYERS: u32 = 1 << 17;
    /// Arrow keys move between the buttons in this row or column.
    pub const ROVING: u32 = 1 << 18;
    /// A press on it leaves the focus where it is.
    pub const KEEPS_FOCUS: u32 = 64;
    /// The user can select the texts inside.
    pub const SELECTABLE: u32 = 128;
    /// The numbers in [`Self::focusable`] that are not a flag.
    pub const TAKES_FOCUS: u32 = 3;
    /// Whether the element and its content get no input.
    pub fn blocks_input(&self) -> bool {
        self.disabled != 0 || self.focusable & Self::INERT != 0
    }
    /// What is disabled is paler.
    pub fn shown_opacity(&self, theme: &theme::Theme) -> f32 {
        let part = if self.disabled != 0 {
            theme.disabled_opacity()
        } else {
            1.
        };
        self.opacity.clamp(0., 1.) * part
    }
}
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Style {
    pub layout: LayoutStyle,
    pub look: Look,
}
impl PartialEq for Style {
    /// The bytes decide, because the name of a size is a NaN, which is not equal to itself.
    fn eq(&self, other: &Self) -> bool {
        bytemuck::bytes_of(self) == bytemuck::bytes_of(other)
    }
}
impl Style {
    pub const DEFAULT: Self = Self {
        layout: LayoutStyle {
            size: [Length::new(Length::FIT, 0.); 2],
            min: [0.; 2],
            max: [f32::INFINITY; 2],
            padding: [0.; 4],
            margin: [0.; 4],
            offset: [0.; 2],
            gap: 0.,
            align: 0,
            justify: 0,
            align_self: [0; 2],
            row_height: 0.,
            columns: 0,
            canvas: [0.; 2],
            font_size: theme::BODY.0,
            line_height: 1.4,
            weight: 400,
            font: 0,
            icons: [0; 2],
            icon_size: theme::ICON_SIZE.0,
        },
        look: Look {
            background: Color::NONE,
            color: theme::TEXT,
            border_color: Color::NONE,
            hover_background: Color::NONE,
            pressed_background: Color::NONE,
            shadow_color: Color::NONE,
            focus_border: theme::FOCUS,
            borders: [0.; 4],
            radii: [0.; 4],
            shadow: 0.,
            shadow_offset: [0.; 2],
            shadow_spread: 0.,
            background_end: Color::NONE,
            opacity: 1.,
            translate: [0.; 2],
            grouped: 0,
            clip: 0,
            focusable: 0,
            disabled: 0,
            video: 0,
            changes: 0,
        },
    };
}
impl LayoutStyle {
    /// A flag in [`Self::font`].
    pub const ITALIC: u32 = 1 << 16;
    /// Another flag there.
    pub const TABULAR: u32 = 1 << 17;
    /// Another flag there: a text breaks lines.
    pub const WRAP: u32 = 1 << 18;
    /// Where the number of an [`Ellipsis`] starts there.
    pub const ELLIPSIS: u32 = 19;
    /// Where the largest number of lines starts there, with zero for none.
    pub const LINES: u32 = 21;
    pub const MOST_LINES: u32 = u32::MAX >> Self::LINES;
    pub fn wraps(&self) -> bool {
        self.font & Self::WRAP != 0
    }
    /// How a text without enough room is cut, unless it is one line with an ellipsis at its end or
    /// shows all lines.
    #[inline]
    pub fn cut(&self) -> Option<(u32, Ellipsis)> {
        if self.font >> Self::ELLIPSIS == 0 {
            return None;
        }
        let lines = self.font >> Self::LINES;
        if self.wraps() && lines == 0 {
            return None;
        }
        let place = match self.font >> Self::ELLIPSIS & 3 {
            0 => Ellipsis::End,
            1 => Ellipsis::Start,
            _ => Ellipsis::Middle,
        };
        Some((lines.max(1), place))
    }
    /// Room for the icons at the left and right of a text, with the gap to it.
    /// In [`Self::align`] of a row: the texts of the children stand on one line.
    pub const BASELINE: u32 = 4;
    pub fn icon_room(&self, has_text: bool) -> [f32; 2] {
        let gap = |is_beside: bool| if is_beside { icon::GAP } else { 0. };
        let [before, after] = self.icons.map(|i| i != 0);
        [
            if before {
                self.icon_size + gap(has_text || after)
            } else {
                0.
            },
            if after {
                self.icon_size + gap(has_text)
            } else {
                0.
            },
        ]
    }
    /// Keep the caret and its clip clear of icons even when the field is empty.
    pub fn input_padding(&self) -> [f32; 4] {
        let [left, top, right, bottom] = self.padding;
        let [before, after] = self.icon_room(true);
        [left + before, top, right + after, bottom]
    }
    pub fn text(&self) -> FontStyle {
        FontStyle {
            size: self.font_size,
            line_height: self.line(),
            weight: self.weight as u16,
            family: FontFamily(self.font as u16),
            italic: self.font & Self::ITALIC != 0,
            tabular: self.font & Self::TABULAR != 0,
        }
    }
    /// Distance between lines in logical pixels. It is a whole number, unless the text is tiny, as
    /// on a canvas with units of its own.
    pub fn line(&self) -> f32 {
        let height = self.font_size * self.line_height;
        if height >= 4. { height.round() } else { height }
    }
    pub fn clamp(&self, axis: usize, size: f32) -> f32 {
        size.min(self.max[axis]).max(self.min[axis]).max(0.)
    }
}

/// Fast and only for trusted styles.
fn hash(style: &Style) -> u64 {
    // Words of a fixed size are much faster than chunks whose last one can be shorter.
    let (words, rest) = bytemuck::bytes_of(style).as_chunks::<8>();
    let (rest, none) = rest.as_chunks::<4>();
    debug_assert!(none.is_empty(), "a style has only fields of four bytes");
    let rest = rest.iter().map(|w| u64::from(u32::from_le_bytes(*w)));
    let words = words.iter().map(|w| u64::from_le_bytes(*w)).chain(rest);
    let hash = words.fold(0u64, |hash, word| {
        (hash.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95)
    });
    hash ^ hash >> 32
}
/// Takes a number that is a hash already.
#[derive(Default)]
struct IsHash(u64);
impl Hasher for IsHash {
    fn write(&mut self, _: &[u8]) {
        unreachable!("the keys are `u64`");
    }
    fn write_u64(&mut self, hash: u64) {
        self.0 = hash;
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

/// All styles in use, each once. Two styles with the same hash are the exception: the second one
/// is not in the index, so an equal one gets another place.
///
/// A style is here twice: as the application wrote it, with names of sizes, and with the numbers of
/// the current theme. Layout and painting read the second one. Code that changes a style has to
/// start with [`Self::named`], so that names stay.
#[derive(Default)]
pub(crate) struct Styles {
    list: Vec<Style>,
    named: Vec<Style>,
    uses: Vec<u32>,
    hashes: Vec<u64>,
    free: Vec<u32>,
    /// What [`Self::add`] returned last.
    last: u32,
    /// The place for a hash.
    index: HashMap<u64, u32, BuildHasherDefault<IsHash>>,
    /// The version of the sizes in `list`, see [`theme::sizes`].
    version: u32,
}
impl Styles {
    /// Returns the index of a style and counts one more use.
    pub fn add(&mut self, style: &Style) -> u32 {
        // Neighbours often look the same, and comparing is faster than hashing.
        if self.uses.get(self.last as usize).is_some_and(|n| *n > 0)
            && self.named(self.last) == style
        {
            self.uses[self.last as usize] += 1;
            return self.last;
        }
        let hash = hash(style);
        let known = self.index.get(&hash).copied();
        if let Some(at) = known
            && self.named(at) == style
        {
            self.uses[at as usize] += 1;
            self.last = at;
            return at;
        }
        self.insert(style, hash, known.is_none())
    }
    #[inline(never)]
    fn insert(&mut self, style: &Style, hash: u64, is_first: bool) -> u32 {
        let resolved = theme::sizes(|sizes, version| {
            if self.list.is_empty() {
                self.version = version;
            }
            resolve(style, sizes)
        });
        let at = match self.free.pop() {
            Some(at) => {
                let i = at as usize;
                (self.list[i], self.named[i], self.uses[i]) = (resolved, *style, 1);
                self.hashes[i] = hash;
                at
            }
            None => {
                self.list.push(resolved);
                self.named.push(*style);
                self.uses.push(1);
                self.hashes.push(hash);
                self.list.len() as u32 - 1
            }
        };
        if is_first {
            self.index.insert(hash, at);
        }
        self.last = at;
        at
    }
    /// Puts the current sizes into all styles. Returns their version.
    pub fn update_sizes(&mut self) -> u32 {
        theme::sizes(|sizes, version| {
            if self.version != version {
                self.version = version;
                for (style, named) in self.list.iter_mut().zip(&self.named) {
                    *style = resolve(named, sizes);
                }
            }
        });
        self.version
    }
    pub fn retain(&mut self, at: u32, uses: u32) {
        self.uses[at as usize] += uses;
    }
    pub fn release(&mut self, at: u32) {
        let uses = &mut self.uses[at as usize];
        *uses -= 1;
        if *uses == 0 {
            let hash = self.hashes[at as usize];
            if self.index.get(&hash) == Some(&at) {
                self.index.remove(&hash);
            }
            self.free.push(at);
        }
    }
    /// A style with the current sizes.
    pub fn get(&self, at: u32) -> &Style {
        &self.list[at as usize]
    }
    /// A style as the application wrote it.
    pub fn named(&self, at: u32) -> &Style {
        &self.named[at as usize]
    }
    #[cfg(test)]
    pub fn places(&self) -> usize {
        self.list.len()
    }
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.list.len() - self.free.len()
    }
}
/// Replaces the names of sizes. All fields are words, and only sizes can look like a name.
pub(crate) fn resolve(style: &Style, sizes: &[f32]) -> Style {
    let mut style = *style;
    let words: &mut [u32; size_of::<Style>() / 4] = bytemuck::cast_mut(&mut style);
    for word in words {
        if let Some(at) = named(*word) {
            *word = sizes[at as usize].to_bits();
        }
    }
    let look = &mut style.look;
    let colors = [
        look.background,
        look.hover_background,
        look.pressed_background,
        look.shadow_color,
    ];
    if colors == [Color::NONE; 4]
        && look.borders[0] <= 0.
        && look.changes & !Look::TEXT_COLOR == 0
        && look.focusable & Look::TAKES_FOCUS != 1
        && style.layout.icons == [0; 2]
        && style.layout.font >> LayoutStyle::ELLIPSIS == 0
    {
        look.changes |= Look::BARE;
    }
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_sizes_are_no_colors_and_no_results() {
        for (n, (_, size)) in theme::SIZES.iter().enumerate() {
            let word = size.0.to_bits();
            assert_eq!(size.number(), Some(n as u32));
            // It would be an invisible color of a theme with four million colors.
            assert!(Color(word).theme_index().unwrap() >= 1 << 22);
        }
        let zero = std::hint::black_box(0f32);
        for nan in [
            f32::NAN,
            -f32::NAN,
            zero / zero,
            -(zero / zero),
            f32::INFINITY * zero,
        ] {
            assert_eq!(Size(nan).number(), None);
        }
        assert_eq!(Size(3.), 3f32.into());
        assert_ne!(theme::BODY, theme::TITLE);
        assert_eq!(format!("{:?} {:?}", theme::BODY, Size(2.)), "BODY 2.0");
    }
    #[test]
    fn styles_with_the_same_hash_stay_apart() {
        let mut styles = Styles::default();
        let a = styles.add(&Style::DEFAULT);
        let mut other = Style::DEFAULT;
        other.look.opacity = 0.5;
        // As if both had the same hash.
        styles.index.insert(hash(&other), a);
        let b = styles.add(&other);
        assert_ne!(a, b);
        assert_eq!(styles.named(b).look.opacity, 0.5);
        styles.release(b);
        assert_eq!(styles.index.get(&hash(&other)), Some(&a));
        assert_eq!(styles.len(), 1);
    }
}
