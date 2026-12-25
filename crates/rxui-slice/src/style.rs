//! How elements look and how they take part in layout. Equal styles are stored once.
use crate::{scene::Paint, text::TextStyle};
use std::{
    collections::HashMap,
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

/// The size of an element along one axis.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Length {
    pub kind: u32,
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
    /// Row height of a virtual list.
    pub row_height: f32,
    /// Size of the canvas of `ui.fit`.
    pub canvas: [f32; 2],
    pub font_size: f32,
    /// A factor of the font size.
    pub line_height: f32,
    pub weight: u32,
    pub tabular: u32,
    pub wrap: u32,
}
/// What only painting reads.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Look {
    pub background: Paint,
    pub color: Paint,
    pub border_color: Paint,
    pub hover_background: Paint,
    pub pressed_background: Paint,
    pub shadow_color: Paint,
    /// Color of the border with the keyboard focus.
    pub focus_border: Paint,
    pub border: f32,
    pub radius: f32,
    /// Standard deviation of the shadow.
    pub shadow: f32,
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
    /// The stream of a video.
    pub video: u32,
    /// The fill color or the border follows something, so a box keeps its place while it is
    /// invisible.
    pub changes: u32,
}
impl Look {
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
    pub fn shown_opacity(&self) -> f32 {
        let part = if self.disabled != 0 { 0.4 } else { 1. };
        self.opacity.clamp(0., 1.) * part
    }
}
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Style {
    pub layout: LayoutStyle,
    pub look: Look,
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
            canvas: [0.; 2],
            font_size: 14.,
            line_height: 10. / 7.,
            weight: 400,
            tabular: 0,
            wrap: 0,
        },
        look: Look {
            background: Paint::NONE,
            color: Paint::rgba(255, 255, 255, 255),
            border_color: Paint::NONE,
            hover_background: Paint::NONE,
            pressed_background: Paint::NONE,
            shadow_color: Paint::NONE,
            focus_border: Paint::rgba(90, 150, 255, 255),
            border: 0.,
            radius: 0.,
            shadow: 0.,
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
    pub fn text(&self) -> TextStyle {
        TextStyle {
            size: self.font_size,
            line_height: self.line(),
            weight: self.weight as u16,
            tabular: self.tabular != 0,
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

/// The bytes decide, so NaN is equal to itself.
fn is_same(a: &Style, b: &Style) -> bool {
    bytemuck::bytes_of(a) == bytemuck::bytes_of(b)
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
#[derive(Default)]
pub(crate) struct Styles {
    list: Vec<Style>,
    uses: Vec<u32>,
    hashes: Vec<u64>,
    free: Vec<u32>,
    /// What [`Self::add`] returned last.
    last: u32,
    /// The place for a hash.
    index: HashMap<u64, u32, BuildHasherDefault<IsHash>>,
}
impl Styles {
    /// Returns the index of a style and counts one more use.
    pub fn add(&mut self, style: &Style) -> u32 {
        // Neighbours often look the same, and comparing is faster than hashing.
        if self.uses.get(self.last as usize).is_some_and(|n| *n > 0)
            && is_same(self.get(self.last), style)
        {
            self.uses[self.last as usize] += 1;
            return self.last;
        }
        let hash = hash(style);
        let known = self.index.get(&hash).copied();
        if let Some(at) = known
            && is_same(self.get(at), style)
        {
            self.uses[at as usize] += 1;
            self.last = at;
            return at;
        }
        let at = match self.free.pop() {
            Some(at) => {
                self.list[at as usize] = *style;
                self.uses[at as usize] = 1;
                self.hashes[at as usize] = hash;
                at
            }
            None => {
                self.list.push(*style);
                self.uses.push(1);
                self.hashes.push(hash);
                self.list.len() as u32 - 1
            }
        };
        if known.is_none() {
            self.index.insert(hash, at);
        }
        self.last = at;
        at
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
    pub fn get(&self, at: u32) -> &Style {
        &self.list[at as usize]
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
