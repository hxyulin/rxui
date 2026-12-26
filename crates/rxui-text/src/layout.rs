// SPDX-License-Identifier: MIT OR Apache-2.0
// From cosmic-text 0.19.0, src/layout.rs. Copyright (c) 2022 System76. Changed; see CHANGES.md.

//! Lines of glyphs, and how to make them.

/// A laid out glyph
#[derive(Clone, Debug)]
pub struct LayoutGlyph {
    /// Start index of cluster in original line
    pub start: usize,
    /// End index of cluster in original line
    pub end: usize,
    /// Font size of the glyph
    pub font_size: f32,
    /// Font weight of the glyph
    pub font_weight: fontdb::Weight,
    /// Font id of the glyph
    pub font_id: fontdb::ID,
    /// Number of the glyph in the font
    pub glyph_id: u16,
    /// X offset of hitbox
    pub x: f32,
    /// Y offset of hitbox
    pub y: f32,
    /// Width of hitbox
    pub w: f32,
    /// Unicode `BiDi` embedding level, character is left-to-right if `level` is divisible by 2
    pub level: unicode_bidi::Level,
    /// X offset of what is drawn, in EM
    pub x_offset: f32,
    /// Y offset of what is drawn, in EM. Up is positive.
    pub y_offset: f32,
    /// Metadata from `Attrs`
    pub metadata: usize,
    /// Whether it has to be slanted by 14 degrees, because the font has no italic face
    pub fake_italic: bool,
}

/// A line of laid out glyphs
#[derive(Clone, Debug)]
pub struct LayoutLine {
    /// Width of the line
    pub w: f32,
    /// Maximum ascent of the glyphs in line
    pub max_ascent: f32,
    /// Maximum descent of the glyphs in line
    pub max_descent: f32,
    /// Glyphs in line
    pub glyphs: Vec<LayoutGlyph>,
}

/// Wrapping mode
#[derive(Debug, Eq, PartialEq, Clone, Copy)]
pub enum Wrap {
    /// No wrapping
    None,
    /// Wraps at the word level
    Word,
}

/// What a text shows that does not fit. The number is that of its lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Ellipsize {
    /// No Ellipsizing
    #[default]
    None,
    /// Ellipsizes the start of the last line
    Start(usize),
    /// Ellipsizes the middle of the last line
    Middle(usize),
    /// Ellipsizes the end of the last line
    End(usize),
}
