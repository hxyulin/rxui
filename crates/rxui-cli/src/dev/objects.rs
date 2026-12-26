//! Reads the object files of rustc and turns them into a library for the running process.
//!
//! The approach is that of Subsecond in the Dioxus CLI (`build/patch.rs`,
//! <https://github.com/DioxusLabs/dioxus>, MIT OR Apache-2.0): an extra object file
//! defines what the changed crates need from the running process by its address there, and
//! a table leads from old functions to new ones. Unlike it, a patch uses the statics and
//! thread-locals of the running process instead of copies of its own.
//!
//! `format` is the module for the object files and the linker of this system.
use super::{format, wrapper::hash};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    ops::Range,
};

pub(super) type Failure = Box<dyn std::error::Error + Send + Sync>;

/// One object file of rustc.
#[derive(Clone)]
pub(super) struct Object {
    pub(super) name: String,
    pub(super) bytes: Vec<u8>,
}
/// An object file, parsed.
pub(super) struct Contents<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) file: format::File<'a>,
    pub(super) symbols: Vec<Symbol<'a>>,
    pub(super) sections: Vec<Section<'a>>,
}
pub(super) struct Symbol<'a> {
    pub(super) name: &'a str,
    pub(super) place: Place,
    /// Whether other object files can use it.
    pub(super) shared: bool,
    pub(super) address: u64,
    /// Where the next symbol starts, for one that is defined here.
    pub(super) end: u64,
    /// Index into the sections, from 1.
    pub(super) section: usize,
}
/// Where the value of a symbol is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Place {
    Undefined,
    Code,
    /// A static that the program can change.
    Static,
    /// A thread-local, or its descriptor on macOS.
    Thread,
    Other,
}
pub(super) struct Section<'a> {
    pub(super) address: u64,
    pub(super) size: u64,
    /// Empty if the file has no bytes for it.
    pub(super) data: &'a [u8],
    /// Where the bytes are in the file.
    pub(super) offset: usize,
    pub(super) relocations: Vec<Relocation>,
}
/// A reference that the linker fills in.
pub(super) struct Relocation {
    pub(super) address: u64,
    pub(super) kind: u8,
    /// Index into the symbols.
    pub(super) symbol: Option<usize>,
    /// What the linker adds to the address of the symbol.
    pub(super) addend: i64,
    /// Where the relocation itself is in the file.
    pub(super) at: usize,
}
/// Something in the executable or in a loaded patch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Target {
    pub(super) place: Place,
    /// In the file of the executable, or in memory once it has [moved](Self::moved).
    pub(super) address: u64,
    /// Only for a thread-local on Linux, where each library has a block of them: its place
    /// in the block. The address is that of the entry that leads to the block, or 0 for
    /// the executable, whose variables have a place that is relative to the thread itself.
    pub(super) offset: u64,
}
impl Target {
    pub(super) fn new(place: Place, address: u64) -> Self {
        Self {
            place,
            address,
            offset: 0,
        }
    }
    fn moved(self, distance: u64) -> Self {
        if self.place == Place::Thread && self.address == 0 {
            return self;
        }
        Self {
            address: self.address.wrapping_add(distance),
            ..self
        }
    }
}
/// What changed crates use from the running process, by symbol.
pub(super) type Outside<'a> = HashMap<&'a str, Target>;

impl<'a> Contents<'a> {
    pub(super) fn parse(bytes: &'a [u8]) -> Result<Self, Failure> {
        format::parse(bytes)
    }
    pub(super) fn debug_section(&self, name: &str) -> Result<Cow<'a, [u8]>, Failure> {
        format::debug_section(self, name)
    }
    /// Names that the pointers in a range of addresses lead to.
    pub(super) fn targets(&self, range: Range<u64>) -> Vec<&'a str> {
        let mut targets: Vec<_> = self
            .relocations(&range)
            .map(|(offset, info)| (offset, info.kind, self.target(info)))
            .collect();
        targets.sort_unstable();
        targets.into_iter().map(|(_, _, name)| name).collect()
    }
    fn target(&self, relocation: &Relocation) -> &'a str {
        let symbol = relocation.symbol.and_then(|at| self.symbols.get(at));
        symbol.map_or("", |symbol| symbol.name)
    }
    /// The relocations in a range of addresses, with their offsets in it.
    fn relocations(&self, range: &Range<u64>) -> impl Iterator<Item = (u64, &Relocation)> {
        let start = range.start;
        let section = self
            .sections
            .iter()
            .find(|section| (section.address..section.address + section.size).contains(&start));
        let range = range.clone();
        let relocations = section.into_iter().flat_map(|section| &section.relocations);
        relocations.filter_map(move |info| {
            let offset = info.address.checked_sub(range.start);
            Some((offset.filter(|_| info.address < range.end)?, info))
        })
    }
    /// Each reference to a symbol, with its section.
    pub(super) fn links(&self) -> impl Iterator<Item = (usize, usize, &Relocation)> {
        let count = self.symbols.len();
        let sections = self.sections.iter().enumerate();
        sections.flat_map(move |(at, section)| {
            section.relocations.iter().filter_map(move |info| {
                let symbol = info.symbol.filter(|symbol| *symbol < count)?;
                Some((at + 1, symbol, info))
            })
        })
    }
    /// Hashes of the first values of statics, by symbol.
    pub(super) fn initial_values(&self) -> impl Iterator<Item = (&'a str, u64)> {
        self.symbols
            .iter()
            .filter_map(|symbol| Some((format::value_of(symbol)?, self.content(symbol, 0))))
    }
    /// A hash of the bytes of a symbol and of what they point to.
    fn content(&self, symbol: &Symbol<'_>, depth: u32) -> u64 {
        let range = symbol.address..symbol.end;
        // Zeros may come after a value to align the next one.
        let bytes = self.bytes_of(symbol);
        let used = bytes
            .iter()
            .rposition(|byte| *byte != 0)
            .map_or(0, |last| last + 1);
        let mut targets: Vec<_> = self
            .relocations(&range)
            .map(|(offset, info)| {
                let target = info.symbol.and_then(|at| self.symbols.get(at));
                // A constant has no name on Linux.
                let content = target
                    .filter(|target| target.name.is_empty() && depth < 8)
                    .map(|target| self.content(target, depth + 1));
                (offset, info.kind, info.addend, self.target(info), content)
            })
            .collect();
        targets.sort_unstable();
        hash(&(&bytes[..used], targets))
    }
    /// Empty for a static that is all zeros, which has no bytes in the file.
    pub(super) fn bytes_of(&self, symbol: &Symbol<'_>) -> &'a [u8] {
        let section = symbol.section.checked_sub(1);
        let Some(section) = section.and_then(|at| self.sections.get(at)) else {
            return &[];
        };
        let from = section.address;
        let range = (symbol.address - from) as usize..(symbol.end - from) as usize;
        section.data.get(range).unwrap_or_default()
    }
}

/// The symbols of the running executable.
pub(super) struct Running {
    symbols: HashMap<String, Target>,
    /// Functions that `subsecond` can replace.
    entries: Vec<(String, u64)>,
    main: u64,
}
impl Running {
    pub(super) fn read(executable: &[u8]) -> Result<Self, Failure> {
        let mut symbols: HashMap<String, Target> = HashMap::new();
        let mut twice = HashSet::new();
        let mut entries = Vec::new();
        for (name, target) in format::linked(executable)? {
            if is_entry(name) {
                entries.push((name.to_owned(), target.address));
            }
            if target.place != Place::Code
                && symbols.get(name).is_some_and(|known| *known != target)
            {
                twice.insert(name);
            }
            symbols.insert(name.to_owned(), target);
        }
        // Which one a patch means is not known.
        for name in twice {
            symbols.remove(name);
        }
        let main = symbols
            .get(format::MAIN)
            .ok_or("the executable has no `main`")?
            .address;
        Ok(Self {
            symbols,
            entries,
            main,
        })
    }
    /// The file address of `main`.
    pub(super) fn main(&self) -> u64 {
        self.main
    }
    /// Adds the statics that only a loaded patch has, and those that it has `restarted`, so
    /// that the next patch uses them. Also adds the functions that only the patch has and that
    /// `subsecond` can replace, such as those of a new view, and the new functions with the names
    /// of `stale` ones, which nothing replaces any more. `distance` leads from addresses in
    /// the file of the patch to those in the file of the executable.
    pub(super) fn add_patch(
        &mut self,
        patch: &[u8],
        restarted: &[String],
        stale: &HashSet<String>,
        distance: u64,
    ) -> Result<(), Failure> {
        let symbols = format::linked(patch)?;
        self.entries.retain(|(name, _)| !stale.contains(name));
        let known: HashSet<_> = self.entries.iter().map(|(name, _)| name.clone()).collect();
        for (name, target) in symbols {
            let target = target.moved(distance);
            if is_entry(name) && !known.contains(name) {
                self.entries.push((name.to_owned(), target.address));
                self.symbols.insert(name.to_owned(), target);
            } else if is_from_rust(name)
                && matches!(target.place, Place::Static | Place::Thread)
                && (!self.symbols.contains_key(name) || restarted.iter().any(|new| new == name))
            {
                self.symbols.insert(name.to_owned(), target);
            }
        }
        Ok(())
    }
    pub(super) fn has(&self, symbol: &str) -> bool {
        self.symbols.contains_key(symbol)
    }
    /// The functions that `subsecond` can replace.
    pub(super) fn entries(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(name, _)| &**name)
    }
    /// The table that `subsecond` needs to load a patch. It always has `main`, which nothing calls
    /// again, so that the application knows where the patch is. The `stale` functions keep their code.
    pub(super) fn jump_table(
        &self,
        path: &str,
        patch: &[u8],
        stale: &HashSet<String>,
    ) -> Result<Table, Failure> {
        let mut new = HashMap::new();
        for (name, target) in format::linked(patch)? {
            if is_entry(name) || name == format::MAIN {
                new.insert(name, target.address);
            }
        }
        let old = self.entries.iter();
        let old = old.filter(|(name, _)| !stale.contains(name));
        let functions = old.filter_map(|(name, old)| Some((*old, *new.get(&**name)?)));
        let main = (
            self.main,
            *new.get(format::MAIN).ok_or("the patch has no `main`")?,
        );
        Ok(Table {
            library: path.to_owned(),
            functions: std::iter::once(main).chain(functions).collect(),
            main,
        })
    }
}
/// Leads from old functions to those of a patch, by their addresses in the two files.
#[derive(Debug, PartialEq)]
pub(super) struct Table {
    library: String,
    functions: Vec<(u64, u64)>,
    main: (u64, u64),
}
impl Table {
    /// The new function that comes first.
    pub(super) fn first(&self) -> u64 {
        let new = self.functions.iter().map(|(_, new)| *new);
        new.min().unwrap_or(self.main.1)
    }
}
/// The line for the application, which `host/hot_reload.rs` of RXUI reads.
impl std::fmt::Display for Table {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {} ", self.main.0, self.main.1)?;
        for (at, (old, new)) in self.functions.iter().enumerate() {
            let comma = if at == 0 { "" } else { "," };
            write!(f, "{comma}{old}:{new}")?;
        }
        write!(f, " {}", self.library)
    }
}
/// `subsecond::call` looks up only these: `<F as HotFunction<_, _>>::call_it`.
pub(super) fn is_entry(symbol: &str) -> bool {
    symbol.contains("7call_it")
}

/// Objects that are ready for the linker.
pub(super) struct Prepared {
    pub(super) objects: Vec<Object>,
    /// Symbols of statics that do not keep their value.
    pub(super) restarted: Vec<String>,
}

/// Makes the changed crates use the running process. `slide` is the distance between
/// addresses in the executable's file and in memory. `keep` tells which statics can stay.
pub(super) fn prepare(
    objects: &[Object],
    running: &Running,
    slide: u64,
    keep: impl Fn(&str) -> bool,
) -> Result<Prepared, Failure> {
    let parsed = objects.iter().map(|object| Contents::parse(&object.bytes));
    let parsed = parsed.collect::<Result<Vec<_>, Failure>>()?;
    let symbols = || parsed.iter().flat_map(|contents| &contents.symbols);
    let names = |symbols: &mut dyn Iterator<Item = &Symbol<'_>>| -> HashSet<_> {
        symbols.map(|symbol| symbol.name.to_owned()).collect()
    };
    let here = || symbols().filter(|symbol| symbol.place != Place::Undefined);
    let defined = names(&mut here());
    let shared = names(&mut here().filter(|symbol| symbol.shared));

    // Symbols that lead to the running process, defined in the changed crates or not.
    let mut outside = HashMap::new();
    let mut restarted = Vec::new();
    for symbol in symbols() {
        let Some(target) = running.symbols.get(symbol.name) else {
            if symbol.place == Place::Undefined
                && !shared.contains(symbol.name)
                && is_from_rust(symbol.name)
            {
                let name = readable(symbol.name);
                return Err(format!("the running code does not have `{name}`").into());
            }
            // A new one, or one of the system.
            continue;
        };
        match symbol.place {
            Place::Undefined
                if shared.contains(symbol.name) || target.place == Place::Undefined => {}
            Place::Undefined => {
                outside.insert(symbol.name, target.moved(slide));
            }
            Place::Static | Place::Thread if target.place == symbol.place => {
                if keep(symbol.name) {
                    outside.insert(symbol.name, target.moved(slide));
                } else {
                    restarted.push(symbol.name);
                }
            }
            // Memory from the old allocator is freed by new code.
            Place::Code if symbol.name.contains("7___rustc") => {
                outside.insert(symbol.name, target.moved(slide));
            }
            _ => {}
        }
    }
    // Optimized code may use a static in a way that only works inside of one library.
    let mut complete = false;
    while !complete {
        complete = true;
        for contents in &parsed {
            for name in format::unreachable(contents, &outside)? {
                if !defined.contains(name) {
                    return Err(
                        format!("new code cannot reach the static `{}`", readable(name)).into(),
                    );
                }
                if outside.remove(name).is_some() {
                    restarted.push(name);
                    // Others can depend on it.
                    complete = false;
                }
            }
        }
    }
    let (changed, addresses) = format::redirect(&parsed, &outside)?;
    let objects = objects.iter().zip(changed);
    let mut ready: Vec<_> = objects
        .map(|(object, bytes)| Object {
            name: object.name.clone(),
            bytes,
        })
        .collect();
    ready.push(Object {
        name: "running.o".into(),
        bytes: addresses,
    });
    restarted.sort_unstable();
    restarted.dedup();
    Ok(Prepared {
        objects: ready,
        restarted: restarted.into_iter().map(str::to_owned).collect(),
    })
}
/// A symbol as Rust code has it.
pub(super) fn readable(symbol: &str) -> String {
    let name = format::source_name(symbol);
    let symbol = if name.starts_with('_') { name } else { symbol };
    format!("{:#}", rustc_demangle::demangle(symbol))
}
fn is_from_rust(symbol: &str) -> bool {
    let name = format::source_name(symbol);
    name.starts_with("_R") || name.starts_with("_ZN")
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::dev::format::tests::{make, symbol_of};

    /// Symbols as rustc names them, without the underscore of the system.
    pub(in crate::dev) const CALL: &str = "_RNvYNCNvC3app4view0C9subsecond7call_it";
    pub(in crate::dev) const COUNT: &str = "_RNvC3app5COUNT";

    /// Names in an object file, and whether it has them itself.
    pub(in crate::dev) fn names(object: &Object) -> HashMap<String, bool> {
        let contents = Contents::parse(&object.bytes).unwrap();
        let symbols = contents.symbols.iter();
        symbols
            .map(|symbol| (symbol.name.to_owned(), symbol.place != Place::Undefined))
            .collect()
    }

    #[test]
    fn the_jump_table_leads_from_old_view_functions_to_new_ones() {
        let gone = "_RNvYNCNvC3app4gone0C9subsecond7call_it";
        let old = make(
            &[
                ("main", 1, &[]),
                (CALL, 1, &[]),
                (gone, 1, &[]),
                ("x", 1, &[]),
            ],
            None,
        );
        let new = make(
            &[
                ("x", 1, &[]),
                ("y", 1, &[]),
                ("main", 1, &[]),
                (CALL, 1, &[]),
            ],
            None,
        );
        let running = Running::read(&old.bytes).unwrap();
        let none = HashSet::new();
        let table = running.jump_table("/patch", &new.bytes, &none).unwrap();
        assert_eq!(
            (table.to_string().as_str(), table.first()),
            ("0 8 0:8,4:12 /patch", 8)
        );
        let stale = HashSet::from([symbol_of(CALL)]);
        let table = running.jump_table("/patch", &new.bytes, &stale).unwrap();
        assert_eq!(
            (table.to_string().as_str(), table.first()),
            ("0 8 0:8 /patch", 8)
        );
        let empty = make(&[("x", 1, &[])], None);
        assert!(running.jump_table("/patch", &empty.bytes, &none).is_err());
    }
    #[test]
    fn a_patch_uses_functions_and_statics_of_the_running_process() {
        let other = "_RNvC5other3run";
        let old = make(&[("main", 1, &[]), (other, 1, &[])], Some(1));
        let running = Running::read(&old.bytes).unwrap();
        let new = [make(&[("main", 2, &[other, "malloc"])], Some(1))];
        let kept = prepare(&new, &running, 0, |_| true).unwrap();
        assert!(kept.restarted.is_empty());
        let [app, running_code] = &*kept.objects else {
            panic!("expected the crate and the names of the running process");
        };
        let app = names(app);
        // The system has this one.
        assert_eq!(app.get(&symbol_of("malloc")), Some(&false));
        // The other names that the crate needs lead to the running process.
        let running_code = names(running_code);
        let mut used = running_code.keys().filter(|name| !name.is_empty());
        assert!(used.clone().count() > 0);
        assert!(used.all(|name| app.get(name) == Some(&false)));

        let again = prepare(&new, &running, 0, |_| false).unwrap();
        assert_eq!(again.restarted, [symbol_of(COUNT)]);
        let missing = [make(&[("main", 2, &["_RNvC5other4gone"])], None)];
        let error = prepare(&missing, &running, 0, |_| true).err().unwrap();
        assert_eq!(
            error.to_string(),
            "the running code does not have `other::gone`"
        );
    }
    #[test]
    fn statics_and_functions_of_a_patch_are_used_by_the_next_one() {
        let old = make(&[("main", 1, &[]), (CALL, 1, &[])], None);
        let more = "_RNvYNCNvC3app4more0C9subsecond7call_it";
        let patch = make(&[("main", 1, &[]), (CALL, 2, &[]), (more, 1, &[])], Some(5));
        let mut running = Running::read(&old.bytes).unwrap();
        let (name, none) = (symbol_of(COUNT), HashSet::new());
        assert!(!running.has(&name));
        let linked = format::linked(&patch.bytes).unwrap();
        let (_, count) = linked.iter().find(|(symbol, _)| *symbol == name).unwrap();
        let first = count.address + 1000;
        running.add_patch(&patch.bytes, &[], &none, 1000).unwrap();
        let mut entries = [(symbol_of(CALL), 4), (symbol_of(more), 1008)];
        assert_eq!(running.entries, entries);
        assert_eq!(running.symbols[&name], Target::new(Place::Static, first));
        running.add_patch(&patch.bytes, &[], &none, 2000).unwrap();
        assert_eq!(running.entries, entries);
        assert_eq!(running.symbols[&name].address, first);
        running
            .add_patch(&patch.bytes, std::slice::from_ref(&name), &none, 2000)
            .unwrap();
        assert_eq!(running.symbols[&name].address, first + 1000);
        // Nothing replaces the old function any more, but the new one with its name.
        let stale = HashSet::from([symbol_of(more)]);
        running.add_patch(&patch.bytes, &[], &stale, 3000).unwrap();
        entries[1].1 = 3008;
        assert_eq!(running.entries, entries);
    }
}
