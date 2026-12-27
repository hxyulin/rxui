//! The fonts of an engine: a few that are always open, and all of the system if a text needs them.
//!
//! To read every installed font takes 8 ms on a fast computer whose disk cache is warm, and 70 ms
//! after a start of the system. After that, `rxui-text` opens each of their files again for each
//! new weight. Most text needs none of that. So `few` has the fonts of the application and the
//! faces of those installed families that text uses, which their file names tell. `all` comes with
//! the first text that has a character, a weight or a slope that `few` lacks.
//!
//! A text looks as if all fonts had been there from the start:
//!
//! - A text only uses `few` if that has the face it asks for, and that face has all its characters.
//!   With the other fonts, `rxui-text` would choose the same face. Otherwise the whole text is
//!   shaped with `all`.
//! - A face has the same ID in both. `all` starts as a copy of `few`, and later `few` only gets
//!   faces out of `all`. So glyphs and their images stay valid when `all` comes.
use super::{
    Request, attrs,
    families::{Families, Search},
    request,
};
use crate::text::{FontFamily, FontStyle};
use rxui_text::fontdb::{Database, FaceInfo, ID, Query, Source};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub(super) struct Fonts {
    few: rxui_text::FontSystem,
    all: Option<rxui_text::FontSystem>,
    /// Whether text can use the installed fonts.
    has_system: bool,
    families: Families,
    faces: Vec<(Request, Option<Match>)>,
}
#[derive(Clone, Copy, Debug)]
struct Match {
    id: ID,
    weight: u16,
    same_style: bool,
}
/// Which fonts shape a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Set {
    Few,
    All,
}

fn system(db: Database) -> rxui_text::FontSystem {
    rxui_text::FontSystem::new_with_locale_and_db("en-US".into(), db)
}
impl Default for Fonts {
    fn default() -> Self {
        Self {
            few: system(Database::new()),
            all: None,
            has_system: false,
            families: Families::default(),
            faces: Vec::new(),
        }
    }
}
impl Fonts {
    /// Adds the faces of a font. Returns whether there is one.
    pub fn add(&mut self, source: Source) -> bool {
        let mut db = self.db().clone();
        let new = db.load_font_source(source);
        if new.is_empty() {
            return false;
        }
        match self.all {
            Some(ref mut all) => {
                all.set_db(db);
                self.keep(|face| new.contains(&face.id));
            }
            None => self.few.set_db(db),
        }
        self.forget();
        true
    }
    /// Lets text use the installed fonts.
    pub fn add_system(&mut self) {
        self.has_system = true;
        self.forget();
    }
    pub fn families(&mut self) -> &mut Families {
        self.faces.clear();
        &mut self.families
    }
    /// Looks for families and faces again, because there are other fonts.
    fn forget(&mut self) {
        self.faces.clear();
        self.families.forget();
    }
    /// The most complete set that is there.
    fn db(&self) -> &Database {
        self.all.as_ref().unwrap_or(&self.few).db()
    }
    /// Whether no text can have glyphs.
    pub fn is_empty(&mut self) -> bool {
        if self.few.db().is_empty() && self.has_system {
            self.find(FontFamily::SANS_SERIF);
            return self.few.db().is_empty() && self.all().db().is_empty();
        }
        self.few.db().is_empty()
    }
    pub fn set(&mut self, set: Set) -> &mut rxui_text::FontSystem {
        match set {
            Set::Few => &mut self.few,
            Set::All => self.all(),
        }
    }
    /// The font of a face from either set.
    pub fn font(
        &mut self,
        id: ID,
        instance: rxui_text::Instance,
    ) -> Option<std::sync::Arc<rxui_text::Font>> {
        let fonts = match &mut self.all {
            Some(all) if self.few.db().face(id).is_none() => all,
            _ => &mut self.few,
        };
        fonts.get_font(id, instance)
    }
    /// All fonts. This reads the installed ones the first time.
    fn all(&mut self) -> &mut rxui_text::FontSystem {
        if !self.has_system {
            return &mut self.few;
        }
        self.all.get_or_insert_with(|| {
            let mut db = self.few.db().clone();
            let known: Vec<(PathBuf, u32)> = db
                .faces()
                .filter_map(|face| Some((path(face)?.to_owned(), face.index)))
                .collect();
            let mut installed = Database::new();
            installed.load_system_fonts();
            for face in installed.faces() {
                let is_known = |(file, index): &(PathBuf, u32)| {
                    *index == face.index && Some(&**file) == path(face)
                };
                if !known.iter().any(is_known) {
                    db.push_face_info(face.clone());
                }
            }
            system(db)
        })
    }
    /// Takes more faces from `all` into `few`.
    fn keep(&mut self, is_new: impl Fn(&FaceInfo) -> bool) {
        let Some(all) = &self.all else { return };
        let mut db = all.db().clone();
        let known = self.few.db();
        let is_left_out = |face: &&FaceInfo| known.face(face.id).is_none() && !is_new(face);
        let others: Vec<ID> = db.faces().filter(is_left_out).map(|face| face.id).collect();
        for id in others {
            db.remove_face(id);
        }
        self.few.set_db(db);
    }

    /// Finds the font of a family, which `few` has then.
    fn find(&mut self, family: FontFamily) {
        while let Some(search) = self.families.search(family) {
            // One that nobody named has no font.
            if self.has_system && self.all.is_none() && !search.names.is_empty() {
                if self.find_file(&search) {
                    continue;
                }
                self.all();
            }
            let name = search.first_in(self.db());
            if let Some(name) = &name {
                let is_new = |face: &FaceInfo| has_name(face, name);
                let known = self.few.db();
                if (self.db().faces()).any(|f| is_new(f) && known.face(f.id).is_none()) {
                    self.keep(is_new);
                }
            }
            self.families.found(search.family, name);
        }
    }
    /// Looks for a family without reading all fonts. Returns false if only those can tell.
    fn find_file(&mut self, search: &Search) -> bool {
        let mut files = None;
        for (at, name) in search.names.iter().enumerate() {
            if !self.few.db().faces().any(|face| has_name(face, name)) {
                let files = files.get_or_insert_with(installed_files);
                for file in files.iter().filter(|file| is_file_of(file, name)) {
                    let db = self.few.db_mut();
                    for id in db.load_font_source(Source::File(file.clone())) {
                        if db.face(id).is_some_and(|face| !has_name(face, name)) {
                            db.remove_face(id);
                        }
                    }
                }
            }
            if self.few.db().faces().any(|face| has_name(face, name)) {
                self.families.found(search.family, Some(name.clone()));
                return true;
            }
            // A file can have another name than its family. That matters for what the application
            // asked for. The families of the system have the files that we know.
            if at < search.wanted {
                return false;
            }
        }
        false
    }

    /// What decides the glyphs of a text, with its size if the font looks different in each.
    pub fn request(&mut self, style: &FontStyle) -> Request {
        let mut request = request(style);
        if let (Set::Few, Some(face)) = self.face(style)
            && self.few.is_optical(face)
        {
            request.4 = (style.size * 4.).round().max(1.) as u16;
        }
        request
    }
    /// Which fonts shape text of a style, if they have its characters, and the face that they use.
    pub fn face(&mut self, style: &FontStyle) -> (Set, Option<ID>) {
        let face = self
            .matched(style)
            .filter(|face| face.same_style)
            .map(|face| face.id);
        match self.has_system && face.is_none() {
            true => (Set::All, None),
            false => (Set::Few, face),
        }
    }
    fn matched(&mut self, style: &FontStyle) -> Option<Match> {
        let key = request(style);
        if let Some((_, face)) = self.faces.iter().find(|(known, _)| *known == key) {
            return *face;
        }
        self.find(style.family);
        let face = self.match_face(style);
        self.faces.push((key, face));
        face
    }
    // Keep a static font in its requested family when an intermediate weight
    // is unavailable. Variable faces receive the original numeric weight.
    fn match_face(&self, style: &FontStyle) -> Option<Match> {
        let attrs = attrs(self.families.of(style.family), style);
        let db = self.few.db();
        let id = db.query(&Query {
            families: &[attrs.family],
            weight: attrs.weight,
            stretch: attrs.stretch,
            style: attrs.style,
        })?;
        let face = db.face(id)?;
        let has_weight = || {
            db.with_face_data(id, |data, index| {
                let font = swash::FontRef::from_index(data, index as usize)?;
                let axis = (font.variations()).find_by_tag(swash::Tag::from_be_bytes(*b"wght"))?;
                let weight = f32::from(style.weight);
                Some(axis.min_value() <= weight && weight <= axis.max_value())
            }) == Some(Some(true))
        };
        let weight = if face.weight == attrs.weight || has_weight() {
            style.weight
        } else {
            face.weight.0
        };
        Some(Match {
            id,
            weight,
            same_style: face.style == attrs.style && face.stretch == attrs.stretch,
        })
    }
    /// How `rxui-text` finds the font of a style.
    pub fn attrs(&mut self, style: &FontStyle) -> rxui_text::Attrs<'_> {
        let size = self.request(style).4;
        let weight = self.matched(style).map_or(style.weight, |face| face.weight);
        attrs(self.families.of(style.family), style)
            .weight(rxui_text::fontdb::Weight(weight))
            .optical_size(size)
    }
    /// Shapes a paragraph. `faces` has the results of [`Self::face`] for the numbers in the
    /// metadata of `attrs`. With `has_ellipsis`, the paragraph can be cut.
    pub fn shape(
        &mut self,
        text: &str,
        attrs: &rxui_text::AttrsList,
        faces: &[(Set, Option<ID>)],
        has_ellipsis: bool,
    ) -> rxui_text::ShapeLine {
        let shape = |fonts: &mut _| {
            let line = rxui_text::ShapeLine::new(fonts, text, attrs, 8);
            match has_ellipsis {
                true => line.with_ellipsis(fonts, attrs),
                false => line,
            }
        };
        if faces.iter().all(|(set, _)| *set == Set::Few) {
            let line = shape(&mut self.few);
            let is_complete = line.glyphs().iter().all(|glyph| {
                let used = line.faces()[glyph.face as usize];
                let face = faces.get(used.metadata).and_then(|face| face.1);
                glyph.glyph_id != 0 && face == Some(used.font_id)
            });
            if is_complete || !self.has_system {
                return line;
            }
        }
        shape(self.all())
    }
    /// Whether the installed fonts were read.
    #[cfg(all(test, target_os = "macos"))]
    pub fn has_all(&self) -> bool {
        self.all.is_some()
    }
}

pub(super) fn has_name(face: &FaceInfo, name: &str) -> bool {
    face.families.iter().any(|(family, _)| family == name)
}
fn path(face: &FaceInfo) -> Option<&Path> {
    match &face.source {
        Source::Binary(_) => None,
        Source::File(path) | Source::SharedFile(path, _) => Some(path),
    }
}
/// The files in the folders for fonts, in the order of `Database::load_system_fonts`. It has more
/// folders on macOS, for fonts that the system loads from the network.
fn installed_files() -> Vec<PathBuf> {
    fn add(folder: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let (mut path, Ok(mut kind)) = (entry.path(), entry.file_type()) else {
                continue;
            };
            if kind.is_symlink() {
                let (Ok(target), Ok(data)) = (path.canonicalize(), path.metadata()) else {
                    continue;
                };
                (path, kind) = (target, data.file_type());
            }
            if kind.is_file() {
                out.push(path);
            } else if depth > 0 {
                // A link can lead back to its own folder.
                add(&path, depth - 1, out);
            }
        }
    }
    let (folders, own): (&[&str], &[&str]) = if cfg!(target_os = "macos") {
        (
            &["/Library/Fonts", "/System/Library/Fonts"],
            &["Library/Fonts"],
        )
    } else if cfg!(target_os = "linux") {
        (
            &["/usr/share/fonts", "/usr/local/share/fonts"],
            &[".fonts", ".local/share/fonts"],
        )
    } else {
        (&[], &[])
    };
    let mut out = Vec::new();
    for folder in folders {
        add(Path::new(folder), 8, &mut out);
    }
    if cfg!(windows) {
        let system = std::env::var_os("SYSTEMROOT").unwrap_or(r"C:\Windows".into());
        add(&Path::new(&system).join("Fonts"), 8, &mut out);
        // Those that the user installed without the rights of an administrator.
        if let Some(home) = std::env::var_os("USERPROFILE") {
            for part in ["Local", "Roaming"] {
                let folder = format!(r"AppData\{part}\Microsoft\Windows\Fonts");
                add(&Path::new(&home).join(folder), 8, &mut out);
            }
        }
    } else if let Some(home) = std::env::var_os("HOME") {
        for folder in own {
            add(&Path::new(&home).join(folder), 8, &mut out);
        }
    }
    out
}
/// Files of Windows whose names are too short for their family, without the end `.ttf`.
#[cfg(any(windows, test))]
const SHORT: &[(&str, &[&str])] = &[
    ("Segoe UI Variable", &["SegUIVar"]),
    (
        "Segoe UI",
        &[
            "segoeui",
            "segoeuib",
            "segoeuii",
            "segoeuiz",
            "segoeuil",
            "seguili",
            "segoeuisl",
            "seguisli",
            "seguisb",
            "seguisbi",
            "seguibl",
            "seguibli",
        ],
    ),
    ("Consolas", &["consola", "consolab", "consolai", "consolaz"]),
];
#[cfg(any(windows, test))]
fn is_short_name_of(file: &Path, family: &str) -> bool {
    let name = file.file_name().and_then(|name| name.to_str());
    let Some(name) = name.map(str::to_ascii_lowercase) else {
        return false;
    };
    let is_it = |short: &&str| name.strip_suffix(".ttf") == Some(&short.to_ascii_lowercase());
    (SHORT.iter()).any(|(of, files)| *of == family && files.iter().any(is_it))
}
/// Whether the name of a file is that of a family, perhaps with a style after it. A face with
/// another name is not found, and then text of its style uses all fonts.
fn is_file_of(file: &Path, family: &str) -> bool {
    #[cfg(windows)]
    if is_short_name_of(file, family) {
        return true;
    }
    let is_font = file.extension().is_some_and(|end| {
        let known = ["ttf", "otf", "ttc", "otc"];
        known.iter().any(|known| end.eq_ignore_ascii_case(known))
    });
    let Some(mut rest) = file.file_stem().and_then(|name| name.to_str()) else {
        return false;
    };
    for c in family.chars().filter(|c| c.is_alphanumeric()) {
        let mut left = rest
            .trim_start_matches(|c: char| !c.is_alphanumeric())
            .chars();
        if !left
            .next()
            .is_some_and(|other| other.eq_ignore_ascii_case(&c))
        {
            return false;
        }
        rest = left.as_str();
    }
    is_font
        && (!rest.starts_with(char::is_alphanumeric)
            || ["Italic", "Bold"]
                .iter()
                .any(|style| rest.starts_with(style)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_of_windows_have_short_names() {
        let is_it = |file, family| is_short_name_of(Path::new(file), family);
        assert!(is_it("SegUIVar.ttf", "Segoe UI Variable"));
        assert!(is_it("SEGUISB.TTF", "Segoe UI"));
        assert!(is_it("consolaz.ttf", "Consolas"));
        // The one with symbols, and a file of somebody else.
        assert!(!is_it("seguisym.ttf", "Segoe UI"));
        assert!(!is_it("consola.txt", "Consolas"));
    }
    #[test]
    fn file_names_tell_the_family() {
        for (file, family) in [
            ("SFNS.ttf", ".SF NS"),
            ("SFNSItalic.ttf", ".SF NS"),
            ("SF-Pro-Text-Bold.otf", "SF Pro Text"),
            ("Ubuntu[width,wght].ttf", "Ubuntu"),
            ("Ubuntu-R.ttf", "Ubuntu"),
            ("DejaVuSans.ttf", "DejaVu Sans"),
            ("Helvetica Neue.TTC", "Helvetica Neue"),
        ] {
            assert!(is_file_of(Path::new(file), family), "{file}");
        }
        for (file, family) in [
            ("SFNSMono.ttf", ".SF NS"),
            ("NotoSansArabic-Regular.ttf", "Noto Sans"),
            ("Ubuntu.txt", "Ubuntu"),
            ("Ubun.ttf", "Ubuntu"),
        ] {
            assert!(!is_file_of(Path::new(file), family), "{file}");
        }
    }
}
