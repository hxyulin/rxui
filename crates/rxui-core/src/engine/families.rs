//! Which installed or loaded font a [`FontFamily`] stands for.
use super::{
    cosmic::{self, fontdb::Database},
    fonts::has_name,
};
use crate::text::FontFamily;
use std::cell::RefCell;

/// Families that the system uses itself, the best one first.
const SANS_SERIF: &[&str] = if cfg!(target_os = "macos") {
    // The font of the system is hidden behind the names with a dot or a space.
    &[
        "SF Pro Text",
        "SF Pro",
        ".SF NS",
        "System Font",
        "Helvetica Neue",
    ]
} else if cfg!(windows) {
    &["Segoe UI Variable Text", "Segoe UI Variable", "Segoe UI"]
} else {
    &[
        "Cantarell",
        "Adwaita Sans",
        "Ubuntu",
        "Noto Sans",
        "Inter",
        "DejaVu Sans",
        "Liberation Sans",
    ]
};
const MONOSPACE: &[&str] = if cfg!(target_os = "macos") {
    &["Menlo"]
} else if cfg!(windows) {
    &["Consolas"]
} else {
    &[
        "Adwaita Mono",
        "Ubuntu Mono",
        "Noto Sans Mono",
        "DejaVu Sans Mono",
        "Liberation Mono",
    ]
};

#[derive(Debug, Default)]
struct Family {
    /// What the application asked for, the best one first.
    wanted: Vec<String>,
    found: Option<String>,
    /// Whether `found` is the result of a search.
    is_known: bool,
}
/// A family without a known font.
pub(super) struct Search {
    pub family: FontFamily,
    /// The names that it can have, the best one first.
    pub names: Vec<String>,
    /// How many of them the application asked for. The others are those of the system.
    pub wanted: usize,
}
impl Search {
    /// The first name with a font.
    pub fn first_in(&self, fonts: &Database) -> Option<String> {
        let known = |name: &&String| fonts.faces().any(|face| has_name(face, name));
        let mut found = self.names.iter().find(known).cloned();
        // The search for the generic family compares all fonts for each word, so it needs a name.
        if found.is_none() && self.family == FontFamily::MONOSPACE {
            let face = fonts.faces().find(|face| face.monospaced);
            found = face.and_then(|face| Some(face.families.first()?.0.clone()));
        }
        found
    }
}
/// The families by their numbers.
#[derive(Debug, Default)]
pub(super) struct Families(Vec<Family>);
impl Families {
    fn family(&mut self, family: FontFamily) -> &mut Family {
        let at = usize::from(family.0);
        if self.0.len() <= at {
            self.0.resize_with(at + 1, Family::default);
        }
        &mut self.0[at]
    }
    pub fn set(&mut self, family: FontFamily, names: Vec<String>) {
        *self.family(family) = Family {
            wanted: names,
            ..Family::default()
        };
    }
    /// All families are searched again.
    pub fn forget(&mut self) {
        for family in &mut self.0 {
            family.is_known = false;
        }
    }
    /// What has to be searched before [`Self::of`] knows the font of a family.
    pub fn search(&mut self, family: FontFamily) -> Option<Search> {
        let entry = self.family(family);
        if entry.is_known {
            // Without a font of its own, a family looks like the usual one.
            let needs_usual = entry.found.is_none() && family != FontFamily::SANS_SERIF;
            return needs_usual.then(|| self.search(FontFamily::SANS_SERIF))?;
        }
        let others: &[&str] = match family {
            FontFamily::SANS_SERIF => SANS_SERIF,
            FontFamily::MONOSPACE => MONOSPACE,
            _ => &[],
        };
        let mut names = entry.wanted.clone();
        names.extend(others.iter().copied().map(str::to_owned));
        Some(Search {
            family,
            names,
            wanted: entry.wanted.len(),
        })
    }
    /// Ends a search with the name that has a font.
    pub fn found(&mut self, family: FontFamily, name: Option<String>) {
        let family = self.family(family);
        (family.found, family.is_known) = (name, true);
    }
    /// How cosmic-text finds the font. An unknown family looks like the usual one.
    pub fn of(&self, family: FontFamily) -> cosmic::Family<'_> {
        let found = |family: FontFamily| self.0.get(usize::from(family.0))?.found.as_deref();
        let name = found(family).or_else(|| found(FontFamily::SANS_SERIF));
        name.map_or(cosmic::Family::SansSerif, cosmic::Family::Name)
    }
}

thread_local! {
    /// Fonts that the application added while it runs, for all engines of this thread.
    static ADDED: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
}
/// Adds a font for the engines, which take it before the next frame.
pub(crate) fn add_font(data: Vec<u8>) -> Result<(), super::InvalidFontError> {
    let mut db = Database::new();
    let source = cosmic::fontdb::Source::Binary(std::sync::Arc::new(data.clone()));
    if db.load_font_source(source).is_empty() {
        return Err(super::InvalidFontError);
    }
    ADDED.with_borrow_mut(|all| all.push(data));
    Ok(())
}
/// How many fonts were added.
pub(super) fn added() -> usize {
    ADDED.with_borrow(Vec::len)
}
/// The fonts after the first `known` ones.
pub(super) fn added_after(known: usize) -> Vec<Vec<u8>> {
    ADDED.with_borrow(|all| all[known..].to_vec())
}
