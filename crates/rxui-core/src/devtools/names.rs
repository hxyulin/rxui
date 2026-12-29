//! The names that code gives its values, read from the source files.
use crate::record::Site;
use rustc_hash::FxHashMap;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};

type Lines = Rc<Vec<String>>;
thread_local! {
    static FILES: RefCell<FxHashMap<&'static str, Option<Lines>>> = RefCell::default();
}
/// A place as output shows it, without the column: `src/link.rs:88`. The user cannot change code of
/// RXUI, so only its file counts.
pub(crate) fn place(site: Site) -> String {
    let at = site.location();
    if is_standard(site) {
        return "the standard library".to_owned();
    }
    if is_internal(site) {
        let name = Path::new(at.file()).file_name().unwrap_or_default();
        return format!("{}:{} of RXUI", name.display(), at.line());
    }
    format!("{}:{}", at.file(), at.line())
}
/// The standard library called a function, such as for `collect()`.
pub(crate) fn is_standard(site: Site) -> bool {
    let file = site.location().file();
    file.contains("/library/") && (file.contains("rustlib") || file.starts_with("/rustc/"))
}
/// Whether RXUI itself wrote it: the core, or a ready-made control.
pub(crate) fn is_internal(site: Site) -> bool {
    let own = file!();
    let Some(core) = own
        .strip_suffix("devtools/names.rs")
        .or_else(|| own.strip_suffix(r"devtools\names.rs"))
    else {
        return false;
    };
    let file = site.location().file();
    // The controls are in the crate beside this one.
    let controls = core
        .rfind("rxui-core")
        .map(|at| format!("{}rxui{}", &core[..at], &core[at + "rxui-core".len()..]));
    (file.starts_with(core) || controls.is_some_and(|controls| file.starts_with(&controls)))
        && !file.contains("tests")
}
/// What the code at a place calls the value that it makes: a field, a variable or nothing.
pub(crate) fn made(site: Site) -> Option<String> {
    let line = line(site)?;
    let start = line.get(..site.location().column() as usize - 1)?;
    name_before(start)
}
/// What the code at a place calls the value that it sets.
pub(crate) fn set(site: Site) -> Option<String> {
    let line = line(site)?;
    // The place is that of the method.
    let start = line.get(..site.location().column() as usize - 1)?;
    let start = start.trim_end().strip_suffix('.')?;
    last_name(start.trim_end_matches("()"))
}
fn line(site: Site) -> Option<String> {
    let at = site.location();
    let lines = FILES.with_borrow_mut(|files| {
        let file = files.entry(at.file());
        file.or_insert_with(|| read(Path::new(at.file()))).clone()
    })?;
    lines.get(at.line() as usize - 1).cloned()
}
/// The path is relative to the workspace, and the program can run anywhere in it.
fn read(file: &Path) -> Option<Lines> {
    let places = [std::env::current_dir().ok(), std::env::current_exe().ok()];
    let parents = places.iter().flatten().flat_map(|place| place.ancestors());
    let paths = std::iter::once(PathBuf::from(file)).chain(parents.map(|dir| dir.join(file)));
    let text = paths
        .take(32)
        .find_map(|path| std::fs::read_to_string(path).ok())?;
    Some(Rc::new(text.lines().map(str::to_owned).collect()))
}
/// `speed` in `speed: Value::new(`, `let speed = ` and `let speed: Value<f32> = `.
fn name_before(start: &str) -> Option<String> {
    let start = start.trim_end();
    if let Some(field) = start.strip_suffix(':') {
        return last_name(field);
    }
    let start = start.strip_suffix('=')?;
    let start = match start.split_once("let ") {
        Some((_, rest)) => rest.split(':').next()?,
        None => start,
    };
    last_name(start)
}
fn last_name(text: &str) -> Option<String> {
    let text = text.trim_end();
    let is_part = |c: char| c.is_alphanumeric() || c == '_';
    let start = text.rfind(|c| !is_part(c)).map_or(0, |at| {
        at + text[at..].chars().next().map_or(1, char::len_utf8)
    });
    let name = &text[start..];
    let is_name = name.chars().next().is_some_and(|c| !c.is_numeric()) && name != "self";
    is_name.then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_fields_and_variables() {
        let name = |text| name_before(text);
        assert_eq!(name("            speed: ").as_deref(), Some("speed"));
        assert_eq!(name("    let speed = ").as_deref(), Some("speed"));
        assert_eq!(name("  let mut a: Value<f32> = ").as_deref(), Some("a"));
        assert_eq!(name("  this.rows = ").as_deref(), Some("rows"));
        assert_eq!(name("    Self("), None);
        assert_eq!(last_name("this.link.voltage").as_deref(), Some("voltage"));
        assert_eq!(last_name("self.0"), None);
    }
    #[test]
    fn the_place_of_a_change_gives_the_name() {
        struct Setter;
        impl Setter {
            #[track_caller]
            fn set(&self) -> Site {
                Site::here()
            }
        }
        let speed = Setter;
        assert_eq!(set(speed.set()).as_deref(), Some("speed"));
        let made_here = Site::here();
        assert_eq!(made(made_here).as_deref(), Some("made_here"));
        assert!(is_internal(made_here));
    }
}
