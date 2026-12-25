//! Which installed or loaded font a [`FontFamily`] stands for.
use super::cosmic::{self, fontdb::Database};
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
}
/// The families by their numbers.
#[derive(Debug, Default)]
pub(super) struct Families(Vec<Family>);
impl Families {
    pub fn set(&mut self, family: FontFamily, names: Vec<String>, fonts: &Database) {
        let at = usize::from(family.0);
        if self.0.len() <= at {
            self.0.resize_with(at + 1, Family::default);
        }
        self.0[at].wanted = names;
        self.find(fonts);
    }
    /// Looks for the families again, because there are other fonts.
    pub fn find(&mut self, fonts: &Database) {
        let least = usize::from(FontFamily::MONOSPACE.0) + 1;
        if self.0.len() < least {
            self.0.resize_with(least, Family::default);
        }
        let first = |mut names: &mut dyn Iterator<Item = &str>| {
            let known = |name: &&str| {
                let mut all = fonts.faces().flat_map(|face| &face.families);
                all.any(|(family, _)| family == name)
            };
            (&mut names).find(known).map(str::to_owned)
        };
        for (at, family) in self.0.iter_mut().enumerate() {
            let wanted = family.wanted.iter().map(String::as_str);
            let others: &[&str] = match FontFamily(at as u16) {
                FontFamily::SANS_SERIF => SANS_SERIF,
                FontFamily::MONOSPACE => MONOSPACE,
                _ => &[],
            };
            family.found = first(&mut wanted.chain(others.iter().copied()));
        }
        // The search for the generic family compares all fonts for each word, so it needs a name.
        let mono = &mut self.0[usize::from(FontFamily::MONOSPACE.0)];
        if mono.found.is_none() {
            let face = fonts.faces().find(|face| face.monospaced);
            let name = face.and_then(|face| face.families.first());
            mono.found = name.map(|(name, _)| name.clone());
        }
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
