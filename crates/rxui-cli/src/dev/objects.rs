//! Reads the object files of rustc and turns them into a library for the running process.
//!
//! The approach is that of Subsecond in the Dioxus CLI (`build/patch.rs`,
//! <https://github.com/DioxusLabs/dioxus>, MIT OR Apache-2.0): an extra object file
//! defines what the changed crates need from the running process by its address there, and
//! a table leads from old functions to new ones. Unlike it, a patch uses the statics and
//! thread-locals of the running process instead of copies of its own.
use super::wrapper::hash;
use object::{
    LittleEndian, Object as _, ObjectSection as _, ObjectSymbol as _, SymbolFlags, SymbolKind,
    SymbolScope,
    macho::{
        self, ARM64_RELOC_ADDEND, ARM64_RELOC_GOT_LOAD_PAGE21, ARM64_RELOC_GOT_LOAD_PAGEOFF12,
        ARM64_RELOC_PAGE21, ARM64_RELOC_PAGEOFF12, ARM64_RELOC_POINTER_TO_GOT,
        ARM64_RELOC_TLVP_LOAD_PAGE21, ARM64_RELOC_TLVP_LOAD_PAGEOFF12, ARM64_RELOC_UNSIGNED,
        Nlist64, PLATFORM_MACOS, RelocationInfo, Section64,
    },
    read::macho::MachOFile64,
    write,
};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

pub(super) type Failure = Box<dyn std::error::Error + Send + Sync>;
type File<'a> = MachOFile64<'a, LittleEndian>;

/// One object file of rustc.
#[derive(Clone)]
pub(super) struct Object {
    pub(super) name: String,
    pub(super) bytes: Vec<u8>,
}
/// An object file, parsed.
pub(super) struct Contents<'a> {
    bytes: &'a [u8],
    file: File<'a>,
    pub(super) symbols: Vec<Symbol<'a>>,
    sections: Vec<Section<'a>>,
}
pub(super) struct Symbol<'a> {
    pub(super) name: &'a str,
    pub(super) place: Place,
    /// Whether other object files can use it.
    pub(super) shared: bool,
    pub(super) address: u64,
    /// Where the next symbol starts, for one that is defined here.
    end: u64,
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
    /// The descriptor of a thread-local.
    Thread,
    Other,
}
struct Section<'a> {
    raw: &'a Section64<LittleEndian>,
    data: &'a [u8],
    relocations: Vec<(RelocationInfo, usize)>,
}
impl<'a> Contents<'a> {
    pub(super) fn parse(bytes: &'a [u8]) -> Result<Self, Failure> {
        let file = File::parse(bytes)?;
        // References point into the bytes, which tells where to change them.
        let place = |reference: *const u8| reference.addr() - bytes.as_ptr().addr();
        let mut sections = Vec::new();
        for section in file.sections() {
            let raw = section.macho_section();
            let relocations = section.macho_relocations()?.iter();
            sections.push(Section {
                raw,
                data: section.data()?,
                relocations: relocations
                    .map(|raw| {
                        (
                            raw.info(LittleEndian),
                            place(std::ptr::from_ref(raw).cast()),
                        )
                    })
                    .collect(),
            });
        }
        let mut symbols: Vec<_> = file
            .symbols()
            .map(|symbol| Symbol {
                name: symbol.name().unwrap_or_default(),
                place: place_of(&file, &symbol),
                shared: symbol.is_global(),
                address: symbol.address(),
                end: 0,
                section: symbol.section_index().map_or(0, |section| section.0),
            })
            .collect();
        // Relocations refer to symbols by their place in the table.
        if file
            .symbols()
            .enumerate()
            .any(|(at, symbol)| at != symbol.index().0)
        {
            return Err("an object file has an unexpected symbol table".into());
        }
        let mut starts: HashMap<usize, Vec<u64>> = HashMap::new();
        for symbol in &symbols {
            starts
                .entry(symbol.section)
                .or_default()
                .push(symbol.address);
        }
        starts
            .values_mut()
            .for_each(|starts| starts.sort_unstable());
        for symbol in &mut symbols {
            let Some(section) = symbol
                .section
                .checked_sub(1)
                .and_then(|at| sections.get(at))
            else {
                continue;
            };
            let starts = &starts[&symbol.section];
            let next = starts.partition_point(|start| *start <= symbol.address);
            let raw = section.raw;
            let last = raw.addr.get(LittleEndian) + raw.size.get(LittleEndian);
            symbol.end = starts.get(next).copied().unwrap_or(last);
        }
        Ok(Self {
            bytes,
            file,
            symbols,
            sections,
        })
    }
    pub(super) fn debug_section(&self, name: &str) -> &'a [u8] {
        let section = self.file.section_by_name(name);
        section
            .and_then(|section| section.data().ok())
            .unwrap_or_default()
    }
    /// Names that the pointers in a range of addresses lead to.
    pub(super) fn targets(&self, range: Range<u64>) -> Vec<&'a str> {
        let mut targets: Vec<_> = self.relocations(&range).collect();
        targets.sort_unstable();
        targets.into_iter().map(|(_, _, name)| name).collect()
    }
    /// Offset in the range, kind and target.
    fn relocations(&self, range: &Range<u64>) -> impl Iterator<Item = (u64, u8, &'a str)> {
        let start = range.start;
        let section = self.sections.iter().find(|section| {
            let from = section.raw.addr.get(LittleEndian);
            (from..from + section.raw.size.get(LittleEndian)).contains(&start)
        });
        let range = range.clone();
        section.into_iter().flat_map(move |section| {
            let from = section.raw.addr.get(LittleEndian);
            let range = range.clone();
            section.relocations.iter().filter_map(move |(info, _)| {
                let address = from + u64::from(info.r_address);
                let offset = address
                    .checked_sub(range.start)
                    .filter(|_| address < range.end)?;
                let target = info
                    .r_extern
                    .then(|| self.symbols.get(info.r_symbolnum as usize));
                Some((
                    offset,
                    info.r_type.0,
                    target.flatten().map_or("", |symbol| symbol.name),
                ))
            })
        })
    }
    /// Each reference to a symbol: section, address, kind and symbol.
    pub(super) fn links(&self) -> impl Iterator<Item = (usize, u64, u8, usize)> {
        let count = self.symbols.len();
        let sections = self.sections.iter().enumerate();
        sections.flat_map(move |(at, section)| {
            let from = section.raw.addr.get(LittleEndian);
            let relocations = section.relocations.iter();
            relocations.filter_map(move |(info, _)| {
                let symbol = info.r_symbolnum as usize;
                let address = from + u64::from(info.r_address);
                (info.r_extern && symbol < count).then_some((
                    at + 1,
                    address,
                    info.r_type.0,
                    symbol,
                ))
            })
        })
    }
    /// Hashes of the first values of statics, by symbol.
    pub(super) fn initial_values(&self) -> impl Iterator<Item = (&'a str, u64)> {
        self.symbols.iter().filter_map(|symbol| {
            // The value of a thread-local has a symbol of its own.
            let name = symbol.name.strip_suffix(THREAD_VALUE);
            (name.is_some() || symbol.place == Place::Static)
                .then(|| (name.unwrap_or(symbol.name), self.content(symbol)))
        })
    }
    /// A hash of the bytes of a symbol and of what they point to.
    fn content(&self, symbol: &Symbol<'_>) -> u64 {
        let range = symbol.address..symbol.end;
        // Zeros may come after a value to align the next one.
        let bytes = self.bytes_of(symbol);
        let used = bytes
            .iter()
            .rposition(|byte| *byte != 0)
            .map_or(0, |last| last + 1);
        let mut targets: Vec<_> = self.relocations(&range).collect();
        targets.sort_unstable();
        hash(&(&bytes[..used], targets))
    }
    /// Empty for a static that is all zeros, which has no bytes in the file.
    pub(super) fn bytes_of(&self, symbol: &Symbol<'_>) -> &'a [u8] {
        let section = symbol.section.checked_sub(1);
        let Some(section) = section.and_then(|at| self.sections.get(at)) else {
            return &[];
        };
        let from = section.raw.addr.get(LittleEndian);
        let range = (symbol.address - from) as usize..(symbol.end - from) as usize;
        section.data.get(range).unwrap_or_default()
    }
}
const THREAD_VALUE: &str = "$tlv$init";

fn place_of<'a>(file: &File<'a>, symbol: &impl object::ObjectSymbol<'a>) -> Place {
    if symbol.is_undefined() {
        return Place::Undefined;
    }
    let section = symbol
        .section_index()
        .and_then(|index| file.section_by_index(index).ok());
    let name = section.as_ref().and_then(|section| section.name().ok());
    match name {
        Some("__thread_vars") => Place::Thread,
        Some("__data" | "__bss" | "__common") => Place::Static,
        _ if symbol.kind() == SymbolKind::Text => Place::Code,
        _ => Place::Other,
    }
}

/// The symbols of the running executable.
pub(super) struct Running {
    symbols: HashMap<String, (u64, Place)>,
    /// Functions that `subsecond` can replace.
    entries: Vec<(String, u64)>,
    main: u64,
}
impl Running {
    pub(super) fn read(executable: &[u8]) -> Result<Self, Failure> {
        let file = File::parse(executable)?;
        let mut symbols = HashMap::new();
        let mut twice = HashSet::new();
        let mut entries = Vec::new();
        for symbol in file.symbols() {
            let (name, place) = (symbol.name()?, place_of(&file, &symbol));
            if name.starts_with("GCC_except_table") || name.starts_with("l_") {
                continue;
            }
            if is_entry(name) {
                entries.push((name.to_owned(), symbol.address()));
            }
            let value = (symbol.address(), place);
            if place != Place::Code && symbols.get(name).is_some_and(|known| *known != value) {
                twice.insert(name);
            }
            symbols.insert(name.to_owned(), value);
        }
        // Which one a patch means is not known.
        for name in twice {
            symbols.remove(name);
        }
        let main = symbols
            .get("_main")
            .ok_or("the executable has no `main`")?
            .0;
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
    /// that the next patch uses them. `first` is where the first entry is, as an address
    /// in the file of the executable.
    pub(super) fn add_statics(
        &mut self,
        patch: &[u8],
        restarted: &[String],
        first: u64,
    ) -> Result<(), Failure> {
        let file = File::parse(patch)?;
        let known: HashSet<_> = self.entries.iter().map(|(name, _)| &**name).collect();
        let entries = file.symbols();
        let entries = entries.filter(|symbol| symbol.name().is_ok_and(|name| known.contains(name)));
        let Some(start) = entries.map(|symbol| symbol.address()).min() else {
            return Ok(());
        };
        for symbol in file.symbols() {
            let (name, place) = (symbol.name()?, place_of(&file, &symbol));
            if is_from_rust(name)
                && matches!(place, Place::Static | Place::Thread)
                && (!self.symbols.contains_key(name) || restarted.iter().any(|new| new == name))
            {
                let address = symbol.address().wrapping_sub(start).wrapping_add(first);
                self.symbols.insert(name.to_owned(), (address, place));
            }
        }
        Ok(())
    }
    pub(super) fn has(&self, symbol: &str) -> bool {
        self.symbols.contains_key(symbol)
    }
    /// The table that `subsecond` needs to load a patch.
    pub(super) fn jump_table(
        &self,
        path: &str,
        patch: &[u8],
    ) -> Result<serde_json::Value, Failure> {
        let file = File::parse(patch)?;
        let mut new = HashMap::new();
        for symbol in file.symbols() {
            let name = symbol.name()?;
            if is_entry(name) || name == "_main" {
                new.insert(name, symbol.address());
            }
        }
        let old = self.entries.iter();
        let map =
            old.filter_map(|(name, old)| Some((old.to_string(), (*new.get(&**name)?).into())));
        Ok(serde_json::json!({
            "lib": path,
            "map": map.collect::<serde_json::Map<_, _>>(),
            "aslr_reference": self.main,
            "new_base_address": new.get("_main").ok_or("the patch has no `main`")?,
            "ifunc_count": 0,
        }))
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
        let Some((address, place)) = running.symbols.get(symbol.name).copied() else {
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
            Place::Undefined if shared.contains(symbol.name) || place == Place::Undefined => {}
            Place::Undefined => {
                outside.insert(symbol.name, (address.wrapping_add(slide), place));
            }
            Place::Static | Place::Thread if place == symbol.place => {
                if keep(symbol.name) {
                    outside.insert(symbol.name, (address.wrapping_add(slide), place));
                } else {
                    restarted.push(symbol.name);
                }
            }
            // Memory from the old allocator is freed by new code.
            Place::Code if symbol.name.contains("7___rustc") => {
                outside.insert(symbol.name, (address.wrapping_add(slide), place));
            }
            _ => {}
        }
    }
    // Optimized code may use a static in a way that only works inside of one library.
    for contents in &parsed {
        for name in contents.unreachable(&outside) {
            if !defined.contains(name) {
                return Err(
                    format!("new code cannot reach the static `{}`", readable(name)).into(),
                );
            }
            if outside.remove(name).is_some() {
                restarted.push(name);
            }
        }
    }
    let mut ready = Vec::new();
    for (object, contents) in objects.iter().zip(&parsed) {
        ready.push(Object {
            name: object.name.clone(),
            bytes: contents.redirect(&outside),
        });
    }
    ready.push(Object {
        name: "running.o".into(),
        bytes: addresses(&outside)?,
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
    // The system adds an underscore.
    let symbol = symbol.strip_prefix("__").map_or(symbol, |_| &symbol[1..]);
    format!("{:#}", rustc_demangle::demangle(symbol))
}
fn is_from_rust(symbol: &str) -> bool {
    symbol.starts_with("__R") || symbol.starts_with("__ZN")
}

type Outside<'a> = HashMap<&'a str, (u64, Place)>;
/// `add xD, xN, #0`, without the registers.
const ADD: u32 = 0x9100_0000;
/// `ldr xD, [xN]`, without the registers.
const LOAD: u32 = 0xf940_0000;
const REGISTERS: u32 = 0x3ff;

impl<'a> Contents<'a> {
    /// The relocations that lead to data of the running process: the section, the
    /// relocation before it, itself, and its place in the file.
    fn outside_data<'s>(
        &'s self,
        outside: &'s Outside<'_>,
    ) -> impl Iterator<Item = (&'s Section<'a>, Option<u8>, RelocationInfo, usize)> {
        self.sections.iter().flat_map(move |section| {
            let before = section
                .relocations
                .iter()
                .map(|(info, _)| Some(info.r_type.0));
            let relocations = section
                .relocations
                .iter()
                .zip([None].into_iter().chain(before));
            relocations.filter_map(move |((info, at), before)| {
                let symbol = self.symbols.get(info.r_symbolnum as usize)?;
                let (_, place) = outside.get(symbol.name)?;
                (info.r_extern && *place != Place::Code).then_some((section, before, *info, *at))
            })
        })
    }
    fn instruction(section: &Section<'_>, info: RelocationInfo) -> Option<u32> {
        let at = info.r_address as usize;
        let bytes = section.data.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    }
    /// Statics whose address cannot come from a table of pointers everywhere.
    fn unreachable(&self, outside: &Outside<'_>) -> Vec<&'a str> {
        let relocations = self.outside_data(outside);
        let bad = relocations.filter(|(section, before, info, _)| {
            let is_add =
                || Self::instruction(section, *info).is_some_and(|code| code & !REGISTERS == ADD);
            let kind = info.r_type;
            *before == Some(ARM64_RELOC_ADDEND.0)
                || !(kind == ARM64_RELOC_PAGE21
                    || kind == ARM64_RELOC_PAGEOFF12 && is_add()
                    || kind == ARM64_RELOC_GOT_LOAD_PAGE21
                    || kind == ARM64_RELOC_GOT_LOAD_PAGEOFF12
                    || kind == ARM64_RELOC_POINTER_TO_GOT
                    || kind == ARM64_RELOC_TLVP_LOAD_PAGE21
                    || kind == ARM64_RELOC_TLVP_LOAD_PAGEOFF12
                    || kind == ARM64_RELOC_UNSIGNED)
        });
        bad.map(|(_, _, info, _)| self.symbols[info.r_symbolnum as usize].name)
            .collect()
    }
    /// The bytes of this file, which now uses these symbols of the running process under
    /// their [`alias`], and reaches data through a table of pointers. Direct access only
    /// spans 4 GiB, and a patch does not know its distance from the executable when it is
    /// linked. Definitions of the symbols stay in the file, without a use.
    fn redirect(&self, outside: &Outside<'_>) -> Vec<u8> {
        let mut bytes = self.bytes.to_vec();
        for (section, _, info, at) in self.outside_data(outside) {
            let kind = match info.r_type {
                ARM64_RELOC_PAGE21 | ARM64_RELOC_TLVP_LOAD_PAGE21 => ARM64_RELOC_GOT_LOAD_PAGE21,
                ARM64_RELOC_PAGEOFF12 | ARM64_RELOC_TLVP_LOAD_PAGEOFF12 => {
                    ARM64_RELOC_GOT_LOAD_PAGEOFF12
                }
                kind => kind,
            };
            // The kind is in the last four bits.
            bytes[at + 7] = bytes[at + 7] & 0x0f | kind.0 << 4;
            if info.r_type == ARM64_RELOC_PAGEOFF12
                && let Some(code) = Self::instruction(section, info)
            {
                let at = section.raw.offset.get(LittleEndian) as usize + info.r_address as usize;
                let load = LOAD | code & REGISTERS;
                bytes[at..at + 4].copy_from_slice(&load.to_le_bytes());
            }
        }
        self.use_aliases(outside, &mut bytes);
        // Code that runs when a library loads has already run for this process.
        for section in &self.sections {
            if section.raw.sectname.starts_with(b"__mod_init_func") {
                let at = std::ptr::from_ref(section.raw).addr() - self.bytes.as_ptr().addr();
                bytes[at..at + 16].copy_from_slice(b"__rxui_init\0\0\0\0\0");
                // The kind of section is in the first byte of the flags.
                bytes[at + 64] = 0;
            }
        }
        bytes
    }
    /// Renames undefined symbols. For the defined ones, adds undefined symbols and makes the
    /// relocations lead to them. They go to the end of the symbol table, where undefined
    /// symbols belong.
    fn use_aliases(&self, outside: &Outside<'_>, bytes: &mut Vec<u8>) {
        let mut renamed = Vec::new();
        let mut added = Vec::new();
        let mut numbers = HashMap::new();
        for (number, symbol) in self.symbols.iter().enumerate() {
            if !outside.contains_key(symbol.name) {
                continue;
            }
            if symbol.place == Place::Undefined {
                renamed.push((number, alias(symbol.name)));
            } else {
                numbers.insert(number as u32, (self.symbols.len() + added.len()) as u32);
                added.push(alias(symbol.name));
            }
        }
        for (info, at) in self
            .sections
            .iter()
            .flat_map(|section| &section.relocations)
        {
            if let Some(number) = numbers.get(&info.r_symbolnum).filter(|_| info.r_extern) {
                // Three bytes, before the one with the kind.
                bytes[at + 4..at + 7].copy_from_slice(&number.to_le_bytes()[..3]);
            }
        }
        let field = |bytes: &[u8], at: usize| -> u32 {
            u32::from_le_bytes(std::array::from_fn(|byte| bytes[at + byte]))
        };
        let set = |bytes: &mut [u8], at: usize, value: usize| {
            bytes[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
        };
        // The load commands follow the header of 32 bytes, which has their number.
        let mut at = 32;
        for _ in 0..field(bytes, 16) {
            let (command, size) = (field(bytes, at), field(bytes, at + 4) as usize);
            if command == macho::LC_SYMTAB.0 {
                let [symbols, count, strings, length] =
                    [8, 12, 16, 20].map(|offset| field(bytes, at + offset) as usize);
                let entry = size_of::<Nlist64<LittleEndian>>();
                let mut table = bytes[symbols..symbols + count * entry].to_vec();
                let mut names = bytes[strings..strings + length].to_vec();
                let mut add_name = |name: &str| {
                    let start = names.len();
                    names.extend(name.as_bytes());
                    names.push(0);
                    start
                };
                for (number, name) in &renamed {
                    set(&mut table, number * entry, add_name(name));
                }
                for name in &added {
                    table.extend((add_name(name) as u32).to_le_bytes());
                    // Undefined and external, without a section, flags and a value.
                    table.extend([1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
                }
                bytes.resize(bytes.len().next_multiple_of(8), 0);
                let start = bytes.len();
                set(bytes, at + 8, start);
                set(bytes, at + 12, count + added.len());
                set(bytes, at + 16, start + table.len());
                set(bytes, at + 20, names.len());
                bytes.extend(table);
                bytes.extend(names);
            } else if command == macho::LC_DYSYMTAB.0 {
                // The number of undefined symbols.
                let count = field(bytes, at + 28) as usize;
                set(bytes, at + 28, count + added.len());
            }
            at += size;
        }
    }
}
/// The name of something in the running process, for which a changed crate can have a
/// definition of its own.
fn alias(symbol: &str) -> String {
    format!("{symbol}$running")
}

/// An object file that defines each symbol by its address in the running process.
fn addresses(outside: &Outside<'_>) -> Result<Vec<u8>, Failure> {
    let mut file = write::Object::new(
        object::BinaryFormat::MachO,
        object::Architecture::Aarch64,
        object::Endianness::Little,
    );
    file.set_mangling(write::Mangling::None);
    let mut version = write::MachOBuildVersion::default();
    version.platform = PLATFORM_MACOS;
    version.minos = macho::Version(11 << 16);
    version.sdk = macho::Version(11 << 16);
    file.set_macho_build_version(version);
    let text = file.section_id(write::StandardSection::Text);
    let mut outside: Vec<_> = outside.iter().collect();
    outside.sort_unstable_by_key(|(name, _)| **name);
    for (name, (address, place)) in outside {
        let (value, kind, section) = if *place == Place::Code {
            let offset = file.append_section_data(text, &jump(*address), 4);
            (
                offset,
                SymbolKind::Text,
                write::SymbolSection::Section(text),
            )
        } else {
            (*address, SymbolKind::Data, write::SymbolSection::Absolute)
        };
        file.add_symbol(write::Symbol {
            name: alias(name).into_bytes(),
            value,
            size: 0,
            kind,
            scope: SymbolScope::Linkage,
            weak: false,
            section,
            flags: SymbolFlags::None,
        });
    }
    Ok(file.write()?)
}
/// Code that jumps to an address, by way of a register that calls may overwrite.
fn jump(address: u64) -> Vec<u8> {
    let part = |shift: u32| (address >> shift) as u32 & 0xffff;
    let code = [
        0xd280_0010 | part(0) << 5,  // movz x16, #part
        0xf2a0_0010 | part(16) << 5, // movk x16, #part, lsl #16
        0xf2c0_0010 | part(32) << 5, // movk x16, #part, lsl #32
        0xf2e0_0010 | part(48) << 5, // movk x16, #part, lsl #48
        0xd61f_0200,                 // br x16
    ];
    code.into_iter().flat_map(u32::to_le_bytes).collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use object::{
        Architecture, BinaryFormat, Endianness, RelocationFlags, SectionKind,
        write::{Object as File, Relocation, StandardSection, Symbol, SymbolSection},
    };

    /// Symbols as rustc names them, without the underscore of the system.
    pub(in crate::dev) const CALL: &str = "_RNvYNCNvC3app4view0C9subsecond7call_it";
    const COUNT: &str = "_RNvC3app5COUNT";

    /// An object file with functions that call others, and a static with a value.
    pub(in crate::dev) fn make(functions: &[(&str, u32, &[&str])], count: Option<u64>) -> Object {
        let mut file = File::new(
            BinaryFormat::MachO,
            Architecture::Aarch64,
            Endianness::Little,
        );
        file.set_subsections_via_symbols();
        let mut symbols = HashMap::new();
        let mut symbol = |file: &mut File<'_>, name: &str, kind, section| {
            *symbols.entry(name.to_owned()).or_insert_with(|| {
                file.add_symbol(Symbol {
                    name: name.into(),
                    value: 0,
                    size: 0,
                    kind,
                    scope: SymbolScope::Dynamic,
                    weak: false,
                    section,
                    flags: SymbolFlags::None,
                })
            })
        };
        let undefined = SymbolSection::Undefined;
        let text = file.section_id(StandardSection::Text);
        for (name, code, calls) in functions {
            let id = symbol(&mut file, name, SymbolKind::Text, undefined);
            // A branch for each call, then the rest.
            let mut bytes = 0x9400_0000_u32.to_le_bytes().repeat(calls.len());
            bytes.extend(code.to_le_bytes());
            let start = file.add_symbol_data(id, text, &bytes, 4);
            for (at, call) in calls.iter().enumerate() {
                let to = symbol(&mut file, call, SymbolKind::Text, undefined);
                let relocation = Relocation {
                    offset: start + at as u64 * 4,
                    symbol: to,
                    addend: 0,
                    flags: RelocationFlags::MachO {
                        r_type: macho::ARM64_RELOC_BRANCH26,
                        r_pcrel: true,
                        r_length: 2,
                    },
                };
                file.add_relocation(text, relocation).unwrap();
            }
        }
        if let Some(count) = count {
            let id = symbol(&mut file, COUNT, SymbolKind::Data, undefined);
            let data = file.add_section(b"__DATA".into(), b"__data".into(), SectionKind::Data);
            file.add_symbol_data(id, data, &count.to_le_bytes(), 8);
        }
        Object {
            name: "app.o".into(),
            bytes: file.write().unwrap(),
        }
    }
    /// Names in an object file, and whether it has them itself.
    fn names(object: &Object) -> HashMap<String, bool> {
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
        let table = running.jump_table("/patch", &new.bytes).unwrap();
        assert_eq!(table["map"], serde_json::json!({"4": 12}));
        assert_eq!(
            (&table["aslr_reference"], &table["new_base_address"]),
            (&0.into(), &8.into())
        );
        assert_eq!(table["lib"], "/patch");
        let empty = make(&[("x", 1, &[])], None);
        assert!(running.jump_table("/patch", &empty.bytes).is_err());
    }
    #[test]
    fn a_patch_uses_functions_and_statics_of_the_running_process() {
        let other = "_RNvC5other3run";
        let old = make(&[("main", 1, &[]), (other, 1, &[])], Some(1));
        let running = Running::read(&old.bytes).unwrap();
        let new = [make(&[("main", 2, &[other, "malloc"])], Some(1))];
        let kept = prepare(&new, &running, 0, |_| true).unwrap();
        assert!(kept.restarted.is_empty());
        let [app, aliases] = &*kept.objects else {
            panic!("expected the crate and the names of the running process");
        };
        let app = names(app);
        assert_eq!(app.get("__RNvC5other3run$running"), Some(&false));
        // The system has this one.
        assert_eq!(app.get("_malloc"), Some(&false));
        let aliases = names(aliases);
        for name in [other, COUNT] {
            assert_eq!(aliases.get(&format!("_{name}$running")), Some(&true));
        }

        let again = prepare(&new, &running, 0, |_| false).unwrap();
        assert_eq!(again.restarted, [format!("_{COUNT}")]);
        let missing = [make(&[("main", 2, &["_RNvC5other4gone"])], None)];
        let error = prepare(&missing, &running, 0, |_| true).err().unwrap();
        assert_eq!(
            error.to_string(),
            "the running code does not have `other::gone`"
        );
    }
    #[test]
    fn statics_of_a_patch_are_used_by_the_next_one() {
        let old = make(&[("main", 1, &[]), (CALL, 1, &[])], None);
        let patch = make(&[("main", 1, &[]), (CALL, 2, &[])], Some(5));
        let mut running = Running::read(&old.bytes).unwrap();
        let name = format!("_{COUNT}");
        assert!(!running.has(&name));
        // The entry is at 4 in the patch, and the static at 8.
        running.add_statics(&patch.bytes, &[], 1004).unwrap();
        assert_eq!(running.symbols[&name], (1008, Place::Static));
        running.add_statics(&patch.bytes, &[], 2004).unwrap();
        assert_eq!(running.symbols[&name].0, 1008);
        running
            .add_statics(&patch.bytes, std::slice::from_ref(&name), 2004)
            .unwrap();
        assert_eq!(running.symbols[&name].0, 2008);
    }
}
