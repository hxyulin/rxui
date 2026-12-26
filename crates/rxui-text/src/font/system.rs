// SPDX-License-Identifier: MIT OR Apache-2.0
// From cosmic-text 0.19.0, src/font/system.rs. Copyright (c) 2022 System76. Changed; see CHANGES.md.

//! The fonts that text can use, and which of them suit it best.
use super::fallback::Fallbacks;
use crate::shape::ShapeBuffer;
use crate::table::Tables;
use crate::{AttrsOwned, Font, HashMap, Instance};
use fontdb::{FaceInfo, Query, Style};
use skrifa::{MetadataProvider, raw::TableProvider as _};
use std::fmt;
use std::sync::Arc;

// The fields are used in the derived Ord implementation for sorting fallback candidates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FontMatchKey {
    pub(crate) not_emoji: bool,
    pub(crate) font_weight_diff: u16,
    pub(crate) font_stretch_diff: u16,
    pub(crate) font_style_diff: u8,
    pub(crate) font_weight: u16,
    pub(crate) font_stretch: u16,
    pub(crate) id: fontdb::ID,
    pub(crate) variable_weight_match: bool,
}

impl FontMatchKey {
    fn new(attrs: &AttrsOwned, face: &FaceInfo, db: &fontdb::Database) -> FontMatchKey {
        // TODO: smarter way of detecting emoji
        let not_emoji = !face.post_script_name.contains("Emoji");
        let font_weight_diff = attrs.weight.0.abs_diff(face.weight.0);

        let variable_weight_match = font_weight_diff != 0
            && db.with_face_data(face.id, |font_data, face_index| {
                let font_ref = skrifa::FontRef::from_index(font_data, face_index).ok()?;
                let axis = font_ref.axes().get_by_tag(skrifa::Tag::new(b"wght"))?;
                let w = attrs.weight.0 as f32;
                Some(w >= axis.min_value() && w <= axis.max_value())
            }) == Some(Some(true));
        let font_weight = face.weight.0;
        let font_stretch_diff = attrs.stretch.to_number().abs_diff(face.stretch.to_number());
        let font_stretch = face.stretch.to_number();
        let font_style_diff = match (attrs.style, face.style) {
            (Style::Normal, Style::Normal)
            | (Style::Italic, Style::Italic)
            | (Style::Oblique, Style::Oblique) => 0,
            (Style::Italic, Style::Oblique) | (Style::Oblique, Style::Italic) => 1,
            (Style::Normal, Style::Italic)
            | (Style::Normal, Style::Oblique)
            | (Style::Italic, Style::Normal)
            | (Style::Oblique, Style::Normal) => 2,
        };
        let id = face.id;
        FontMatchKey {
            not_emoji,
            font_weight_diff,
            font_stretch_diff,
            font_style_diff,
            font_weight,
            font_stretch,
            id,
            variable_weight_match,
        }
    }
}

/// The fonts of a program, and what shaping keeps.
pub struct FontSystem {
    /// The locale of the system.
    locale: String,

    /// The underlying font database.
    db: fontdb::Database,

    /// Cache for loaded fonts from the database.
    font_cache: HashMap<(fontdb::ID, Instance), Option<Arc<Font>>>,

    /// Whether a font looks different in each size.
    optical: HashMap<fontdb::ID, bool>,

    /// Cache for font matches. There are few, so nobody hashes the names.
    font_matches_cache: Vec<(AttrsOwned, Arc<Vec<FontMatchKey>>)>,

    /// Scratch buffer for shaping.
    pub(crate) shape_buffer: ShapeBuffer,

    /// What fonts have taught about words.
    pub(crate) tables: Tables,

    /// List of fallbacks
    pub(crate) fallbacks: Fallbacks,
}

impl fmt::Debug for FontSystem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FontSystem")
            .field("locale", &self.locale)
            .field("db", &self.db)
            .finish_non_exhaustive()
    }
}

impl FontSystem {
    const FONT_MATCHES_CACHE_SIZE_LIMIT: usize = 256;
    /// Create a new [`FontSystem`] with a pre-specified locale and font database.
    pub fn new_with_locale_and_db(locale: String, db: fontdb::Database) -> Self {
        Self {
            fallbacks: Fallbacks::new(&locale),
            locale,
            db,
            font_cache: HashMap::default(),
            optical: HashMap::default(),
            font_matches_cache: Vec::new(),
            shape_buffer: ShapeBuffer::default(),
            tables: Tables::default(),
        }
    }

    /// Get the locale.
    pub fn locale(&self) -> &str {
        &self.locale
    }

    /// Get the database.
    pub const fn db(&self) -> &fontdb::Database {
        &self.db
    }

    /// Replaces the database. A face with the same ID has to be the same, so its font stays open.
    pub fn set_db(&mut self, db: fontdb::Database) {
        self.font_cache.retain(|_, font| font.is_some());
        *self.db_mut() = db;
    }

    /// Get a mutable reference to the database.
    pub fn db_mut(&mut self) -> &mut fontdb::Database {
        self.font_matches_cache.clear();
        self.tables.forget_styles();
        &mut self.db
    }

    /// Whether a font looks different in each size, as those of Apple with a table `trak` do. Other
    /// fonts with an axis `opsz` keep their usual look.
    pub fn is_optical(&mut self, id: fontdb::ID) -> bool {
        *self.optical.entry(id).or_insert_with(|| {
            let has_table = |data: &[u8], index| {
                let font = skrifa::FontRef::from_index(data, index);
                font.is_ok_and(|font| font.trak().is_ok())
            };
            self.db.with_face_data(id, has_table) == Some(true)
        })
    }

    /// Get a font by its ID, weight and size.
    pub fn get_font(&mut self, id: fontdb::ID, mut instance: Instance) -> Option<Arc<Font>> {
        if instance.optical_size != 0 && !self.is_optical(id) {
            instance.optical_size = 0;
        }
        self.font_cache
            .entry((id, instance))
            .or_insert_with(|| {
                #[allow(unsafe_code)]
                // SAFETY: the file must not change while it is mapped. Those who add a font file
                // promise that; see `load_font_file` of the text engine. Installed fonts are
                // replaced by new files, and not written again.
                unsafe {
                    self.db.make_shared_face_data(id);
                }
                if let Some(font) = Font::new(&self.db, id, instance) {
                    Some(Arc::new(font))
                } else {
                    log::warn!(
                        "failed to load font '{}'",
                        self.db.face(id)?.post_script_name
                    );
                    None
                }
            })
            .clone()
    }

    pub(crate) fn get_font_matches(&mut self, attrs: &AttrsOwned) -> Arc<Vec<FontMatchKey>> {
        let mut known = self.font_matches_cache.iter();
        if let Some((_, keys)) = known.find(|(known, _)| known.same_font(attrs)) {
            return Arc::clone(keys);
        }
        // Clear the cache first if it reached the size limit
        if self.font_matches_cache.len() >= Self::FONT_MATCHES_CACHE_SIZE_LIMIT {
            log::trace!("clear font match cache");
            self.font_matches_cache.clear();
        }

        let mut font_match_keys = self
            .db
            .faces()
            .map(|face| FontMatchKey::new(attrs, face, &self.db))
            .collect::<Vec<_>>();

        // Sort so we get the keys with weight_offset=0 first
        font_match_keys.sort();

        // db.query is better than above, but returns just one font
        let query = Query {
            families: &[attrs.family()],
            weight: attrs.weight,
            stretch: attrs.stretch,
            style: attrs.style,
        };

        if let Some(id) = self.db.query(&query)
            && let Some(i) = font_match_keys.iter().position(|key| key.id == id)
        {
            // move to front
            font_match_keys[..=i].rotate_right(1);
        }

        let keys = Arc::new(font_match_keys);
        self.font_matches_cache
            .push((attrs.clone(), Arc::clone(&keys)));
        keys
    }
}
