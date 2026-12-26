//! Finds types whose values from old code do not fit new code.
//!
//! rustc describes every type that a function uses in the debug information: size, fields
//! with their offsets and types, and variants. A patch may only load if no type that the
//! running code knows has another description now.
use super::{
    format::source_name,
    objects::{Contents, Failure, is_entry, readable},
    wrapper::hash,
};
use gimli::{
    AttributeValue, DW_AT_byte_size, DW_AT_const_value, DW_AT_count, DW_AT_data_member_location,
    DW_AT_discr_value, DW_AT_linkage_name, DW_AT_location, DW_AT_name, DW_AT_type,
    DW_AT_upper_bound, DwAt, DwarfSections, EndianSlice, LittleEndian, UnitOffset,
};
use std::collections::{HashMap, HashSet};

type Reader<'a> = EndianSlice<'a, LittleEndian>;
type Entry<'a> = gimli::DebuggingInformationEntry<Reader<'a>>;
type Unit<'a> = gimli::Unit<Reader<'a>>;
type Dwarf<'a> = gimli::Dwarf<Reader<'a>>;

/// Hashes of descriptions, by name. Types in different blocks of a function can share one.
#[derive(Debug, Default)]
pub(super) struct Layouts {
    /// Fields and variants of types, and methods of trait objects.
    types: HashMap<String, HashSet<u64>>,
    /// Types of statics, by symbol.
    statics: HashMap<String, HashSet<u64>>,
    /// Parameters of trait methods, by readable name.
    methods: HashMap<String, HashSet<u64>>,
    /// The ones that a trait object can call.
    called: HashSet<String>,
    /// What each function captured that `subsecond` can replace, by symbol.
    captures: HashMap<String, HashSet<u64>>,
}
impl Layouts {
    pub(super) fn merge(&mut self, other: Self) {
        for (into, from) in [
            (&mut self.types, other.types),
            (&mut self.statics, other.statics),
            (&mut self.methods, other.methods),
            (&mut self.captures, other.captures),
        ] {
            for (name, hashes) in from {
                into.entry(name).or_default().extend(hashes);
            }
        }
        self.called.extend(other.called);
    }
    /// Adds what a patch brought. The next one replaces the new functions, and not the `stale`
    /// ones with the same names.
    pub(super) fn merge_patch(&mut self, other: Self, stale: &HashSet<String>) {
        for entry in stale {
            self.captures.remove(source_name(entry));
        }
        self.merge(other);
    }
    /// Whether new code can use what this function captured in the running code. Object files
    /// that did not change are not in `new`.
    pub(super) fn same_captures(&self, new: &Self, entry: &str) -> bool {
        let entry = source_name(entry);
        let new = new.captures.get(entry);
        new.is_none_or(|new| {
            self.captures
                .get(entry)
                .is_some_and(|old| new.is_subset(old))
        })
    }
    /// Forgets the types of statics that start again.
    pub(super) fn forget_statics(&mut self, symbols: &[String]) {
        for symbol in symbols {
            self.statics.remove(source_name(symbol));
        }
    }
    /// Why values from the code of `self` do not fit the code of `new`.
    pub(super) fn conflict(&self, new: &Self) -> Option<String> {
        let changed = |old: &HashMap<String, HashSet<u64>>, name: &str, hashes: &HashSet<u64>| {
            old.get(name).is_some_and(|old| !hashes.is_subset(old))
        };
        // `Option<Item>` changes with `Item`, which has the shorter name.
        let types = new.types.iter();
        let types = types.filter(|(name, hashes)| changed(&self.types, name, hashes));
        if let Some((name, _)) = types.min_by_key(|(name, _)| (name.len(), *name)) {
            return Some(match name.strip_prefix(TRAIT_OBJECT) {
                Some(name) => format!("the methods of `{name}` changed"),
                None => format!("the fields of `{name}` changed"),
            });
        }
        let mut methods = new.methods.iter();
        let method = methods.find(|(name, hashes)| {
            self.called.contains(*name) && changed(&self.methods, name, hashes)
        })?;
        Some(format!("the parameters of `{}` changed", method.0))
    }
    /// Whether a trait object can call this function, by readable name.
    pub(super) fn is_called(&self, function: &str) -> bool {
        self.called.contains(function)
    }
    /// Whether a static has the type that the running code gave it.
    pub(super) fn same_static(&self, new: &Self, symbol: &str) -> bool {
        let old = self.statics.get(source_name(symbol));
        old.is_some() && old == new.statics.get(source_name(symbol))
    }

    /// Describes the types in one object file.
    pub(super) fn read(contents: &Contents<'_>) -> Result<Self, Failure> {
        let sections = DwarfSections::load(|section| contents.debug_section(section.name()))?;
        let dwarf: Dwarf<'_> = sections.borrow(|section| EndianSlice::new(section, LittleEndian));
        let mut layouts = Self::default();
        let mut units = dwarf.units();
        while let Some(header) = units.next()? {
            let unit = dwarf.unit(header)?;
            layouts.read_unit(&dwarf, &unit, contents)?;
        }
        Ok(layouts)
    }
    fn read_unit(
        &mut self,
        dwarf: &Dwarf<'_>,
        unit: &Unit<'_>,
        contents: &Contents<'_>,
    ) -> gimli::Result<()> {
        let mut types = Types::default();
        let mut entries = unit.entries();
        while let Some(entry) = entries.next_dfs()? {
            types.add(dwarf, unit, entry)?;
        }
        let hash_of = |parts: &[Part]| {
            let mut text = String::new();
            for part in parts {
                match part {
                    Part::Text(part) => text.push_str(part),
                    Part::Type(offset) => text.push_str(&types.name(*offset, 0)),
                }
                text.push(';');
            }
            hash(&text)
        };
        for node in &types.nodes {
            // Each closure is a type of its own, which only code from its own build uses.
            if !has_closure(&node.name) {
                let hashes = self.types.entry(node.name.clone()).or_default();
                hashes.insert(hash_of(&node.parts));
            }
        }
        for (symbol, parts) in &types.methods {
            let hashes = self.methods.entry(readable(symbol)).or_default();
            hashes.insert(hash_of(parts));
        }
        for (symbol, kind) in &types.entries {
            let mut text = String::new();
            types.describe(*kind, 0, &mut text);
            let hashes = self.captures.entry(symbol.clone()).or_default();
            hashes.insert(hash(&text));
        }
        for variable in &types.variables {
            let kind = types.names.get(&variable.kind);
            if let Some(symbol) = &variable.symbol {
                let kind = hash(&types.name(variable.kind, 0));
                self.statics.entry(symbol.clone()).or_default().insert(kind);
            } else if let Some(kind) = kind.and_then(|kind| kind.strip_suffix("::{vtable_type}"))
                && !kind.contains("{closure")
                && let Some(address) = variable.address
                && let Some(size) = types.sizes.get(&variable.kind)
            {
                // Dropping, size and alignment come first.
                // The name does not say which crate has this copy of a method.
                let methods = contents.targets(address + 24..address + size);
                let methods: Vec<_> = methods.into_iter().map(readable).collect();
                let hashes = self.types.entry(format!("{TRAIT_OBJECT}{kind}"));
                hashes.or_default().insert(hash(&methods));
                self.called.extend(methods);
            }
        }
        Ok(())
    }
}
/// Whether a type is a closure, or contains one by its name.
fn has_closure(name: &str) -> bool {
    name.contains("{closure") || name.contains("_env#")
}
/// Before the names of trait objects among the types.
const TRAIT_OBJECT: &str = "dyn ";

/// What one unit of the debug information says.
#[derive(Default)]
struct Types {
    /// Entries around the current one.
    scopes: Vec<Scope>,
    names: HashMap<UnitOffset, String>,
    sizes: HashMap<UnitOffset, u64>,
    arrays: HashMap<UnitOffset, (UnitOffset, u64)>,
    nodes: Vec<Node>,
    /// Indexes of the nodes.
    places: HashMap<UnitOffset, usize>,
    pointers: HashMap<UnitOffset, UnitOffset>,
    /// Functions that `subsecond` can replace, with the type of the first parameter, which has
    /// what they captured.
    entries: Vec<(String, UnitOffset)>,
    /// The symbols of functions whose first parameter has not come yet.
    starts: Vec<Option<String>>,
    methods: Vec<(String, Vec<Part>)>,
    variables: Vec<Variable>,
}
struct Scope {
    depth: isize,
    path: String,
    inside: Inside,
}
/// What the members and parameters in a scope belong to.
#[derive(Clone, Copy)]
enum Inside {
    Nothing,
    Node(usize),
    Method(usize),
    /// Before the first parameter.
    Entry(usize),
    Array(UnitOffset),
}
struct Node {
    name: String,
    parts: Vec<Part>,
}
enum Part {
    Text(String),
    Type(UnitOffset),
}
struct Variable {
    symbol: Option<String>,
    kind: UnitOffset,
    address: Option<u64>,
}
impl Types {
    fn add(&mut self, dwarf: &Dwarf<'_>, unit: &Unit<'_>, entry: &Entry<'_>) -> gimli::Result<()> {
        while self
            .scopes
            .last()
            .is_some_and(|scope| scope.depth >= entry.depth())
        {
            self.scopes.pop();
        }
        let text = |attribute: DwAt| {
            let value = entry.attr_value(attribute)?;
            let text = dwarf.attr_string(unit, value).ok()?;
            Some(String::from_utf8_lossy(text.slice()).into_owned())
        };
        let number = |attribute: DwAt| {
            let value = entry.attr_value(attribute)?;
            value.udata_value().map(i128::from).or(match value {
                AttributeValue::Block(bytes) => Some(i128::from(hash(&bytes.slice()))),
                value => value.sdata_value().map(i128::from),
            })
        };
        let kind = match entry.attr_value(DW_AT_type) {
            Some(AttributeValue::UnitRef(offset)) => Some(offset),
            _ => None,
        };
        let (path, inside) = match self.scopes.last() {
            Some(scope) => (scope.path.as_str(), scope.inside),
            None => ("", Inside::Nothing),
        };
        let mut next = (path.to_owned(), inside);
        match entry.tag() {
            gimli::DW_TAG_namespace => {
                next = (
                    join(path, &text(DW_AT_name).unwrap_or_default()),
                    Inside::Nothing,
                );
            }
            gimli::DW_TAG_structure_type
            | gimli::DW_TAG_union_type
            | gimli::DW_TAG_enumeration_type => {
                let name = join(path, &text(DW_AT_name).unwrap_or_default());
                let size = number(DW_AT_byte_size).unwrap_or(-1);
                self.names.insert(entry.offset(), name.clone());
                self.sizes
                    .insert(entry.offset(), size.try_into().unwrap_or(0));
                next = (name.clone(), Inside::Node(self.nodes.len()));
                self.places.insert(entry.offset(), self.nodes.len());
                let parts = vec![Part::Text(format!("{} {size}", entry.tag()))];
                self.nodes.push(Node { name, parts });
            }
            gimli::DW_TAG_array_type => {
                if let Some(kind) = kind {
                    self.arrays.insert(entry.offset(), (kind, 0));
                }
                next.1 = Inside::Array(entry.offset());
            }
            gimli::DW_TAG_subrange_type => {
                if let Inside::Array(array) = inside
                    && let Some((_, count)) = self.arrays.get_mut(&array)
                {
                    let bound = number(DW_AT_count).or(number(DW_AT_upper_bound));
                    *count = hash(&(*count, bound));
                }
            }
            gimli::DW_TAG_member | gimli::DW_TAG_enumerator | gimli::DW_TAG_variant => {
                if let Inside::Node(node) = inside {
                    let parts = &mut self.nodes[node].parts;
                    parts.push(Part::Text(format!(
                        "{} {:?} {:?} {:?} {:?}",
                        entry.tag(),
                        text(DW_AT_name),
                        number(DW_AT_data_member_location),
                        number(DW_AT_discr_value),
                        number(DW_AT_const_value),
                    )));
                    parts.extend(kind.map(Part::Type));
                }
            }
            gimli::DW_TAG_subprogram => {
                next.1 = Inside::Nothing;
                // The methods of trait implementations.
                if let Some(symbol) = text(DW_AT_linkage_name).filter(|name| is_entry(name)) {
                    next.1 = Inside::Entry(self.starts.len());
                    self.starts.push(Some(symbol));
                } else if let Some(symbol) = text(DW_AT_linkage_name)
                    && (symbol.starts_with("_RNvX") || symbol.starts_with("_RNvY"))
                {
                    next.1 = Inside::Method(self.methods.len());
                    let result = kind.map(Part::Type).into_iter().collect();
                    self.methods.push((symbol, result));
                }
            }
            gimli::DW_TAG_formal_parameter => {
                if let Inside::Method(method) = inside {
                    self.methods[method].1.extend(kind.map(Part::Type));
                }
                if let Inside::Entry(start) = inside
                    && let Some(kind) = kind
                    && let Some(symbol) = self.starts[start].take()
                {
                    self.entries.push((symbol, kind));
                }
            }
            gimli::DW_TAG_variable => {
                let address = match entry.attr_value(DW_AT_location) {
                    Some(AttributeValue::Exprloc(expression)) => {
                        let mut operations = expression.operations(unit.encoding());
                        match operations.next() {
                            Ok(Some(gimli::Operation::Address { address })) => Some(address),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                let symbol = text(DW_AT_linkage_name);
                if let Some(kind) = kind
                    && (symbol.is_some() || address.is_some())
                {
                    self.variables.push(Variable {
                        symbol,
                        kind,
                        address,
                    });
                }
            }
            _ => {
                if let (gimli::DW_TAG_pointer_type, Some(kind)) = (entry.tag(), kind) {
                    self.pointers.insert(entry.offset(), kind);
                }
                // Pointers and numbers have a name, and neither fields nor a path.
                if let Some(name) = text(DW_AT_name) {
                    self.names.insert(entry.offset(), name);
                }
                if entry.tag() != gimli::DW_TAG_variant_part {
                    next.1 = Inside::Nothing;
                }
            }
        }
        if entry.has_children() {
            let (path, inside) = next;
            self.scopes.push(Scope {
                depth: entry.depth(),
                path,
                inside,
            });
        }
        Ok(())
    }
    /// Writes what a type contains, also behind pointers. Types without closures only have their
    /// name here, because [`Layouts::conflict`] compares them.
    fn describe(&self, offset: UnitOffset, depth: u32, text: &mut String) {
        let name = self.name(offset, 0);
        text.push_str(&name);
        text.push(';');
        if !has_closure(&name) || depth > 16 {
            return;
        }
        if let Some(target) = self.pointers.get(&offset) {
            self.describe(*target, depth + 1, text);
        }
        let node = self.places.get(&offset).map(|at| &self.nodes[*at]);
        for part in node.into_iter().flat_map(|node| &node.parts) {
            match part {
                Part::Text(part) => text.push_str(part),
                Part::Type(kind) => self.describe(*kind, depth + 1, text),
            }
        }
    }
    fn name(&self, offset: UnitOffset, depth: u32) -> String {
        if let Some(name) = self.names.get(&offset) {
            return name.clone();
        }
        match self.arrays.get(&offset) {
            Some((element, count)) if depth < 16 => {
                format!("[{}; {count}]", self.name(*element, depth + 1))
            }
            _ => String::new(),
        }
    }
}
fn join(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.to_owned()
    } else {
        format!("{path}::{name}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dev::format::tests::symbol_of;

    fn layouts(types: &[(&str, u64)], methods: &[(&str, u64)], called: &[&str]) -> Layouts {
        let map = |entries: &[(&str, u64)]| {
            let entries = entries.iter();
            entries
                .map(|(name, hash)| ((*name).to_owned(), HashSet::from([*hash])))
                .collect()
        };
        Layouts {
            types: map(types),
            statics: HashMap::new(),
            methods: map(methods),
            called: called.iter().map(|name| (*name).to_owned()).collect(),
            captures: HashMap::new(),
        }
    }
    #[test]
    fn the_changed_type_itself_is_named() {
        let old = layouts(&[("Option<Item>", 1), ("Item", 1), ("Other", 1)], &[], &[]);
        let same = layouts(&[("Item", 1), ("New", 5)], &[], &[]);
        assert_eq!(old.conflict(&same), None);
        let new = layouts(&[("Option<Item>", 2), ("Item", 2), ("Other", 1)], &[], &[]);
        let expected = "the fields of `Item` changed";
        assert_eq!(old.conflict(&new).as_deref(), Some(expected));
        let old = layouts(&[("dyn <A as B>", 1)], &[], &[]);
        let new = layouts(&[("dyn <A as B>", 2)], &[], &[]);
        let expected = "the methods of `<A as B>` changed";
        assert_eq!(old.conflict(&new).as_deref(), Some(expected));
    }
    #[test]
    fn parameters_only_matter_where_old_code_calls_the_method() {
        let new = layouts(&[], &[("A::b", 2)], &[]);
        assert_eq!(layouts(&[], &[("A::b", 1)], &[]).conflict(&new), None);
        let old = layouts(&[], &[("A::b", 1)], &["A::b"]);
        let expected = "the parameters of `A::b` changed";
        assert_eq!(old.conflict(&new).as_deref(), Some(expected));
    }
    #[test]
    fn a_function_that_captured_something_else_is_not_replaced() {
        let with = |hash| Layouts {
            captures: HashMap::from([("_RNvC3app4call".into(), HashSet::from([hash]))]),
            ..Layouts::default()
        };
        let entry = &symbol_of("_RNvC3app4call");
        let mut old = with(1);
        assert!(old.same_captures(&with(1), entry));
        assert!(old.same_captures(&Layouts::default(), entry));
        assert!(!old.same_captures(&with(2), entry));
        assert!(!Layouts::default().same_captures(&with(2), entry));
        old.merge_patch(with(2), &HashSet::from([entry.clone()]));
        assert!(old.same_captures(&with(2), entry) && !old.same_captures(&with(1), entry));
    }
    #[test]
    fn a_static_with_another_type_does_not_stay() {
        let with = |kind| Layouts {
            statics: HashMap::from([("_RNvC3app5COUNT".into(), HashSet::from([kind]))]),
            ..Layouts::default()
        };
        let symbol = &symbol_of("_RNvC3app5COUNT");
        let mut old = with(1);
        assert!(old.same_static(&with(1), symbol));
        assert!(!old.same_static(&with(2), symbol));
        old.forget_statics(std::slice::from_ref(symbol));
        assert!(!old.same_static(&with(1), symbol));
    }
}
