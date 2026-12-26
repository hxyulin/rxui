// SPDX-License-Identifier: MIT OR Apache-2.0
// From cosmic-text 0.19.0, src/font/mod.rs. Copyright (c) 2022 System76. Changed; see CHANGES.md.

//! Fonts that are open for a weight and a size.
use fontdb::Style;
use harfrust::Shaper;
use self_cell::self_cell;
use skrifa::raw::ReadError;
use skrifa::{metrics::Metrics, prelude::*};
use std::fmt;
use std::sync::Arc;

pub(crate) mod fallback;

pub use self::system::*;
mod system;

struct OwnedFaceData {
    data: Arc<dyn AsRef<[u8]> + Send + Sync>,
    shaper_data: harfrust::ShaperData,
    shaper_instance: harfrust::ShaperInstance,
    metrics: Metrics,
}

self_cell!(
    struct OwnedFace {
        owner: OwnedFaceData,

        #[covariant]
        dependent: Shaper,
    }
);

/// Which of the looks of a variable font a text has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Instance {
    /// Sets the axis `wght`.
    pub weight: fontdb::Weight,
    /// The size of the text in quarters of a point if the font looks different in each size, or 0.
    /// That sets the axis `opsz` and selects from the table `trak`, which fonts of Apple have.
    pub optical_size: u16,
}
impl Instance {
    /// The axes that differ from those of the font.
    pub fn axes(self) -> impl Iterator<Item = ([u8; 4], f32)> {
        let weight = (*b"wght", f32::from(self.weight.0));
        [weight]
            .into_iter()
            .chain(self.points().map(|points| (*b"opsz", points)))
    }
    fn points(self) -> Option<f32> {
        (self.optical_size != 0).then_some(f32::from(self.optical_size) / 4.)
    }
}

/// A font
pub struct Font {
    pub(crate) instance: Instance,
    swash: (u32, swash::CacheKey),
    harfrust: OwnedFace,
    id: fontdb::ID,
    pub(crate) italic_or_oblique: bool,
}

impl fmt::Debug for Font {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Font")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Font {
    /// Its number in the database.
    pub const fn id(&self) -> fontdb::ID {
        self.id
    }

    /// The bytes of its file.
    pub fn data(&self) -> &[u8] {
        (*self.harfrust.borrow_owner().data).as_ref()
    }

    pub(crate) fn shaper(&self) -> &harfrust::Shaper<'_> {
        self.harfrust.borrow_dependent()
    }

    pub(crate) fn shaper_instance(&self) -> &harfrust::ShaperInstance {
        &self.harfrust.borrow_owner().shaper_instance
    }

    /// Its height and other numbers, in units of the font.
    pub fn metrics(&self) -> &Metrics {
        &self.harfrust.borrow_owner().metrics
    }

    /// The font for the library that draws glyphs.
    pub fn as_swash(&self) -> swash::FontRef<'_> {
        let swash = &self.swash;
        swash::FontRef {
            data: self.data(),
            offset: swash.0,
            key: swash.1,
        }
    }
}

impl Font {
    fn new(db: &fontdb::Database, id: fontdb::ID, instance: Instance) -> Option<Self> {
        let info = db.face(id)?;

        let data = match &info.source {
            fontdb::Source::Binary(data) => Arc::clone(data),
            fontdb::Source::File(path) => {
                log::warn!("Unsupported fontdb Source::File('{}')", path.display());
                return None;
            }
            fontdb::Source::SharedFile(_path, data) => Arc::clone(data),
        };

        // It's a bit unfortunate but we need to parse the data into a `FontRef`
        // twice--once to construct the HarfRust `ShaperInstance` and
        // `ShaperData`, and once to create the persistent `FontRef` tied to the
        // lifetime of the face data.
        let font_ref = FontRef::from_index((*data).as_ref(), info.index).ok()?;
        let location = font_ref
            .axes()
            .location(instance.axes().map(|(tag, value)| (Tag::new(&tag), value)));
        let metrics = font_ref.metrics(Size::unscaled(), &location);

        let (shaper_instance, shaper_data) = {
            (
                harfrust::ShaperInstance::from_coords(&font_ref, location.coords().iter().copied()),
                harfrust::ShaperData::new(&font_ref),
            )
        };

        Some(Self {
            instance,
            id: info.id,
            swash: {
                let swash = swash::FontRef::from_index((*data).as_ref(), info.index as usize)?;
                (swash.offset, swash.key)
            },
            harfrust: OwnedFace::try_new(
                OwnedFaceData {
                    data: Arc::clone(&data),
                    shaper_data,
                    shaper_instance,
                    metrics,
                },
                |OwnedFaceData {
                     data,
                     shaper_data,
                     shaper_instance,
                     ..
                 }| {
                    let font_ref = FontRef::from_index((**data).as_ref(), info.index)?;
                    let shaper = shaper_data
                        .shaper(&font_ref)
                        .instance(Some(shaper_instance))
                        .point_size(instance.points())
                        .build();
                    Ok::<_, ReadError>(shaper)
                },
            )
            .ok()?,
            italic_or_oblique: info.style == Style::Italic || info.style == Style::Oblique,
        })
    }
}
