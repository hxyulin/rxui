//! Object files, libraries and the linker on macOS on Apple silicon.
use super::objects::{Contents, Failure, Outside, Place, Relocation, Section, Symbol, Target};
use object::{
    LittleEndian, Object as _, ObjectSection as _, ObjectSymbol as _, SymbolFlags, SymbolKind,
    SymbolScope,
    macho::{
        self, ARM64_RELOC_ADDEND, ARM64_RELOC_GOT_LOAD_PAGE21, ARM64_RELOC_GOT_LOAD_PAGEOFF12,
        ARM64_RELOC_PAGE21, ARM64_RELOC_PAGEOFF12, ARM64_RELOC_POINTER_TO_GOT,
        ARM64_RELOC_TLVP_LOAD_PAGE21, ARM64_RELOC_TLVP_LOAD_PAGEOFF12, ARM64_RELOC_UNSIGNED,
        Nlist64, PLATFORM_MACOS, RelocationType,
    },
    read::macho::MachOFile64,
    write,
};
use std::{borrow::Cow, collections::HashMap, path::Path};

pub(super) type File<'a> = MachOFile64<'a, LittleEndian>;

pub(super) const MAIN: &str = "_main";
pub(super) const EXTENSION: &str = "dylib";
/// Types are compared by their debug information, which must be in the objects.
pub(super) const RUSTC: &[&str] = &["-Cdebuginfo=2", "-Csplit-debuginfo=unpacked"];

/// The name without the underscore that the system adds.
pub(super) fn source_name(symbol: &str) -> &str {
    symbol.strip_prefix('_').unwrap_or(symbol)
}
/// Whether the name comes from the source. Constants have others.
pub(super) fn is_named(symbol: &str) -> bool {
    symbol.starts_with('_')
}
/// The name of the static whose first value this is.
pub(super) fn value_of<'a>(symbol: &Symbol<'a>) -> Option<&'a str> {
    // The value of a thread-local has a symbol of its own.
    let name = symbol.name.strip_suffix("$tlv$init");
    name.or((symbol.place == Place::Static).then_some(symbol.name))
}

/// Symbols and sections of an object file.
pub(super) fn parse(bytes: &[u8]) -> Result<Contents<'_>, Failure> {
    let file = File::parse(bytes)?;
    // References point into the bytes, which tells where to change them.
    let place = |reference: *const u8| reference.addr() - bytes.as_ptr().addr();
    let mut sections = Vec::new();
    for section in file.sections() {
        let raw = section.macho_section();
        let address = raw.addr.get(LittleEndian);
        let relocations = section.macho_relocations()?.iter().map(|raw| {
            let info = raw.info(LittleEndian);
            Relocation {
                address: address + u64::from(info.r_address),
                kind: info.r_type.0,
                symbol: info.r_extern.then_some(info.r_symbolnum as usize),
                // It is in the code, or in a relocation of its own.
                addend: 0,
                at: place(std::ptr::from_ref(raw).cast()),
            }
        });
        sections.push(Section {
            address,
            size: raw.size.get(LittleEndian),
            data: section.data()?,
            offset: raw.offset.get(LittleEndian) as usize,
            relocations: relocations.collect(),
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
        let last = section.address + section.size;
        symbol.end = starts.get(next).copied().unwrap_or(last);
    }
    Ok(Contents {
        bytes,
        file,
        symbols,
        sections,
    })
}
/// Debug information by its name in the standard, such as `.debug_info`.
pub(super) fn debug_section<'a>(
    contents: &Contents<'a>,
    name: &str,
) -> Result<Cow<'a, [u8]>, Failure> {
    let section = contents.file.section_by_name(name);
    let data = section.and_then(|section| section.data().ok());
    Ok(data.unwrap_or_default().into())
}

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
/// The symbols of an executable or a library.
pub(super) fn linked(bytes: &[u8]) -> Result<Vec<(&str, Target)>, Failure> {
    let file = File::parse(bytes)?;
    let mut symbols = Vec::new();
    for symbol in file.symbols() {
        let name = symbol.name()?;
        if !name.starts_with("GCC_except_table") && !name.starts_with("l_") {
            let place = place_of(&file, &symbol);
            symbols.push((name, Target::new(place, symbol.address())));
        }
    }
    Ok(symbols)
}

/// `add xD, xN, #0`, without the registers.
const ADD: u32 = 0x9100_0000;
/// `ldr xD, [xN]`, without the registers.
const LOAD: u32 = 0xf940_0000;
const REGISTERS: u32 = 0x3ff;

/// The changed object files, and one that has what they use from the running process.
pub(super) fn redirect(
    objects: &[Contents<'_>],
    outside: &Outside<'_>,
) -> Result<(Vec<Vec<u8>>, Vec<u8>), Failure> {
    let ready = objects.iter().map(|object| object.redirect(outside));
    Ok((ready.collect(), addresses(outside)?))
}
/// Statics whose address cannot come from a table of pointers everywhere.
pub(super) fn unreachable<'a>(
    contents: &Contents<'a>,
    outside: &Outside<'_>,
) -> Result<Vec<&'a str>, Failure> {
    Ok(contents.unreachable(outside))
}

impl<'a> Contents<'a> {
    /// The relocations that lead to data of the running process: the section, the kind of
    /// the relocation before it, and itself.
    fn outside_data<'s>(
        &'s self,
        outside: &'s Outside<'_>,
    ) -> impl Iterator<Item = (&'s Section<'a>, Option<u8>, &'s Relocation)> {
        self.sections.iter().flat_map(move |section| {
            let before = section.relocations.iter().map(|info| Some(info.kind));
            let relocations = section
                .relocations
                .iter()
                .zip([None].into_iter().chain(before));
            relocations.filter_map(move |(info, before)| {
                let symbol = self.symbols.get(info.symbol?)?;
                let target = outside.get(symbol.name)?;
                (target.place != Place::Code).then_some((section, before, info))
            })
        })
    }
    fn instruction(section: &Section<'_>, info: &Relocation) -> Option<u32> {
        let at = (info.address - section.address) as usize;
        let bytes = section.data.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    }
    /// Statics whose address cannot come from a table of pointers everywhere.
    fn unreachable(&self, outside: &Outside<'_>) -> Vec<&'a str> {
        let relocations = self.outside_data(outside);
        let bad = relocations.filter(|(section, before, info)| {
            let is_add =
                || Self::instruction(section, info).is_some_and(|code| code & !REGISTERS == ADD);
            let kind = RelocationType(info.kind);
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
        bad.filter_map(|(_, _, info)| Some(self.symbols[info.symbol?].name))
            .collect()
    }
    /// The bytes of this file, which now uses these symbols of the running process under
    /// their [`alias`], and reaches data through a table of pointers. Direct access only
    /// spans 4 GiB, and a patch does not know its distance from the executable when it is
    /// linked. Definitions of the symbols stay in the file, without a use.
    fn redirect(&self, outside: &Outside<'_>) -> Vec<u8> {
        let mut bytes = self.bytes.to_vec();
        for (section, _, info) in self.outside_data(outside) {
            let (before, at) = (RelocationType(info.kind), info.at);
            let kind = match before {
                ARM64_RELOC_PAGE21 | ARM64_RELOC_TLVP_LOAD_PAGE21 => ARM64_RELOC_GOT_LOAD_PAGE21,
                ARM64_RELOC_PAGEOFF12 | ARM64_RELOC_TLVP_LOAD_PAGEOFF12 => {
                    ARM64_RELOC_GOT_LOAD_PAGEOFF12
                }
                kind => kind,
            };
            // The kind is in the last four bits.
            bytes[at + 7] = bytes[at + 7] & 0x0f | kind.0 << 4;
            if before == ARM64_RELOC_PAGEOFF12
                && let Some(code) = Self::instruction(section, info)
            {
                let at = section.offset + (info.address - section.address) as usize;
                let load = LOAD | code & REGISTERS;
                bytes[at..at + 4].copy_from_slice(&load.to_le_bytes());
            }
        }
        self.use_aliases(outside, &mut bytes);
        // Code that runs when a library loads has already run for this process.
        for section in self.file.sections() {
            let raw = section.macho_section();
            if raw.sectname.starts_with(b"__mod_init_func") {
                let at = std::ptr::from_ref(raw).addr() - self.bytes.as_ptr().addr();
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
                numbers.insert(number, (self.symbols.len() + added.len()) as u32);
                added.push(alias(symbol.name));
            }
        }
        for info in self
            .sections
            .iter()
            .flat_map(|section| &section.relocations)
        {
            if let Some(number) = info.symbol.and_then(|symbol| numbers.get(&symbol)) {
                // Three bytes, before the one with the kind.
                let at = info.at;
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
    for (name, target) in outside {
        let (value, kind, section) = if target.place == Place::Code {
            let offset = file.append_section_data(text, &jump(target.address), 4);
            (
                offset,
                SymbolKind::Text,
                write::SymbolSection::Section(text),
            )
        } else {
            (
                target.address,
                SymbolKind::Data,
                write::SymbolSection::Absolute,
            )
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

/// The linker's arguments for an executable that keeps every symbol.
pub(super) fn executable(mut arguments: Vec<String>) -> Result<Vec<String>, Failure> {
    arguments.retain(|argument| argument != "-Wl,-dead_strip");
    // `subsecond` finds out where the executable is by this symbol.
    arguments.push("-Wl,-exported_symbol,_main".into());
    Ok(arguments)
}
/// The linker's arguments that take all of a library.
pub(super) fn whole_library(library: &str) -> Vec<String> {
    ["-Xlinker", "-force_load", "-Xlinker", library]
        .map(String::from)
        .to_vec()
}
/// The linker's arguments for a library of these object files that the running process can
/// load. `arguments` are those for the executable.
pub(super) fn library(
    arguments: &str,
    objects: Vec<String>,
    _directory: &Path,
) -> Result<Vec<String>, Failure> {
    let mut all: Vec<_> = target(arguments).into_iter().map(str::to_owned).collect();
    let more = [
        "-dynamiclib",
        "-nodefaultlibs",
        "-lSystem",
        // The application has loaded every system library that it uses.
        "-Wl,-undefined,dynamic_lookup",
        "-Wl,-exported_symbol,_main",
        // The debug information stays in the object files.
        "-Wl,-S",
    ];
    all.extend(more.map(String::from));
    all.extend(objects);
    Ok(all)
}
/// The arguments that say which system the code is for.
fn target(arguments: &str) -> Vec<&str> {
    let mut chosen = Vec::new();
    let mut arguments = arguments.lines();
    while let Some(argument) = arguments.next() {
        if matches!(argument, "-arch" | "-target" | "-isysroot") {
            chosen.push(argument);
            chosen.extend(arguments.next());
        } else if argument.starts_with("-mmacosx-version-min") {
            chosen.push(argument);
        }
    }
    chosen
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::dev::objects::{
        Object, Running, prepare,
        tests::{COUNT, names},
    };
    use object::{
        Architecture, BinaryFormat, Endianness, RelocationFlags, SectionKind,
        write::{Object as File, Relocation, StandardSection, Symbol, SymbolSection},
    };

    /// The symbol of a mangled name.
    pub(in crate::dev) fn symbol_of(name: &str) -> String {
        format!("_{name}")
    }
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

    #[test]
    fn a_patch_has_other_names_for_what_runs() {
        let other = "_RNvC5other3run";
        let old = make(&[("main", 1, &[]), (other, 1, &[])], Some(1));
        let running = Running::read(&old.bytes).unwrap();
        let new = [make(&[("main", 2, &[other])], Some(1))];
        let ready = prepare(&new, &running, 0, |_| true).unwrap();
        let app = names(&ready.objects[0]);
        assert_eq!(app.get("__RNvC5other3run$running"), Some(&false));
        let running_code = names(&ready.objects[1]);
        for name in [other, COUNT] {
            assert_eq!(running_code.get(&format!("_{name}$running")), Some(&true));
        }
    }
    #[test]
    fn only_the_target_is_taken_from_the_first_link() {
        let arguments = "a.o\n-framework\nAppKit\n-arch\narm64\n-mmacosx-version-min=11.0.0\n-lc";
        assert_eq!(
            target(arguments),
            ["-arch", "arm64", "-mmacosx-version-min=11.0.0"]
        );
    }
}
