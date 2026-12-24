use super::{FontSlant, FontStretch, TextError, TextLayout, cosmic};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

static NEXT_SYSTEM: AtomicU64 = AtomicU64::new(1);

/// Identity of a font face within its [`TextSystem`].
///
/// IDs from different systems are never equal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FontId {
    pub(crate) system: u64,
    pub(crate) face: cosmic::fontdb::ID,
}

/// Metadata for one loaded face, including faces from an OpenType collection.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FontInfo {
    /// Source-scoped identity.
    pub id: FontId,
    /// Family names supplied by the font, without duplicate localized names.
    pub families: Vec<String>,
    /// PostScript name supplied by the font.
    pub postscript_name: String,
    /// Face index within the original file/collection.
    pub face_index: u32,
    /// Reported default weight.
    pub weight: u16,
    /// Reported slope.
    pub slant: FontSlant,
    /// Reported width class.
    pub stretch: FontStretch,
    /// Whether the font reports a fixed pitch.
    pub monospaced: bool,
}

/// Application-owned fonts, font matching caches, and shaping scratch, without a GPU.
///
/// [`Self::new`] starts empty with a deterministic `en-US` fallback locale.
/// Embedded fonts and system discovery are explicit, potentially expensive startup
/// operations. Loading fonts advances a generation and rebuilds backend font/fallback
/// caches, so subsequent buffer evaluation can resolve newly available glyphs.
/// Existing layouts retain their original fonts and remain valid. The optional
/// backend shaped-string cache is disabled; shaped runs belong to retained buffers.
#[derive(Debug)]
pub struct TextSystem {
    pub(crate) backend: cosmic::FontSystem,
    pub(crate) id: u64,
    pub(crate) generation: u64,
    pub(crate) measure: MeasureScratch,
    pub(super) simple: super::simple::SimpleFaces,
    monospace: Vec<(FaceRequest, Option<MonospaceFace>)>,
}
/// Weight, slope and width class asked of a family.
type FaceRequest = (u16, FontSlant, FontStretch);
/// The installed face that stands for the generic monospace family.
#[derive(Clone, Debug)]
struct MonospaceFace {
    id: cosmic::fontdb::ID,
    family: String,
    weight: u16,
}
/// Reused line-layout storage for [`super::TextBuffer::measure`].
#[derive(Default)]
pub(crate) struct MeasureScratch {
    pub shape: cosmic::ShapeBuffer,
    pub lines: Vec<cosmic::LayoutLine>,
}
impl std::fmt::Debug for MeasureScratch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MeasureScratch").finish_non_exhaustive()
    }
}
impl Default for TextSystem {
    fn default() -> Self {
        Self::new()
    }
}
impl TextSystem {
    /// Creates an empty system without scanning installed fonts, using `en-US`.
    pub fn new() -> Self {
        Self::with_locale("en-US")
    }
    /// Creates an empty system with an explicit fallback locale, without discovery.
    pub fn with_locale(locale: impl Into<String>) -> Self {
        Self {
            backend: cosmic::FontSystem::new_with_locale_and_db(
                locale.into(),
                cosmic::fontdb::Database::new(),
            ),
            id: NEXT_SYSTEM.fetch_add(1, Ordering::Relaxed),
            generation: 0,
            measure: MeasureScratch::default(),
            simple: Default::default(),
            monospace: Vec::new(),
        }
    }
    /// Copies font bytes once and loads all usable faces from a TTF/OTF/collection.
    /// Returns face metadata; invalid data leaves the database/generation unchanged.
    /// Use [`Self::load_font_shared`] to retain an existing allocation without a copy.
    pub fn load_font(&mut self, bytes: &[u8]) -> Result<Vec<FontInfo>, TextError> {
        self.load_font_shared(Arc::from(bytes))
    }
    /// Retains immutable bytes without copying their contents and loads all usable faces.
    /// Unsupported faces are skipped; a file with no usable face returns `InvalidFont`.
    pub fn load_font_shared(&mut self, bytes: Arc<[u8]>) -> Result<Vec<FontInfo>, TextError> {
        let mut db = self.backend.db().clone();
        let ids = db.load_font_source(cosmic::fontdb::Source::Binary(Arc::new(bytes)));
        let ids: Vec<_> = ids.into_iter().collect();
        if ids.is_empty() {
            return Err(TextError::InvalidFont);
        }
        let accepted = self.install(db, ids);
        if accepted.is_empty() {
            return Err(TextError::InvalidFont);
        }
        Ok(accepted)
    }
    /// Discovers installed fonts using the backend's platform policy. This can block.
    /// Returns newly accepted faces. Discovery is best-effort; invalid/unreadable faces
    /// are skipped. With no newly usable faces, the generation stays unchanged.
    pub fn load_system_fonts(&mut self) -> Vec<FontInfo> {
        let mut db = self.backend.db().clone();
        let existing: std::collections::HashSet<_> = db.faces().map(|f| f.id).collect();
        db.load_system_fonts();
        // The database asks for Courier New, a thin typewriter face. Linux rarely has
        // it, and uses the closest installed fixed-pitch face.
        if cfg!(target_os = "macos") {
            db.set_monospace_family("Menlo");
        } else if cfg!(windows) {
            db.set_monospace_family("Consolas");
        }
        let ids = db
            .faces()
            .map(|f| f.id)
            .filter(|id| !existing.contains(id))
            .collect();
        self.install(db, ids)
    }
    fn install(
        &mut self,
        db: cosmic::fontdb::Database,
        ids: Vec<cosmic::fontdb::ID>,
    ) -> Vec<FontInfo> {
        if ids.is_empty() {
            return Vec::new();
        }
        let mut backend =
            cosmic::FontSystem::new_with_locale_and_db(self.backend.locale().into(), db);
        let mut accepted = Vec::new();
        // Checking a face loads its shaping data, over 10 MB for all fonts of a system.
        // Release it every few faces. Text loads the ones it uses again.
        for ids in ids.chunks(64) {
            for &id in ids {
                let weight = backend.db().face(id).unwrap().weight;
                if backend.get_font(id, weight).is_some() {
                    accepted.push(id);
                } else {
                    backend.db_mut().remove_face(id);
                }
            }
            let (locale, db) = backend.into_locale_and_db();
            backend = cosmic::FontSystem::new_with_locale_and_db(locale, db);
        }
        if accepted.is_empty() {
            return Vec::new();
        }
        self.backend = backend;
        self.simple = Default::default();
        self.monospace.clear();
        self.generation += 1;
        accepted
            .into_iter()
            .map(|id| self.info(id).unwrap())
            .collect()
    }
    /// Names the face that generic monospace text uses, as a family and weight.
    ///
    /// The backend compares every installed fixed-pitch font for each word of the
    /// generic family. A named family costs one lookup. Returns `None`, keeping the
    /// generic family and its search, when the face lacks a character of `text`.
    pub(crate) fn monospace(&mut self, text: &str, request: FaceRequest) -> Option<(String, u16)> {
        let face = match self.monospace.iter().find(|(key, _)| *key == request) {
            Some((_, face)) => face.clone(),
            None => {
                let face = self.find_monospace(request);
                self.monospace.push((request, face.clone()));
                face
            }
        }?;
        (text.is_ascii() || self.covers(face.id, text.chars().filter(|c| !c.is_ascii())))
            .then_some((face.family, face.weight))
    }
    fn find_monospace(&mut self, (weight, slant, stretch): FaceRequest) -> Option<MonospaceFace> {
        use cosmic::fontdb::{Family, Query, Weight};
        let db = self.backend.db();
        let style = slant.backend();
        let preferred = db
            .query(&Query {
                families: &[Family::Monospace],
                weight: Weight(weight),
                stretch,
                style,
            })
            .filter(|&id| db.face(id).is_some_and(|face| face.weight.0 == weight));
        let mut faces: Vec<_> = db
            .faces()
            .filter(|face| face.monospaced && !face.post_script_name.contains("Emoji"))
            .map(|face| {
                let order = (
                    Some(face.id) != preferred,
                    face.weight.0.abs_diff(weight),
                    face.style != style,
                    face.stretch.to_number().abs_diff(stretch.to_number()),
                    face.weight.0,
                    face.id,
                );
                (order, face.id)
            })
            .collect();
        faces.sort_unstable();
        let id = faces
            .into_iter()
            .map(|(_, id)| id)
            .find(|&id| self.covers(id, ' '..='~'))?;
        let face = self.backend.db().face(id)?;
        Some(MonospaceFace {
            id,
            family: face.families.first()?.0.clone(),
            weight: face.weight.0,
        })
    }
    fn covers(&mut self, id: cosmic::fontdb::ID, mut chars: impl Iterator<Item = char>) -> bool {
        let Some(weight) = self.backend.db().face(id).map(|face| face.weight) else {
            return false;
        };
        self.backend.get_font(id, weight).is_some_and(|font| {
            let map = font.as_swash().charmap();
            chars.all(|c| c.is_control() || map.map(c) != 0)
        })
    }
    fn info(&self, id: cosmic::fontdb::ID) -> Option<FontInfo> {
        let face = self.backend.db().face(id)?;
        let mut families = Vec::new();
        for (name, _) in &face.families {
            if !families.contains(name) {
                families.push(name.clone());
            }
        }
        Some(FontInfo {
            id: FontId {
                system: self.id,
                face: id,
            },
            families,
            postscript_name: face.post_script_name.clone(),
            face_index: face.index,
            weight: face.weight.0,
            slant: FontSlant::from_backend(face.style),
            stretch: face.stretch,
            monospaced: face.monospaced,
        })
    }
    /// Iterates loaded face metadata. This allocates names as metadata is requested.
    pub fn fonts(&self) -> impl Iterator<Item = FontInfo> + '_ {
        self.backend
            .db()
            .faces()
            .map(|face| self.info(face.id).unwrap())
    }
    /// Looks up metadata for an identity from this system; foreign IDs return `None`.
    pub fn font_info(&self, id: FontId) -> Option<FontInfo> {
        if id.system != self.id {
            return None;
        }
        self.info(id.face)
    }
    /// Whether a snapshot was produced using this system. Older font generations
    /// still belong to the same source and retain their original selected faces.
    pub fn owns_layout(&self, layout: &TextLayout) -> bool {
        layout.system_id == self.id
    }
    /// Read-only backend access for font discovery/matching inspection.
    /// Mutation stays within managed loading so buffer caches cannot become stale.
    pub fn as_cosmic(&self) -> &cosmic::FontSystem {
        &self.backend
    }
}
