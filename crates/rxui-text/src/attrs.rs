// SPDX-License-Identifier: MIT OR Apache-2.0
// From cosmic-text 0.19.0, src/attrs.rs. Copyright (c) 2022 System76. Changed; see CHANGES.md.

//! What decides the font of a text, for all of it and for parts.
use crate::Instance;
use std::ops::Range;
use std::sync::Arc;

pub use fontdb::{Family, Stretch, Style, Weight};

/// An owned version of [`Family`]
#[derive(Clone, Debug, Eq, PartialEq)]
#[allow(missing_docs, reason = "see `Family`")]
pub enum FamilyOwned {
    Name(Arc<str>),
    Serif,
    SansSerif,
    Cursive,
    Fantasy,
    Monospace,
}

impl FamilyOwned {
    /// Copies the name.
    pub fn new(family: Family<'_>) -> Self {
        match family {
            Family::Name(name) => Self::Name(name.into()),
            Family::Serif => Self::Serif,
            Family::SansSerif => Self::SansSerif,
            Family::Cursive => Self::Cursive,
            Family::Fantasy => Self::Fantasy,
            Family::Monospace => Self::Monospace,
        }
    }

    /// The family that [`fontdb`] searches for.
    pub fn as_family(&self) -> Family<'_> {
        match self {
            Self::Name(name) => Family::Name(name),
            Self::Serif => Family::Serif,
            Self::SansSerif => Family::SansSerif,
            Self::Cursive => Family::Cursive,
            Self::Fantasy => Family::Fantasy,
            Self::Monospace => Family::Monospace,
        }
    }
}

/// A 4-byte `OpenType` feature tag identifier
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct FeatureTag([u8; 4]);

impl FeatureTag {
    /// Makes a tag, such as `tnum`.
    pub const fn new(tag: &[u8; 4]) -> Self {
        Self(*tag)
    }

    /// The four letters.
    pub const fn as_bytes(&self) -> &[u8; 4] {
        &self.0
    }
}

/// An `OpenType` feature and its value. 0 turns it off.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[allow(missing_docs)]
pub struct Feature {
    pub tag: FeatureTag,
    pub value: u32,
}

/// The `OpenType` features that differ from those of the font.
#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct FontFeatures {
    /// In the order of the calls.
    pub features: Vec<Feature>,
}

impl FontFeatures {
    /// The features that are on by default.
    pub const fn new() -> Self {
        Self {
            features: Vec::new(),
        }
    }

    /// Sets a feature.
    pub fn set(&mut self, tag: FeatureTag, value: u32) -> &mut Self {
        self.features.push(Feature { tag, value });
        self
    }
}

/// Text attributes
#[derive(Clone, Debug, Eq, PartialEq)]
#[allow(missing_docs, reason = "the setters say it")]
pub struct Attrs<'a> {
    pub family: Family<'a>,
    pub stretch: Stretch,
    pub style: Style,
    pub weight: Weight,
    pub optical_size: u16,
    pub(crate) scale_bits: u32,
    pub metadata: usize,
    pub font_features: FontFeatures,
}

impl Default for Attrs<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> Attrs<'a> {
    /// Create a new set of attributes with sane defaults
    ///
    /// This defaults to a regular Sans-Serif font.
    pub const fn new() -> Self {
        Self {
            family: Family::SansSerif,
            stretch: Stretch::Normal,
            style: Style::Normal,
            weight: Weight::NORMAL,
            optical_size: 0,
            scale_bits: 1f32.to_bits(),
            metadata: 0,
            font_features: FontFeatures::new(),
        }
    }

    /// Set [Family]
    pub const fn family(mut self, family: Family<'a>) -> Self {
        self.family = family;
        self
    }

    /// Set [Style]
    pub const fn style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }

    /// Set [Weight]
    pub const fn weight(mut self, weight: Weight) -> Self {
        self.weight = weight;
        self
    }

    /// Set the size in quarters of a point, for fonts that look different in each size
    pub const fn optical_size(mut self, size: u16) -> Self {
        self.optical_size = size;
        self
    }

    /// Scale this run relative to the size passed to layout.
    /// Invalid or nonpositive values leave the scale unchanged.
    pub fn font_scale(mut self, scale: f32) -> Self {
        if scale.is_finite() && scale > 0. {
            self.scale_bits = scale.to_bits();
        }
        self
    }

    /// Set metadata, a number that the glyphs get
    pub const fn metadata(mut self, metadata: usize) -> Self {
        self.metadata = metadata;
        self
    }

    /// Set [`FontFeatures`]
    pub fn font_features(mut self, font_features: FontFeatures) -> Self {
        self.font_features = font_features;
        self
    }
}

/// An owned version of [`Attrs`]
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AttrsOwned {
    pub family_owned: FamilyOwned,
    pub stretch: Stretch,
    pub style: Style,
    pub weight: Weight,
    pub optical_size: u16,
    pub(crate) scale_bits: u32,
    pub metadata: usize,
    pub font_features: FontFeatures,
}

impl AttrsOwned {
    pub fn new(attrs: &Attrs<'_>) -> Self {
        Self {
            family_owned: FamilyOwned::new(attrs.family),
            stretch: attrs.stretch,
            style: attrs.style,
            weight: attrs.weight,
            optical_size: attrs.optical_size,
            scale_bits: attrs.scale_bits,
            metadata: attrs.metadata,
            font_features: attrs.font_features.clone(),
        }
    }

    pub fn as_attrs(&self) -> Attrs<'_> {
        Attrs {
            family: self.family(),
            stretch: self.stretch,
            style: self.style,
            weight: self.weight,
            optical_size: self.optical_size,
            scale_bits: self.scale_bits,
            metadata: self.metadata,
            font_features: self.font_features.clone(),
        }
    }

    pub fn family(&self) -> Family<'_> {
        self.family_owned.as_family()
    }

    /// Check if this set of attributes can be shaped with another
    pub fn compatible(&self, other: &Self) -> bool {
        self.same_font(other)
            && self.optical_size == other.optical_size
            && self.scale_bits == other.scale_bits
    }

    /// The look of a variable font.
    pub fn instance(&self) -> Instance {
        Instance {
            weight: self.weight,
            optical_size: self.optical_size,
        }
    }

    /// Whether both get the same fonts.
    pub fn same_font(&self, other: &Self) -> bool {
        self.family_owned == other.family_owned
            && self.stretch == other.stretch
            && self.style == other.style
            && self.weight == other.weight
    }
}

/// List of text attributes to apply to a line
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct AttrsList {
    defaults: AttrsOwned,
    /// In the order of the text.
    spans: Vec<(Range<usize>, AttrsOwned)>,
}

impl AttrsList {
    /// Create a new attributes list with a set of default [Attrs]
    pub fn new(defaults: &Attrs<'_>) -> Self {
        Self {
            defaults: AttrsOwned::new(defaults),
            spans: Vec::new(),
        }
    }

    /// Get the default [Attrs]
    pub(crate) fn defaults(&self) -> &AttrsOwned {
        &self.defaults
    }

    /// Get an iterator over the current attribute spans
    pub(crate) fn spans_iter(&self) -> impl Iterator<Item = &(Range<usize>, AttrsOwned)> {
        self.spans.iter()
    }

    /// Add an attribute span
    ///
    /// # Panics
    ///
    /// If it starts before the end of the span that was added before it.
    pub fn add_span(&mut self, range: Range<usize>, attrs: &Attrs<'_>) {
        //do not support 1..1 or 2..1 even if by accident.
        if range.is_empty() {
            return;
        }
        let end = self.spans.last().map_or(0, |(range, _)| range.end);
        assert!(end <= range.start, "spans come in the order of the text");
        self.spans.push((range, AttrsOwned::new(attrs)));
    }

    /// Where the text around an index has the same attributes, or more of it.
    pub(crate) fn range_at(&self, index: usize) -> Range<usize> {
        let at = self.spans.partition_point(|(range, _)| range.end <= index);
        let start = at.checked_sub(1).map_or(0, |at| self.spans[at].0.end);
        match self.spans.get(at) {
            Some((range, _)) if range.start <= index => range.clone(),
            next => start..next.map_or(usize::MAX, |(range, _)| range.start),
        }
    }

    /// Get the attribute span for an index
    ///
    /// This returns a span that contains the index
    pub(crate) fn get_span(&self, index: usize) -> &AttrsOwned {
        let at = self.spans.partition_point(|(range, _)| range.end <= index);
        match self.spans.get(at) {
            Some((range, attrs)) if range.start <= index => attrs,
            _ => &self.defaults,
        }
    }
}
