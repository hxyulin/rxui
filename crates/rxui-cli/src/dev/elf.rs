//! Object files, libraries and the linker on x86-64 Linux with glibc.
//!
//! The executable and a patch can be further apart than an instruction reaches. So a patch
//! gets a table with the addresses that it needs from the running process, and small
//! functions that jump there or find a thread-local. The linker only sees references
//! between the object files of the patch.
use super::objects::{
    Contents, Failure, Outside, Place, Relocation, Section, Symbol, Target, readable,
};
use object::{
    LittleEndian as LE, SectionIndex, SectionKind, SymbolFlags, SymbolKind, SymbolScope,
    elf::{self, FileHeader64, SectionHeader64, Sym64},
    read::elf::{
        FileHeader as _, ProgramHeader as _, Rela as _, SectionHeader as _, SectionTable, Sym as _,
    },
    write,
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::Path,
};

pub(super) const MAIN: &str = "main";
pub(super) const EXTENSION: &str = "so";
/// Types are compared by their debug information, which must be in the objects.
pub(super) const RUSTC: &[&str] = &[
    "-Cdebuginfo=2",
    "-Csplit-debuginfo=off",
    "-Cdwarf-version=4",
];

/// Debug information has the same names as the object files.
pub(super) fn source_name(symbol: &str) -> &str {
    symbol
}
/// Whether the name comes from the source. Constants have others, with a dot.
pub(super) fn is_named(symbol: &str) -> bool {
    symbol.starts_with('_') || !symbol.is_empty() && !symbol.contains('.')
}
/// The name of the static whose first value this is.
pub(super) fn value_of<'a>(symbol: &Symbol<'a>) -> Option<&'a str> {
    let value = matches!(symbol.place, Place::Static | Place::Thread) && is_named(symbol.name);
    value.then_some(symbol.name)
}

/// What [`Contents`] does not have.
pub(super) struct File<'a> {
    sections: SectionTable<'a, FileHeader64<LE>>,
    /// Where each section starts. All of them start at 0 in an object file, so they get
    /// addresses here. Sections that are not loaded stay at 0.
    starts: Vec<u64>,
    /// Where the headers of the sections are in the file.
    headers: usize,
    /// The sections with the symbols, their names, and the names of sections.
    symbols: usize,
    symbol_names: usize,
    section_names: usize,
    /// The number of symbols in the file.
    count: usize,
}
fn is_loaded(section: &SectionHeader64<LE>) -> bool {
    section.sh_flags(LE).contains(elf::SHF_ALLOC)
}

/// Symbols and sections of an object file.
pub(super) fn parse(bytes: &[u8]) -> Result<Contents<'_>, Failure> {
    let header = FileHeader64::<LE>::parse(bytes)?;
    if header.e_machine(LE) != elf::EM_X86_64 {
        return Err("an object file is not for x86-64".into());
    }
    let table = header.sections(LE, bytes)?;
    let raw_symbols = table.symbols(LE, bytes, elf::SHT_SYMTAB)?;
    let place = |reference: *const u8| reference.addr() - bytes.as_ptr().addr();

    let mut starts = Vec::new();
    let mut next = 0x1000;
    let mut sections = Vec::new();
    for section in table.iter() {
        let size = section.sh_size(LE);
        starts.push(if is_loaded(section) { next } else { 0 });
        // The place after a section belongs to it too.
        next += if is_loaded(section) { size + 64 } else { 0 };
        sections.push(Section {
            address: starts[starts.len() - 1],
            size: if is_loaded(section) { size } else { 0 },
            data: section.data(LE, bytes)?,
            offset: section.sh_offset(LE) as usize,
            relocations: Vec::new(),
        });
    }
    let mut symbols = Vec::new();
    for (index, symbol) in raw_symbols.enumerate() {
        let section = raw_symbols.symbol_section(LE, symbol, index)?;
        let section = section.map_or(0, |section| section.0);
        let header = table.section(SectionIndex(section)).ok();
        let name = std::str::from_utf8(raw_symbols.symbol_name(LE, symbol)?)?;
        // The compiler makes these names up.
        let name = if name.starts_with(".L") { "" } else { name };
        let start = starts.get(section).copied().unwrap_or_default();
        let address = start + symbol.st_value(LE);
        let size = symbol.st_size(LE);
        let is_section = symbol.st_type() == elf::STT_SECTION;
        let end = match header {
            Some(header) if is_section => start + header.sh_size(LE),
            // Labels have no size.
            Some(header) if size == 0 => {
                let after = merged(header, sections[section].data, symbol.st_value(LE));
                after.map_or(start + header.sh_size(LE), |size| address + size)
            }
            _ => address + size,
        };
        symbols.push(Symbol {
            name,
            place: match header {
                _ if symbol.is_undefined(LE) => Place::Undefined,
                Some(header) if !is_section => {
                    place_of(header, table.section_name(LE, header)?, name)
                }
                _ => Place::Other,
            },
            shared: !symbol.is_local(),
            address,
            end: end.max(address),
            section,
        });
    }
    let mut contents = Contents {
        bytes,
        file: File {
            sections: table,
            starts,
            headers: header.e_shoff(LE) as usize,
            symbols: raw_symbols.section().0,
            symbol_names: raw_symbols.string_section().0,
            section_names: header.shstrndx(LE, bytes)? as usize,
            count: symbols.len(),
        },
        symbols,
        sections,
    };
    let sections_of = raw_symbols
        .iter()
        .map(|symbol| symbol.st_type() == elf::STT_SECTION);
    let mut names = Names::new(&contents, sections_of.collect());
    for relocations in table.iter() {
        let at = relocations.sh_info(LE) as usize;
        let kind = relocations.sh_type(LE);
        if kind == elf::SHT_REL || kind == elf::SHT_CREL {
            return Err("an object file has relocations of an unknown form".into());
        }
        let Some((list, _)) = relocations.rela(LE, bytes)? else {
            continue;
        };
        let section = table.section(SectionIndex(at))?;
        // Unwinding information only refers to code and data of its own file.
        if !is_loaded(section) || table.section_name(LE, section)? == b".eh_frame" {
            continue;
        }
        let mut found = Vec::new();
        for raw in list {
            let kind = raw.r_type(LE, false).0;
            let addend = raw.r_addend(LE);
            let symbol = raw.r_sym(LE, false) as usize;
            let (symbol, addend) = names.named(&mut contents, symbol, kind, addend)?;
            found.push(Relocation {
                address: contents.file.starts[at] + raw.r_offset(LE),
                kind: u8::try_from(kind)?,
                symbol: Some(symbol),
                addend,
                at: place(std::ptr::from_ref(raw).cast()),
            });
        }
        found.sort_by_key(|relocation| relocation.address);
        contents.sections[at].relocations = found;
    }
    // Section 0 does not count.
    contents.sections.remove(0);
    Ok(contents)
}

/// The size of the constant at a place in a section where the linker merges equal ones.
fn merged(section: &SectionHeader64<LE>, data: &[u8], place: u64) -> Option<u64> {
    let flags = section.sh_flags(LE);
    let rest = data.get(usize::try_from(place).ok()?..)?;
    if flags.contains(elf::SHF_STRINGS) {
        let end = rest.iter().position(|byte| *byte == 0);
        return Some(end.map_or(rest.len(), |end| end + 1) as u64);
    }
    let size = section.sh_entsize(LE);
    (flags.contains(elf::SHF_MERGE) && size > 0).then(|| size.min(rest.len() as u64))
}

/// Finds the symbols behind references to a place in a section, which is how the compiler
/// refers to what only one object file uses.
struct Names {
    /// Whether a symbol stands for a section.
    is_section: Vec<bool>,
    /// Addresses and indexes of the other symbols in each section.
    inside: HashMap<usize, Vec<(u64, usize)>>,
    /// Constants without a symbol, which get one here.
    added: HashMap<u64, usize>,
}
impl Names {
    fn new(contents: &Contents<'_>, is_section: Vec<bool>) -> Self {
        let mut inside: HashMap<_, Vec<_>> = HashMap::new();
        for (at, symbol) in contents.symbols.iter().enumerate() {
            if symbol.section != 0 && !is_section[at] {
                let symbols = inside.entry(symbol.section).or_default();
                symbols.push((symbol.address, at));
            }
        }
        inside
            .values_mut()
            .for_each(|symbols| symbols.sort_unstable());
        Self {
            is_section,
            inside,
            added: HashMap::new(),
        }
    }
    /// The symbol of a relocation, and what it adds to the address of that symbol.
    fn named(
        &mut self,
        contents: &mut Contents<'_>,
        symbol: usize,
        kind: u32,
        addend: i64,
    ) -> Result<(usize, i64), Failure> {
        if !self.is_section.get(symbol).is_some_and(|is| *is) {
            return Ok((symbol, addend));
        }
        let section = contents.symbols[symbol].section;
        let header = contents.file.sections.section(SectionIndex(section))?;
        let flags = header.sh_flags(LE);
        let start = contents.file.starts[section];
        // Distances count from the end of the instruction, which is usually four bytes on.
        let is_near = matches!(
            elf::RelocationType(kind),
            elf::R_X86_64_PC32 | elf::R_X86_64_PLT32
        );
        let place = start.wrapping_add_signed(addend + if is_near { 4 } else { 0 });
        if flags.contains(elf::SHF_MERGE) {
            // Many constants share a section, and their places change with every edit.
            let data = contents.sections[section].data;
            let Some(size) = merged(header, data, place.wrapping_sub(start)) else {
                return Ok((symbol, addend));
            };
            let end = place + size;
            let named = *self.added.entry(place).or_insert_with(|| {
                contents.symbols.push(Symbol {
                    name: "",
                    place: Place::Other,
                    shared: false,
                    address: place,
                    end,
                    section,
                });
                contents.symbols.len() - 1
            });
            return Ok((named, addend - (place - start) as i64));
        }
        let (address, named) = match self.inside.get(&section).map(Vec::as_slice) {
            // The section is one constant.
            None | Some([]) => return Ok((symbol, addend)),
            Some([one]) => *one,
            Some(symbols) => {
                if contents.symbols[symbols[0].1].place == Place::Static {
                    return Err("an object file has several statics in one section".into());
                }
                let after = symbols.partition_point(|(address, _)| *address <= place);
                symbols[after.saturating_sub(1)]
            }
        };
        Ok((named, addend - (address - start) as i64))
    }
}

/// Sections that the program itself does not write to, but the loader does.
const FIXED: [&[u8]; 8] = [
    b".data.rel.ro",
    b".bss.rel.ro",
    b".got",
    b".dynamic",
    b".init_array",
    b".fini_array",
    b".ctors",
    b".dtors",
];
fn place_of(section: &SectionHeader64<LE>, section_name: &[u8], symbol: &str) -> Place {
    let flags = section.sh_flags(LE);
    if flags.contains(elf::SHF_TLS) {
        Place::Thread
    } else if flags.contains(elf::SHF_EXECINSTR) {
        Place::Code
    } else if flags.contains(elf::SHF_WRITE)
        && !FIXED.iter().any(|fixed| section_name.starts_with(fixed))
        // A pointer for unwinding, which each file has.
        && !symbol.starts_with("DW.ref.")
    {
        Place::Static
    } else {
        Place::Other
    }
}

/// Debug information. The references in it are filled in as a linker would do it, but
/// with the addresses of [`Contents`].
pub(super) fn debug_section<'a>(
    contents: &Contents<'a>,
    name: &str,
) -> Result<Cow<'a, [u8]>, Failure> {
    let file = &contents.file;
    let Some((index, section)) = file.sections.section_by_name(LE, name.as_bytes()) else {
        return Ok(Cow::default());
    };
    if section.sh_flags(LE).contains(elf::SHF_COMPRESSED) {
        return Err("the debug information of an object file is compressed".into());
    }
    let data = section.data(LE, contents.bytes)?;
    let mut filled = Cow::Borrowed(data);
    for relocations in file.sections.iter() {
        if relocations.sh_info(LE) as usize != index.0 {
            continue;
        }
        for raw in relocations
            .rela(LE, contents.bytes)?
            .map_or(&[][..], |(list, _)| list)
        {
            let size = match raw.r_type(LE, false) {
                elf::R_X86_64_64 => 8,
                elf::R_X86_64_32 => 4,
                // Such as the place of a thread-local, which nothing here needs.
                _ => continue,
            };
            let symbol = contents.symbols.get(raw.r_sym(LE, false) as usize);
            let address = symbol.map_or(0, |symbol| symbol.address);
            let value = address.wrapping_add_signed(raw.r_addend(LE)).to_le_bytes();
            let at = raw.r_offset(LE) as usize;
            let place = filled.to_mut().get_mut(at..at + size);
            place
                .ok_or("an object file refers to a place outside of itself")?
                .copy_from_slice(&value[..size]);
        }
    }
    Ok(filled)
}

/// The symbols of an executable or a library.
pub(super) fn linked(bytes: &[u8]) -> Result<Vec<(&str, Target)>, Failure> {
    let header = FileHeader64::<LE>::parse(bytes)?;
    let sections = header.sections(LE, bytes)?;
    let table = sections.symbols(LE, bytes, elf::SHT_SYMTAB)?;
    let segments = header.program_headers(LE, bytes)?;
    let block = segments
        .iter()
        .find(|segment| segment.p_type(LE) == elf::PT_TLS);
    // Without an entry, no code of a patch uses its thread-locals.
    let block = match block {
        Some(block) if has_interpreter(segments) => {
            let (address, size) = (block.p_vaddr(LE), block.p_memsz(LE));
            Some((0, distance_from_thread(address, size, block.p_align(LE))))
        }
        Some(_) => block_entry(&sections, bytes)?,
        None => None,
    };
    let mut symbols = Vec::new();
    for (index, symbol) in table.enumerate() {
        let name = std::str::from_utf8(table.symbol_name(LE, symbol)?)?;
        // The address of an indirect function is that of code that chooses one.
        let skipped = [elf::STT_SECTION, elf::STT_FILE, elf::STT_GNU_IFUNC];
        if name.is_empty() || name.starts_with(".L") || skipped.contains(&symbol.st_type()) {
            continue;
        }
        if symbol.is_undefined(LE) {
            symbols.push((name, Target::new(Place::Undefined, 0)));
            continue;
        }
        // Absolute symbols are not in a section, and do not move with the file.
        let Some(section) = table.symbol_section(LE, symbol, index)? else {
            continue;
        };
        let section = sections.section(section)?;
        let value = symbol.st_value(LE);
        let place = place_of(section, sections.section_name(LE, section)?, name);
        if place != Place::Thread {
            symbols.push((name, Target::new(place, value)));
        } else if let Some((address, start)) = block {
            symbols.push((
                name,
                Target {
                    place,
                    address,
                    offset: value.wrapping_add(start),
                },
            ));
        }
    }
    Ok(symbols)
}
type Segment = elf::ProgramHeader64<LE>;
/// Whether this is an executable. Only these name the loader.
fn has_interpreter(segments: &[Segment]) -> bool {
    segments
        .iter()
        .any(|segment| segment.p_type(LE) == elf::PT_INTERP)
}
/// Where the thread-locals of the executable start, from the thread pointer. They end
/// there, up to their alignment.
fn distance_from_thread(address: u64, size: u64, align: u64) -> u64 {
    let end = address.wrapping_add(size);
    let rest = end.wrapping_neg() & (align.max(1) - 1);
    size.wrapping_add(rest).wrapping_neg()
}
/// The address of an entry that leads `__tls_get_addr` to the thread-locals of this
/// library, and where they start from the result. The loader writes the number of the
/// library into the first word, and the second one is a place in the block.
fn block_entry(
    sections: &SectionTable<'_, FileHeader64<LE>>,
    bytes: &[u8],
) -> Result<Option<(u64, u64)>, Failure> {
    let mut lists = Vec::new();
    for section in sections.iter().filter(|section| is_loaded(section)) {
        lists.extend(section.rela(LE, bytes)?.map(|(list, _)| list));
    }
    let all = || lists.iter().copied().flatten();
    let filled: HashSet<_> = all().map(|raw| raw.r_offset(LE)).collect();
    for raw in all() {
        let address = raw.r_offset(LE);
        // One with a symbol is for a thread-local of another library.
        if raw.r_type(LE, false) != elf::R_X86_64_DTPMOD64
            || raw.r_sym(LE, false) != 0
            || filled.contains(&(address + 8))
        {
            continue;
        }
        for section in sections.iter().filter(|section| is_loaded(section)) {
            let after = (address + 8).checked_sub(section.sh_addr(LE));
            let data = section.data(LE, bytes)?;
            let word = after.and_then(|start| data.get(start as usize..)?.get(..8));
            if let Some(word) = word {
                let place = u64::from_le_bytes(word.try_into()?);
                return Ok(Some((address, place.wrapping_neg())));
            }
        }
    }
    Ok(None)
}

/// How a reference gets to the running process.
enum Way {
    /// The instruction computes an address, and loads it from the table instead.
    Load,
    /// The instruction already reads the address from a table.
    Entry,
    /// The instruction jumps or calls.
    Jump,
    /// A pointer in data.
    Pointer,
    /// The instruction reads the distance from the thread pointer from a table.
    Distance,
    /// The place of a thread-local in its block.
    Offset,
    /// The start of a sequence that calls `__tls_get_addr`, here for the whole block. The
    /// index is that of the relocation for the call.
    Block(usize),
    /// The same for one thread-local.
    Variable(usize),
}
/// What the linker can fill in for the patch itself.
const KNOWN: [elf::RelocationType; 11] = [
    elf::R_X86_64_NONE,
    elf::R_X86_64_64,
    elf::R_X86_64_PC32,
    elf::R_X86_64_PLT32,
    elf::R_X86_64_GOTPCREL,
    elf::R_X86_64_GOTPCRELX,
    elf::R_X86_64_REX_GOTPCRELX,
    elf::R_X86_64_CODE_4_GOTPCRELX,
    elf::R_X86_64_TLSGD,
    elf::R_X86_64_TLSLD,
    elf::R_X86_64_DTPOFF32,
];
/// Finds the way for one relocation, from its bytes and those before them.
fn way(
    contents: &Contents<'_>,
    section: &Section<'_>,
    index: usize,
    target: &Target,
) -> Option<Way> {
    let place = target.place;
    let relocation = &section.relocations[index];
    let kind = elf::RelocationType(relocation.kind.into());
    let at = (relocation.address - section.address) as usize;
    let before = |count: usize| section.data.get(at.checked_sub(count)?..at);
    if place == Place::Thread {
        // The call is the next thing that the linker fills in.
        let call = section.relocations.get(index + 1).filter(|call| {
            let symbol = call.symbol.map(|at| contents.symbols[at].name);
            symbol == Some("__tls_get_addr") && call.addend == -4
        });
        let distance = call.map(|call| call.address - relocation.address);
        return match kind {
            elf::R_X86_64_DTPOFF32 => Some(Way::Offset),
            // Only the thread-locals of the executable have such a distance.
            elf::R_X86_64_GOTTPOFF if target.address == 0 => Some(Way::Distance),
            // lea x(%rip), %rdi, and a call that is direct or goes through a table.
            elf::R_X86_64_TLSLD
                if before(3) == Some(&[0x48, 0x8d, 0x3d])
                    && relocation.addend == -4
                    && matches!(distance, Some(5 | 6)) =>
            {
                Some(Way::Block(index + 1))
            }
            // The same with prefixes, so that it always has 16 bytes.
            elf::R_X86_64_TLSGD
                if before(4) == Some(&[0x66, 0x48, 0x8d, 0x3d])
                    && relocation.addend == -4
                    && distance == Some(8) =>
            {
                Some(Way::Variable(index + 1))
            }
            _ => None,
        };
    }
    match kind {
        elf::R_X86_64_64 => Some(Way::Pointer),
        elf::R_X86_64_GOTPCREL
        | elf::R_X86_64_GOTPCRELX
        | elf::R_X86_64_REX_GOTPCRELX
        | elf::R_X86_64_CODE_4_GOTPCRELX => Some(Way::Entry),
        elf::R_X86_64_PC32 | elf::R_X86_64_PLT32 => {
            let is_code = place == Place::Code && relocation.addend == -4;
            if is_code && matches!(before(1), Some([0xe8 | 0xe9])) {
                return Some(Way::Jump);
            }
            if is_code && matches!(before(2), Some([0x0f, 0x80..=0x8f])) {
                return Some(Way::Jump);
            }
            // lea x(%rip), register. A vector instruction can have the same last bytes.
            let is_lea =
                matches!(before(3), Some([0x48 | 0x4c, 0x8d, last]) if last & 0xc7 == 0x05);
            let is_vector = before(6).is_some_and(|bytes| bytes[0] == 0x62);
            (is_lea && !is_vector).then_some(Way::Load)
        }
        _ => None,
    }
}
/// Statics and thread-locals that a patch cannot take from the running process, because of
/// how the changed code uses them.
pub(super) fn unreachable<'a>(
    contents: &Contents<'a>,
    outside: &Outside<'_>,
) -> Result<Vec<&'a str>, Failure> {
    let mut found = Vec::new();
    for section in &contents.sections {
        // One call can find the block for several thread-locals.
        let mut blocks = HashSet::new();
        let mut in_block = Vec::new();
        for (index, relocation) in section.relocations.iter().enumerate() {
            let kind = elf::RelocationType(relocation.kind.into());
            let name = relocation.symbol.map(|at| contents.symbols[at].name);
            let target = name.and_then(|name| outside.get(name));
            // A later patch could not find a thread-local that this one uses in such a way.
            let is_distance = kind == elf::R_X86_64_GOTTPOFF && target.is_some();
            if !KNOWN.contains(&kind) && !is_distance {
                return Err(format!("new code has a relocation of unknown type {}", kind.0).into());
            }
            let Some(name) = name else {
                continue;
            };
            if matches!(kind, elf::R_X86_64_TLSLD | elf::R_X86_64_DTPOFF32) {
                blocks.insert(target.map(|target| target.address));
                in_block.extend(target.map(|_| name));
            }
            let Some(target) = target else {
                continue;
            };
            if way(contents, section, index, target).is_none() {
                if target.place == Place::Code {
                    let name = readable(name);
                    return Err(format!("new code uses `{name}` in an unknown way").into());
                }
                found.push(name);
            }
        }
        if blocks.len() > 1 {
            found.extend(in_block);
        }
    }
    Ok(found)
}

/// The changed object files, and one that has what they use from the running process.
pub(super) fn redirect(
    objects: &[Contents<'_>],
    outside: &Outside<'_>,
) -> Result<(Vec<Vec<u8>>, Vec<u8>), Failure> {
    let mut table = Table::default();
    let mut ready = Vec::new();
    for object in objects {
        ready.push(redirect_one(object, outside, &mut table)?);
    }
    Ok((ready, table.object()?))
}
fn redirect_one(
    contents: &Contents<'_>,
    outside: &Outside<'_>,
    table: &mut Table,
) -> Result<Vec<u8>, Failure> {
    let mut bytes = contents.bytes.to_vec();
    let mut added = Vec::new();
    let mut numbers = HashMap::new();
    let mut number = |name: String| {
        *numbers.entry(name).or_insert_with_key(|name| {
            added.push(name.clone());
            contents.file.count + added.len() - 1
        })
    };
    // Makes a relocation the distance to a symbol of the table.
    let near = |bytes: &mut [u8], at: usize, symbol: usize, addend: i64| {
        let info = (symbol as u64) << 32 | u64::from(elf::R_X86_64_PC32.0);
        bytes[at + 8..at + 16].copy_from_slice(&info.to_le_bytes());
        bytes[at + 16..at + 24].copy_from_slice(&addend.to_le_bytes());
    };
    for section in &contents.sections {
        for (index, relocation) in section.relocations.iter().enumerate() {
            let name = relocation.symbol.map(|at| contents.symbols[at].name);
            let Some(target) = name.and_then(|name| outside.get(name)) else {
                continue;
            };
            let way = way(contents, section, index, target)
                .ok_or("new code uses the running process in an unknown way")?;
            let place = section.offset + (relocation.address - section.address) as usize;
            let at = relocation.at;
            match way {
                Way::Load => {
                    // `mov` has the form of `lea`, and reads from the address.
                    bytes[place - 2] = 0x8b;
                    let address = target.address.wrapping_add_signed(relocation.addend + 4);
                    near(&mut bytes, at, number(table.entry(address)), -4);
                }
                Way::Entry => {
                    let entry = number(table.entry(target.address));
                    near(&mut bytes, at, entry, relocation.addend);
                }
                Way::Distance => {
                    let entry = number(table.entry(target.offset));
                    near(&mut bytes, at, entry, relocation.addend);
                }
                Way::Jump => near(&mut bytes, at, number(table.jump(target.address)), -4),
                Way::Pointer => {
                    let address = target.address.wrapping_add_signed(relocation.addend);
                    bytes[place..place + 8].copy_from_slice(&address.to_le_bytes());
                    // Nothing is left to do for the linker.
                    bytes[at + 8..at + 24].fill(0);
                }
                Way::Offset => {
                    let offset = target.offset.wrapping_add_signed(relocation.addend) as i64;
                    let offset = i32::try_from(offset)?;
                    bytes[place..place + 4].copy_from_slice(&offset.to_le_bytes());
                    bytes[at + 8..at + 24].fill(0);
                }
                Way::Block(call) | Way::Variable(call) => {
                    let is_block = matches!(way, Way::Block(_));
                    let offset = if is_block { 0 } else { target.offset };
                    let find = number(table.thread(target.address, offset)?);
                    // The argument of the call. The function does not use it.
                    near(&mut bytes, at, find, -4);
                    let call = &section.relocations[call];
                    near(&mut bytes, call.at, find, -4);
                    // A direct call, after prefixes that fill the place.
                    let end = section.offset + (call.address - section.address) as usize;
                    let direct: &[u8] = match (is_block, end - place) {
                        (true, 5) => &[0xe8],
                        (true, _) => &[0x67, 0xe8],
                        (false, _) => &[0x66, 0x66, 0x48, 0xe8],
                    };
                    bytes[end - direct.len()..end].copy_from_slice(direct);
                }
            }
        }
    }
    let file = &contents.file;
    // Code that runs when a library loads or ends has already run for this process, or is
    // about to.
    for (index, section) in file.sections.enumerate() {
        let name = file.sections.section_name(LE, section)?;
        let prefixes = [
            &b".init_array"[..],
            b".fini_array",
            b".preinit_array",
            b".ctors",
            b".dtors",
        ];
        if prefixes.iter().any(|prefix| name.starts_with(prefix)) {
            let start = append(&mut bytes, file, file.section_names, b".rxui_init\0");
            let header = file.headers + index.0 * size_of::<SectionHeader64<LE>>();
            bytes[header..header + 4].copy_from_slice(&u32::try_from(start)?.to_le_bytes());
            let kind = elf::SHT_PROGBITS.0;
            bytes[header + 4..header + 8].copy_from_slice(&kind.to_le_bytes());
        }
    }
    // Nothing uses the undefined symbols under their old names any more. GNU ld would still
    // look for them, except for weak ones.
    let table = append(&mut bytes, file, file.symbols, &[]);
    let table = bytes.len() - table;
    for (index, symbol) in contents.symbols.iter().take(file.count).enumerate() {
        if symbol.place == Place::Undefined && outside.contains_key(symbol.name) {
            let info = table + index * size_of::<Sym64<LE>>() + 4;
            bytes[info..info + 2].copy_from_slice(&[elf::STB_WEAK.0 << 4, elf::STV_DEFAULT.0]);
        }
    }
    let mut symbols = Vec::new();
    for name in &added {
        let name = append(
            &mut bytes,
            file,
            file.symbol_names,
            format!("{name}\0").as_bytes(),
        );
        symbols.extend(u32::try_from(name)?.to_le_bytes());
        symbols.extend([elf::STB_GLOBAL.0 << 4, elf::STV_HIDDEN.0]);
        // Undefined, without a value and a size.
        symbols.extend([0; 18]);
    }
    append(&mut bytes, file, file.symbols, &symbols);
    // Sections of symbols, if there are too many for the table itself.
    for (index, section) in file.sections.enumerate() {
        if section.sh_type(LE) == elf::SHT_SYMTAB_SHNDX {
            append(&mut bytes, file, index.0, &vec![0; added.len() * 4]);
        }
    }
    Ok(bytes)
}
/// Adds to the end of a section, which moves to the end of the file. Returns the size that
/// it had.
fn append(bytes: &mut Vec<u8>, file: &File<'_>, section: usize, more: &[u8]) -> usize {
    let header = file.headers + section * size_of::<SectionHeader64<LE>>();
    let field = |bytes: &[u8], at: usize| {
        u64::from_le_bytes(std::array::from_fn(|byte| bytes[header + at + byte])) as usize
    };
    let (offset, size) = (field(bytes, 24), field(bytes, 32));
    if offset + size != bytes.len() {
        bytes.resize(bytes.len().next_multiple_of(8), 0);
        let start = bytes.len();
        bytes.extend_from_within(offset..offset + size);
        bytes[header + 24..header + 32].copy_from_slice(&(start as u64).to_le_bytes());
    }
    bytes.extend(more);
    let size_now = (size + more.len()) as u64;
    bytes[header + 32..header + 40].copy_from_slice(&size_now.to_le_bytes());
    size
}

/// Addresses in the running process, and the functions that lead there.
#[derive(Default)]
struct Table {
    addresses: BTreeMap<String, u64>,
    /// Code, and where it has the place of `__tls_get_addr`.
    functions: BTreeMap<String, (Vec<u8>, Option<u64>)>,
}
impl Table {
    /// The symbol of a word with this address.
    fn entry(&mut self, address: u64) -> String {
        let name = format!("rxui.address.{address:x}");
        self.addresses.insert(name.clone(), address);
        name
    }
    /// The symbol of a function that jumps to this address.
    fn jump(&mut self, address: u64) -> String {
        let name = format!("rxui.jump.{address:x}");
        // movabs $address, %r11, which calls may overwrite, and jmp *%r11
        let code = [
            &[0x49, 0xbb][..],
            &address.to_le_bytes(),
            &[0x41, 0xff, 0xe3],
        ]
        .concat();
        self.functions.insert(name.clone(), (code, None));
        name
    }
    /// The symbol of a function that returns the address of a thread-local, or of the
    /// start of its block.
    fn thread(&mut self, entry: u64, offset: u64) -> Result<String, Failure> {
        let name = format!("rxui.thread.{entry:x}.{offset:x}");
        let offset = i32::try_from(offset as i64)?.to_le_bytes();
        // lea offset(%rax), %rax
        let add = [&[0x48, 0x8d, 0x80][..], &offset].concat();
        let function = if entry == 0 {
            // mov %fs:0, %rax
            let thread = [0x64, 0x48, 0x8b, 0x04, 0x25, 0, 0, 0, 0];
            ([&thread[..], &add, &[0xc3]].concat(), None)
        } else {
            let code = [
                // sub $8, %rsp and movabs $entry, %rdi
                &[0x48, 0x83, 0xec, 0x08, 0x48, 0xbf][..],
                &entry.to_le_bytes(),
                // call *__tls_get_addr@GOTPCREL(%rip)
                &[0xff, 0x15, 0, 0, 0, 0],
                &add,
                // add $8, %rsp and ret
                &[0x48, 0x83, 0xc4, 0x08, 0xc3],
            ];
            (code.concat(), Some(16))
        };
        self.functions.insert(name.clone(), function);
        Ok(name)
    }
    fn object(&self) -> Result<Vec<u8>, Failure> {
        let mut file = write::Object::new(
            object::BinaryFormat::Elf,
            object::Architecture::X86_64,
            object::Endianness::Little,
        );
        // Without this one, the linker makes the stack executable.
        file.add_section(vec![], b".note.GNU-stack".to_vec(), SectionKind::Other);
        let text = file.section_id(write::StandardSection::Text);
        let data = file.section_id(write::StandardSection::ReadOnlyData);
        let symbol = |name: &str, kind, section, value| write::Symbol {
            name: name.as_bytes().to_vec(),
            value,
            size: 0,
            kind,
            scope: SymbolScope::Linkage,
            weak: false,
            section,
            flags: SymbolFlags::None,
        };
        let undefined = write::SymbolSection::Undefined;
        let mut find = None;
        for (name, (code, call)) in &self.functions {
            let start = file.append_section_data(text, code, 16);
            let place = write::SymbolSection::Section(text);
            file.add_symbol(symbol(name, SymbolKind::Text, place, start));
            if let Some(call) = call {
                let find = *find.get_or_insert_with(|| {
                    let find = symbol("__tls_get_addr", SymbolKind::Text, undefined, 0);
                    file.add_symbol(write::Symbol {
                        scope: SymbolScope::Dynamic,
                        ..find
                    })
                });
                let relocation = write::Relocation {
                    offset: start + call,
                    symbol: find,
                    addend: -4,
                    flags: object::RelocationFlags::Elf {
                        r_type: elf::R_X86_64_GOTPCREL,
                    },
                };
                file.add_relocation(text, relocation)?;
            }
        }
        for (name, address) in &self.addresses {
            let start = file.append_section_data(data, &address.to_le_bytes(), 8);
            let place = write::SymbolSection::Section(data);
            file.add_symbol(symbol(name, SymbolKind::Data, place, start));
        }
        Ok(file.write()?)
    }
}

/// The linker's arguments for an executable that keeps every symbol.
pub(super) fn executable(mut arguments: Vec<String>) -> Result<Vec<String>, Failure> {
    if !arguments
        .iter()
        .any(|argument| argument.starts_with("-Wl,"))
    {
        return Err("rxui dev needs a C compiler as the linker, such as cc or clang".into());
    }
    let is_static = |argument: &String| matches!(&**argument, "-static" | "-static-pie");
    if arguments.iter().any(is_static) {
        return Err("rxui dev cannot load code into an application with a static libc".into());
    }
    arguments.retain(|argument| argument != "-Wl,--gc-sections");
    // Some linkers drop unused code without being told to.
    arguments.push("-Wl,--no-gc-sections".into());
    // `subsecond` finds out where the executable is by this symbol.
    arguments.push("-Wl,--export-dynamic-symbol=main".into());
    Ok(arguments)
}
/// The linker's arguments that take all of a library.
pub(super) fn whole_library(library: &str) -> Vec<String> {
    ["-Wl,--whole-archive", library, "-Wl,--no-whole-archive"]
        .map(String::from)
        .to_vec()
}
/// The linker's arguments for a library of these object files that the running process can
/// load. `arguments` are those for the executable, and `directory` takes files for the
/// linker.
pub(super) fn library(
    arguments: &str,
    objects: Vec<String>,
    directory: &Path,
) -> Result<Vec<String>, Failure> {
    // The patch must use its own functions, also where the executable or a system library
    // has one of the same name.
    let exported = directory.join("exported");
    fs::write(&exported, "{ global: main; local: *; };\n")?;
    let mut all = [
        "-shared",
        "-nostartfiles",
        "-nodefaultlibs",
        "-Wl,--eh-frame-hdr",
        "-Wl,-z,noexecstack",
        // What is missing must stop the patch now, and not the application later.
        "-Wl,-z,defs",
        "-Wl,-z,now",
        // The debug information stays in the object files.
        "-Wl,--strip-debug",
    ]
    .map(String::from)
    .to_vec();
    all.push(format!("-Wl,--version-script={}", exported.display()));
    all.extend(objects);
    // GNU ld only looks for what the files before a library need.
    all.extend(taken(arguments));
    Ok(all)
}
/// The arguments that say which linker runs, and which system libraries the application has
/// loaded. The linker only makes a patch depend on those that it uses.
fn taken(arguments: &str) -> Vec<String> {
    let mut chosen = vec!["-Wl,--as-needed".to_owned()];
    let mut arguments = arguments.lines();
    let mut is_static = false;
    while let Some(argument) = arguments.next() {
        match argument {
            "-Wl,-Bstatic" => is_static = true,
            "-Wl,-Bdynamic" => is_static = false,
            "-target" | "--sysroot" | "-L" | "-B" => {
                chosen.push(argument.to_owned());
                chosen.extend(arguments.next().map(str::to_owned));
            }
            "-l" => {
                let library = arguments.next().filter(|_| !is_static);
                chosen.extend(library.map(|library| format!("-l{library}")));
            }
            _ => {
                let is_wanted = argument.starts_with("-l") && !is_static
                    || argument.ends_with(".so")
                    || argument.contains(".so.")
                    || [
                        "-m64",
                        "-B",
                        "-L",
                        "-fuse-ld=",
                        "--ld-path=",
                        "--target=",
                        "--sysroot=",
                        "--gcc-toolchain=",
                    ]
                    .iter()
                    .any(|prefix| argument.starts_with(prefix));
                chosen.extend(is_wanted.then(|| argument.to_owned()));
            }
        }
    }
    chosen
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::dev::{
        code::Code,
        objects::{Object, tests::COUNT},
    };
    use object::{
        Architecture, BinaryFormat, Endianness, RelocationFlags,
        write::{Object as File, Relocation, StandardSection, Symbol, SymbolSection},
    };

    /// The symbol of a mangled name.
    pub(in crate::dev) fn symbol_of(name: &str) -> String {
        name.to_owned()
    }
    /// An object file with functions that call others, and a static with a value.
    pub(in crate::dev) fn make(functions: &[(&str, u32, &[&str])], count: Option<u64>) -> Object {
        let mut parts = Parts::new();
        for (name, code, calls) in functions {
            // A call for each one, then the rest.
            let mut bytes = [0xe8, 0, 0, 0, 0].repeat(calls.len());
            bytes.extend(code.to_le_bytes());
            let start = parts.define(name, ".text", &bytes);
            for (at, call) in calls.iter().enumerate() {
                parts.refer(
                    ".text",
                    start + at as u64 * 5 + 1,
                    call,
                    elf::R_X86_64_PLT32,
                    -4,
                );
            }
        }
        if let Some(count) = count {
            parts.define(COUNT, ".data", &count.to_le_bytes());
        }
        parts.object()
    }

    /// An object file in the making.
    struct Parts {
        file: File<'static>,
        symbols: HashMap<String, write::SymbolId>,
        sections: HashMap<String, write::SectionId>,
    }
    impl Parts {
        fn new() -> Self {
            Self {
                file: File::new(BinaryFormat::Elf, Architecture::X86_64, Endianness::Little),
                symbols: HashMap::new(),
                sections: HashMap::new(),
            }
        }
        fn section(&mut self, name: &str) -> write::SectionId {
            let section = match name {
                ".text" => StandardSection::Text,
                ".data" => StandardSection::Data,
                ".tdata" => StandardSection::Tls,
                name => {
                    let file = &mut self.file;
                    let add =
                        || file.add_section(vec![], name.as_bytes().to_vec(), SectionKind::Data);
                    return *self.sections.entry(name.to_owned()).or_insert_with(add);
                }
            };
            self.file.section_id(section)
        }
        fn symbol(&mut self, name: &str) -> write::SymbolId {
            let file = &mut self.file;
            *self.symbols.entry(name.to_owned()).or_insert_with(|| {
                file.add_symbol(Symbol {
                    name: name.into(),
                    value: 0,
                    size: 0,
                    kind: SymbolKind::Text,
                    scope: SymbolScope::Dynamic,
                    weak: false,
                    section: SymbolSection::Undefined,
                    flags: SymbolFlags::None,
                })
            })
        }
        fn define(&mut self, name: &str, section: &str, bytes: &[u8]) -> u64 {
            let (id, to) = (self.symbol(name), self.section(section));
            self.file.symbol_mut(id).kind = match section {
                ".text" => SymbolKind::Text,
                ".tdata" => SymbolKind::Tls,
                _ => SymbolKind::Data,
            };
            self.file.add_symbol_data(id, to, bytes, 4)
        }
        fn refer(&mut self, from: &str, at: u64, to: &str, kind: elf::RelocationType, addend: i64) {
            let (section, symbol) = (self.section(from), self.symbol(to));
            let relocation = Relocation {
                offset: at,
                symbol,
                addend,
                flags: RelocationFlags::Elf { r_type: kind },
            };
            self.file.add_relocation(section, relocation).unwrap();
        }
        fn object(&self) -> Object {
            Object {
                name: "app.o".into(),
                bytes: self.file.write().unwrap(),
            }
        }
    }
    /// The bytes of a section, and its relocations: place, kind, symbol and addend.
    type Read = (Vec<u8>, Vec<(u64, u8, String, i64)>);
    fn read(object: &[u8], section: &str) -> Read {
        let contents = parse(object).unwrap();
        let table = &contents.file.sections;
        let (index, _) = table.section_by_name(LE, section.as_bytes()).unwrap();
        let section = &contents.sections[index.0 - 1];
        let relocations = section.relocations.iter().map(|info| {
            let symbol = contents.symbols[info.symbol.unwrap()].name.to_owned();
            (
                info.address - section.address,
                info.kind,
                symbol,
                info.addend,
            )
        });
        (section.data.to_vec(), relocations.collect())
    }
    fn thread(address: u64, offset: u64) -> Target {
        Target {
            place: Place::Thread,
            address,
            offset,
        }
    }
    /// Place, symbol, kind and addend of a relocation.
    type Reference = (u64, &'static str, elf::RelocationType, i64);
    /// One function with these bytes and relocations, after its redirection.
    fn redirected(code: &[u8], relocations: &[Reference], outside: &Outside<'_>) -> Read {
        let mut parts = Parts::new();
        parts.define("f", ".text", code);
        for (at, to, kind, addend) in relocations {
            parts.refer(".text", *at, to, *kind, *addend);
        }
        let object = parts.object();
        let contents = parse(&object.bytes).unwrap();
        assert!(unreachable(&contents, outside).unwrap().is_empty());
        let (changed, _) = redirect(&[contents], outside).unwrap();
        read(&changed[0], ".text")
    }

    #[test]
    fn addresses_come_from_the_table() {
        let outside = HashMap::from([
            ("X", Target::new(Place::Static, 0x7000)),
            ("f2", Target::new(Place::Code, 0x9000)),
        ]);
        // lea X+8(%rip), %rcx; mov X@GOTPCREL(%rip), %rax; call f2; jne f2
        let code = [
            0x48, 0x8d, 0x0d, 0, 0, 0, 0, 0x48, 0x8b, 0x05, 0, 0, 0, 0, 0xe8, 0, 0, 0, 0, 0x0f,
            0x85, 0, 0, 0, 0,
        ];
        let relocations = [
            (3, "X", elf::R_X86_64_PC32, 4),
            (10, "X", elf::R_X86_64_REX_GOTPCRELX, -4),
            (15, "f2", elf::R_X86_64_PLT32, -4),
            (21, "f2", elf::R_X86_64_PC32, -4),
        ];
        let (bytes, relocations) = redirected(&code, &relocations, &outside);
        // The first instruction reads the address now. The others are the same.
        let mut expected = code;
        expected[1] = 0x8b;
        assert_eq!(bytes, expected);
        let near = elf::R_X86_64_PC32.0 as u8;
        assert_eq!(
            relocations,
            [
                (3, near, "rxui.address.7008".into(), -4),
                (10, near, "rxui.address.7000".into(), -4),
                (15, near, "rxui.jump.9000".into(), -4),
                (21, near, "rxui.jump.9000".into(), -4),
            ]
        );
    }
    #[test]
    fn a_pointer_in_data_is_filled_in() {
        let mut parts = Parts::new();
        parts.define("P", ".data", &[0; 8]);
        parts.refer(".data", 0, "X", elf::R_X86_64_64, 16);
        let object = parts.object();
        let outside = HashMap::from([("X", Target::new(Place::Static, 0x7000))]);
        let (changed, _) = redirect(&[parse(&object.bytes).unwrap()], &outside).unwrap();
        let (bytes, relocations) = read(&changed[0], ".data");
        assert_eq!(bytes, 0x7010_u64.to_le_bytes());
        assert_eq!(relocations, [(0, 0, String::new(), 0)]);
    }
    /// lea X@tlsld(%rip), %rdi; call __tls_get_addr; lea X@dtpoff(%rax), %rax, with a call
    /// that is direct or goes through a table.
    fn local(direct: bool) -> (Vec<u8>, Vec<Reference>) {
        let call: &[u8] = if direct { &[0xe8] } else { &[0xff, 0x15] };
        let kind = if direct {
            elf::R_X86_64_PLT32
        } else {
            elf::R_X86_64_GOTPCREL
        };
        let end = 7 + call.len() as u64;
        let first = [&[0x48, 0x8d, 0x3d, 0, 0, 0, 0][..], call, &[0; 4]].concat();
        (
            [&first[..], &[0x48, 0x8d, 0x80, 0, 0, 0, 0]].concat(),
            vec![
                (3, "X", elf::R_X86_64_TLSLD, -4),
                (end, "__tls_get_addr", kind, -4),
                (end + 7, "X", elf::R_X86_64_DTPOFF32, 0),
            ],
        )
    }
    #[test]
    fn thread_locals_are_found_from_the_block_of_the_executable() {
        let outside = HashMap::from([("X", thread(0, 24_u64.wrapping_neg()))]);
        for direct in [true, false] {
            let (code, relocations) = local(direct);
            let (bytes, relocations) = redirected(&code, &relocations, &outside);
            let end = relocations[1].0 as usize;
            assert_eq!(bytes[end - 1], 0xe8);
            assert_eq!(bytes[end + 7..], (-24_i32).to_le_bytes());
            let near = elf::R_X86_64_PC32.0 as u8;
            let find = "rxui.thread.0.0".to_owned();
            assert_eq!(relocations[0], (3, near, find.clone(), -4));
            assert_eq!(relocations[1], (end as u64, near, find, -4));
            assert_eq!(relocations[2].1, 0);
        }
    }
    #[test]
    fn a_thread_local_of_a_patch_is_found_by_its_entry() {
        // data16 lea X@tlsgd(%rip), %rdi; data16 data16 rex.W call __tls_get_addr
        let code = [
            0x66, 0x48, 0x8d, 0x3d, 0, 0, 0, 0, 0x66, 0x66, 0x48, 0xe8, 0, 0, 0, 0,
        ];
        let relocations = [
            (4, "X", elf::R_X86_64_TLSGD, -4),
            (12, "__tls_get_addr", elf::R_X86_64_PLT32, -4),
        ];
        let outside = HashMap::from([("X", thread(0x5000, 8))]);
        let (bytes, relocations) = redirected(&code, &relocations, &outside);
        assert_eq!(bytes, code);
        assert_eq!(relocations[1].2, "rxui.thread.5000.8");

        let mut table = Table::default();
        table.thread(0x5000, 8).unwrap();
        let (code, relocations) = read(&table.object().unwrap(), ".text");
        assert_eq!(code[6..14], 0x5000_u64.to_le_bytes());
        assert_eq!(code[23..27], 8_i32.to_le_bytes());
        assert_eq!(relocations[0].0, 16);
        assert_eq!(relocations[0].2, "__tls_get_addr");
    }
    #[test]
    fn one_call_for_two_blocks_cannot_use_both() {
        let (mut code, mut relocations) = local(true);
        code.extend([0x48, 0x8d, 0x80, 0, 0, 0, 0]);
        relocations.push((22, "Y", elf::R_X86_64_DTPOFF32, 0));
        let mut parts = Parts::new();
        parts.define("f", ".text", &code);
        for (at, to, kind, addend) in relocations {
            parts.refer(".text", at, to, kind, addend);
        }
        let object = parts.object();
        let contents = parse(&object.bytes).unwrap();
        let found = |y| {
            let mut outside = HashMap::from([("X", thread(0, 8))]);
            outside.extend(y);
            unreachable(&contents, &outside).unwrap()
        };
        assert!(found(Some(("Y", thread(0, 16)))).is_empty());
        assert_eq!(found(Some(("Y", thread(0x5000, 16)))), ["X", "X", "Y"]);
        // `Y` is new in this patch.
        assert_eq!(found(None), ["X", "X"]);
    }
    /// mov X@gottpoff(%rip), %rax
    const DISTANCE: [u8; 7] = [0x48, 0x8b, 0x05, 0, 0, 0, 0];
    fn distance(outside: &Outside<'_>) -> Result<Vec<String>, String> {
        let mut parts = Parts::new();
        parts.define("f", ".text", &DISTANCE);
        parts.refer(".text", 3, "X", elf::R_X86_64_GOTTPOFF, -4);
        let object = parts.object();
        let contents = parse(&object.bytes).unwrap();
        let found = unreachable(&contents, outside).map_err(|error| error.to_string())?;
        Ok(found.into_iter().map(str::to_owned).collect())
    }
    #[test]
    fn a_distance_from_the_thread_comes_from_the_table() {
        let outside = HashMap::from([("X", thread(0, 16_u64.wrapping_neg()))]);
        assert_eq!(distance(&outside), Ok(vec![]));
        let relocations = [(3, "X", elf::R_X86_64_GOTTPOFF, -4)];
        let (bytes, relocations) = redirected(&DISTANCE, &relocations, &outside);
        assert_eq!(bytes, DISTANCE);
        let near = elf::R_X86_64_PC32.0 as u8;
        let entry = "rxui.address.fffffffffffffff0".to_owned();
        assert_eq!(relocations, [(3, near, entry, -4)]);
    }
    #[test]
    fn what_is_not_known_is_refused() {
        let outside = HashMap::from([("X", Target::new(Place::Static, 0x7000))]);
        let check = |code: &[u8], at, kind, addend| {
            let mut parts = Parts::new();
            parts.define("f", ".text", code);
            parts.refer(".text", at, "X", kind, addend);
            let object = parts.object();
            let contents = parse(&object.bytes).unwrap();
            let found = unreachable(&contents, &outside);
            found
                .map(|names| names.len())
                .map_err(|error| error.to_string())
        };
        let near = elf::R_X86_64_PC32;
        // mov X(%rip), %eax and movl $1, X(%rip)
        assert_eq!(check(&[0x90, 0x8b, 0x05, 0, 0, 0, 0], 3, near, -4), Ok(1));
        assert_eq!(
            check(&[0xc7, 0x05, 0, 0, 0, 0, 1, 0, 0, 0], 2, near, -8),
            Ok(1)
        );
        // vpermb X(%rip), %zmm0, %zmm1 ends like a `lea`.
        let vector = [0x62, 0xf2, 0x7d, 0x48, 0x8d, 0x0d, 0, 0, 0, 0];
        assert_eq!(check(&vector, 6, near, -4), Ok(1));
        assert_eq!(
            check(&[0; 8], 0, elf::R_X86_64_GOTPC32_TLSDESC, -4),
            Err("new code has a relocation of unknown type 34".into())
        );
        let code = Target::new(Place::Code, 0x9000);
        let outside = HashMap::from([("X", code)]);
        let mut parts = Parts::new();
        parts.define("f", ".text", &[0x8b, 0x05, 0, 0, 0, 0]);
        parts.refer(".text", 2, "X", near, -4);
        let object = parts.object();
        let contents = parse(&object.bytes).unwrap();
        assert!(unreachable(&contents, &outside).is_err());
        // The thread-local of a patch has no distance that another patch could know.
        let own = HashMap::new();
        assert!(distance(&own).is_err());
        assert_eq!(
            distance(&HashMap::from([("X", thread(0x5000, 8))])),
            Ok(vec!["X".to_owned()])
        );
    }
    #[test]
    fn a_constant_ends_before_the_next_one() {
        // Two functions that read the first of these constants, by a label and by the
        // section.
        let constants = |second: &[u8]| {
            let mut parts = Parts::new();
            let name = b".rodata.str1.1".to_vec();
            let section = parts.file.add_section(vec![], name, SectionKind::Data);
            let flags = elf::SHF_ALLOC | elf::SHF_MERGE | elf::SHF_STRINGS;
            *parts.file.section_flags_mut(section) = object::SectionFlags::Elf {
                sh_type: elf::SHT_PROGBITS,
                sh_flags: flags,
            };
            parts.sections.insert(".rodata.str1.1".into(), section);
            parts.define(".L0", ".rodata.str1.1", b"one\0");
            let label = parts.symbol(".L0");
            parts.file.symbol_mut(label).size = 0;
            let whole = parts.file.section_symbol(section);
            parts.symbols.insert("whole".into(), whole);
            parts.file.append_section_data(section, second, 1);
            for (name, to) in [("_f", ".L0"), ("_g", "whole")] {
                let start = parts.define(name, ".text", &[0x48, 0x8b, 0x05, 0, 0, 0, 0]);
                parts.refer(".text", start + 3, to, elf::R_X86_64_PC32, -4);
            }
            let object = parts.object();
            let contents = parse(&object.bytes).unwrap();
            let symbols = contents.symbols.iter();
            let first = symbols.filter(|symbol| contents.bytes_of(symbol) == b"one\0");
            (first.count(), Code::read(&contents))
        };
        let (count, old) = constants(b"two\0");
        assert_eq!(count, 2);
        assert!(old.changed(&constants(b"three\0").1).is_empty());
    }
    #[test]
    fn code_for_the_start_does_not_run_again() {
        let mut parts = Parts::new();
        parts.define("f", ".text", &[0xc3]);
        parts.define("INIT", ".init_array.00100", &[0; 8]);
        parts.refer(".init_array.00100", 0, "f", elf::R_X86_64_64, 0);
        let object = parts.object();
        let outside = HashMap::new();
        let (changed, _) = redirect(&[parse(&object.bytes).unwrap()], &outside).unwrap();
        let contents = parse(&changed[0]).unwrap();
        let sections = &contents.file.sections;
        let names: Vec<_> = sections
            .iter()
            .map(|section| sections.section_name(LE, section).unwrap())
            .collect();
        assert!(!names.contains(&&b".init_array.00100"[..]));
        let (_, relocations) = read(&changed[0], ".rxui_init");
        assert_eq!(relocations.len(), 1);
    }
    #[test]
    fn thread_locals_end_at_the_thread_pointer() {
        let block =
            |address: u64, size: u64, align: u64| distance_from_thread(address, size, align) as i64;
        assert_eq!(block(0x1000, 0x40, 8), -0x40);
        assert_eq!(block(0x1000, 0x44, 8), -0x48);
        assert_eq!(block(0x54580, 0xa0, 0x40), -0xc0);
        // The address of the block need not be aligned itself.
        assert_eq!(block(0x1010, 0x20, 0x20), -0x30);
    }
    #[test]
    fn the_linker_and_the_system_libraries_are_taken_from_the_first_link() {
        let arguments = "-m64\na.o\n-Wl,-Bstatic\n-lown\n/x/libdep.rlib\n-Wl,-Bdynamic\n-lxcb\n\
                         -L\n/lib\n-B/x/gcc-ld\n-fuse-ld=lld\n-o\nmain\n-Wl,--gc-sections\n-pie";
        assert_eq!(
            taken(arguments),
            [
                "-Wl,--as-needed",
                "-m64",
                "-lxcb",
                "-L",
                "/lib",
                "-B/x/gcc-ld",
                "-fuse-ld=lld"
            ]
        );
        let executable = |arguments: &str| {
            let arguments = arguments.split(' ').map(str::to_owned).collect();
            executable(arguments).map_err(|error| error.to_string())
        };
        assert_eq!(
            executable("-Wl,--gc-sections -pie").unwrap(),
            [
                "-pie",
                "-Wl,--no-gc-sections",
                "-Wl,--export-dynamic-symbol=main"
            ]
        );
        assert!(
            executable("--gc-sections -pie")
                .unwrap_err()
                .contains("C compiler")
        );
        assert!(
            executable("-static-pie -Wl,-x")
                .unwrap_err()
                .contains("static libc")
        );
    }
}
