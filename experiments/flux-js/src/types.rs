//! How each Rust type is held as a JavaScript value, and the operations
//! that follow from a type alone: copies, equality, order and text.
//!
//! | Rust | JavaScript |
//! | --- | --- |
//! | integers, floats, `char` | number, or BigInt above 32 bits |
//! | `str`, `String` | string |
//! | tuple | array that is never changed in place |
//! | array, slice, `Vec`, `VecDeque` | array |
//! | `HashMap`, `BTreeMap` | Map with primitive keys |
//! | `HashSet`, `BTreeSet` | Set with primitive keys |
//! | `Option<T>` | the payload or `null` |
//! | `Result<T, E>` | `[0, value]` or `[1, error]` |
//! | struct | object with the field names |
//! | enum | variant number, or `[variant, ...fields]` if any has fields |
//! | closure, function | function |
//! | `&T`, `Box<T>` | the same as `T` |
//! | `Rc<T>`, `Arc<T>` | a shared object with a `value` property |
//! | `&mut T` | the object itself, or a cell with a `value` property |
//!
//! Every type without a row here is rejected.
use crate::stdlib;
use flux_hir::{Derive, FunctionId, Hir, Owner, StructId};
use flux_mir::{Body, FileMir, PlaceTy, ProjectionElem, eval::Value};
use flux_ty::{
    ClosureArgs, ClosureKind, FloatTy, GenericArgs, Instance, IntTy, Mutability, Signatures, Ty,
    TyKind,
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    fmt::Write,
};

pub type Res<T = String> = Result<T, String>;

/// The part of a type that decides its representation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Unit,
    Never,
    Bool,
    Char,
    Int(IntTy),
    Float(FloatTy),
    Text,
    Tuple(GenericArgs),
    /// An array, slice or vector.
    List(Ty),
    Map(Ty, Ty),
    Entry(Ty),
    Set(Ty),
    Option(Ty),
    Result(Ty, Ty),
    /// -1, 0 or 1.
    Ordering,
    Record(StructId),
    Enum(StructId),
    /// `a..b` and its relatives, as a record that is also an iterator.
    Range(&'static str, Option<Ty>),
    Function,
    Iter(&'static str, GenericArgs),
    Cell(Ty),
    Ref(Mutability, Ty),
    /// `Box` and `Reverse` add nothing to what they hold.
    Same(Ty),
    Shared(Ty),
    /// Other library values with one use each.
    Library(&'static str),
    Unsupported,
}

// The defining module distinguishes library types of the same name.
const LIBRARY: &[(&str, &str)] = &[
    ("alloc::string::String", "String"),
    ("alloc::vec::Vec", "Vec"),
    ("core::option::Option", "Option"),
    ("core::result::Result", "Result"),
    ("core::cmp::Ordering", "Ordering"),
    ("core::cmp::Reverse", "Reverse"),
    ("alloc::boxed::Box", "Box"),
    ("alloc::rc::Rc", "Rc"),
    ("alloc::sync::Arc", "Arc"),
    ("alloc::collections::vec_deque::VecDeque", "VecDeque"),
    ("alloc::collections::vec_deque::Iter", "deque::Iter"),
    ("alloc::collections::vec_deque::IterMut", "deque::IterMut"),
    ("alloc::collections::vec_deque::IntoIter", "deque::IntoIter"),
    ("alloc::collections::btree_map::BTreeMap", "BTreeMap"),
    ("alloc::collections::btree_map::Entry", "Entry"),
    ("std::collections::hash_map::Entry", "Entry"),
    ("alloc::collections::btree_set::BTreeSet", "BTreeSet"),
    ("std::collections::hash_map::HashMap", "HashMap"),
    ("std::collections::hash_set::HashSet", "HashSet"),
    ("alloc::collections::btree_map::Iter", "btree::Iter"),
    ("alloc::collections::btree_map::IntoIter", "btree::IntoIter"),
    ("alloc::collections::btree_map::Keys", "btree::Keys"),
    ("alloc::collections::btree_map::Values", "btree::Values"),
    (
        "alloc::collections::btree_map::ValuesMut",
        "btree::ValuesMut",
    ),
    ("alloc::collections::btree_map::IterMut", "btree::IterMut"),
    ("alloc::collections::btree_set::Iter", "btree::Iter"),
    ("alloc::collections::btree_set::IntoIter", "btree::IntoIter"),
    ("std::collections::hash_map::Iter", "hash::Iter"),
    ("std::collections::hash_map::IntoIter", "hash::IntoIter"),
    ("std::collections::hash_map::Keys", "hash::Keys"),
    ("std::collections::hash_map::Values", "hash::Values"),
    ("std::collections::hash_map::ValuesMut", "hash::ValuesMut"),
    ("std::collections::hash_map::IterMut", "hash::IterMut"),
    ("std::collections::hash_set::Iter", "hash::Iter"),
    ("std::collections::hash_set::IntoIter", "hash::IntoIter"),
    ("std::hash::RandomState", "RandomState"),
    ("core::cell::Cell", "Cell"),
    ("core::cell::RefCell", "RefCell"),
    ("core::cell::RefMut", "RefMut"),
    ("core::ops::range::Range", "Range"),
    ("core::ops::range::RangeInclusive", "RangeInclusive"),
    ("core::ops::range::RangeFrom", "RangeFrom"),
    ("core::ops::range::RangeTo", "RangeTo"),
    ("core::ops::range::RangeToInclusive", "RangeToInclusive"),
    ("core::ops::range::Bound", "Bound"),
    ("core::ops::range::RangeFull", "RangeFull"),
    ("core::slice::Iter", "slice::Iter"),
    ("core::slice::IterMut", "slice::IterMut"),
    ("core::slice::Windows", "slice::Windows"),
    ("core::slice::Chunks", "slice::Chunks"),
    ("core::slice::ChunksExact", "slice::ChunksExact"),
    ("core::array::IntoIter", "array::IntoIter"),
    ("alloc::vec::IntoIter", "vec::IntoIter"),
    ("alloc::vec::Drain", "vec::Drain"),
    ("alloc::vec::Splice", "vec::Splice"),
    ("core::str::EncodeUtf16", "EncodeUtf16"),
    ("core::option::IntoIter", "option::IntoIter"),
    ("core::option::Iter", "option::Iter"),
    ("core::str::Chars", "Chars"),
    ("core::str::CharIndices", "CharIndices"),
    ("core::str::Bytes", "Bytes"),
    ("core::str::Split", "Split"),
    ("core::str::SplitInclusive", "SplitInclusive"),
    ("core::str::SplitN", "SplitN"),
    ("core::str::SplitWhitespace", "SplitWhitespace"),
    ("core::str::Lines", "Lines"),
    ("core::iter::Map", "Map"),
    ("core::iter::Filter", "Filter"),
    ("core::iter::FilterMap", "FilterMap"),
    ("core::iter::Enumerate", "Enumerate"),
    ("core::iter::Rev", "Rev"),
    ("core::iter::Zip", "Zip"),
    ("core::iter::Chain", "Chain"),
    ("core::iter::Take", "Take"),
    ("core::iter::Skip", "Skip"),
    ("core::iter::TakeWhile", "TakeWhile"),
    ("core::iter::SkipWhile", "SkipWhile"),
    ("core::iter::MapWhile", "MapWhile"),
    ("core::iter::StepBy", "StepBy"),
    ("core::iter::Peekable", "Peekable"),
    ("core::iter::Cloned", "Cloned"),
    ("core::iter::Copied", "Copied"),
    ("core::iter::Flatten", "Flatten"),
    ("core::iter::FlatMap", "FlatMap"),
    ("core::iter::Inspect", "Inspect"),
    ("core::iter::Fuse", "Fuse"),
    ("core::iter::Scan", "Scan"),
    ("core::iter::Once", "Once"),
    ("core::iter::Empty", "Empty"),
    ("core::iter::FromFn", "FromFn"),
    ("core::iter::Successors", "Successors"),
    ("core::iter::RepeatN", "RepeatN"),
    ("core::fmt::Formatter", "Formatter"),
    ("core::fmt::Arguments", "Arguments"),
    ("core::fmt::Error", "fmt::Error"),
    ("core::fmt::rt::Argument", "Argument"),
    ("core::fmt::rt::Placeholder", "Placeholder"),
    ("core::fmt::rt::Count", "Count"),
    ("core::fmt::builders::DebugStruct", "DebugStruct"),
    ("core::fmt::builders::DebugTuple", "DebugTuple"),
    ("core::num::ParseIntError", "ParseIntError"),
    ("core::float::ParseFloatError", "ParseFloatError"),
    ("core::num::TryFromIntError", "TryFromIntError"),
    ("core::panicking::AssertKind", "AssertKind"),
    ("core::marker::PhantomData", "PhantomData"),
    ("core::convert::Infallible", "Infallible"),
];

#[derive(Default)]
struct State {
    names: HashMap<Instance, String>,
    queue: VecDeque<(Instance, String)>,
    tables: Vec<String>,
    helpers: BTreeSet<&'static str>,
    library: HashMap<StructId, Option<&'static str>>,
    supported: HashMap<Ty, bool>,
}

pub struct Program<'a> {
    pub hir: &'a Hir,
    pub sigs: &'a Signatures,
    pub mir: &'a FileMir,
    /// A body without code. Flux exposes type normalization and trait
    /// selection through the substitution of whole bodies.
    probe: Body,
    /// Whether the function being compiled formats with options.
    pub options: Cell<bool>,
    pub app: bool,
    /// Preserve offsets through byte subslices when the program uses align_to.
    pub align: bool,
    pub maps: Cell<bool>,
    state: RefCell<State>,
}

// The web ABI has 32-bit indices. Narrow big integers before converting
// to Number so the low bits of a large value survive the conversion.
pub fn wide(ty: Ty) -> bool {
    matches!(
        ty.as_int(),
        Some(IntTy::I64 | IntTy::U64 | IntTy::I128 | IntTy::U128)
    )
}

pub fn width(ty: IntTy) -> u32 {
    match ty {
        IntTy::Usize | IntTy::Isize => 32,
        _ => ty.bits(),
    }
}

pub fn integer(bits: u128, ty: IntTy) -> String {
    let width = width(ty);
    let suffix = if width > 32 { "n" } else { "" };
    let shift = 128 - width;
    if ty.is_signed() {
        let signed = ((bits << shift) as i128) >> shift;
        if signed < 0 {
            return format!("({signed}{suffix})");
        }
        format!("{signed}{suffix}")
    } else {
        format!("{}{suffix}", (bits << shift) >> shift)
    }
}

/// The least and greatest value of an integer type.
pub fn limits(ty: IntTy) -> (String, String) {
    let top = 1u128 << (width(ty) - 1);
    if ty.is_signed() {
        (integer(top, ty), integer(top - 1, ty))
    } else {
        (integer(0, ty), integer(u128::MAX, ty))
    }
}

pub fn shift(ty: Ty, a: &str, b: &str, amount: Ty, left: bool) -> Res {
    let int = ty.as_int().ok_or("shift of a non-integer")?;
    let mask = width(int) - 1;
    let b = match (wide(ty), wide(amount)) {
        (true, _) => format!("(BigInt({b})&{mask}n)"),
        (false, true) => format!("Number({b}&{mask}n)"),
        (false, false) if mask < 31 => format!("({b}&{mask})"),
        _ => b.to_owned(),
    };
    let op = if left {
        "<<"
    } else if matches!(int, IntTy::U32 | IntTy::Usize) {
        ">>>"
    } else {
        ">>"
    };
    convert(format!("{a}{op}{b}"), ty)
}

// Round at each Rust operation, including unsigned shifts and casts.
pub fn convert(expr: String, ty: Ty) -> Res {
    match ty.kind() {
        TyKind::Int(int) if wide(ty) => {
            let op = if int.is_signed() { "asIntN" } else { "asUintN" };
            Ok(format!("BigInt.{op}({},{expr})", int.bits()))
        }
        TyKind::Int(IntTy::I8) => Ok(format!("(({expr})<<24>>24)")),
        TyKind::Int(IntTy::U8) => Ok(format!("(({expr})&255)")),
        TyKind::Int(IntTy::I16) => Ok(format!("(({expr})<<16>>16)")),
        TyKind::Int(IntTy::U16) => Ok(format!("(({expr})&65535)")),
        TyKind::Int(IntTy::I32 | IntTy::Isize) => Ok(format!("(({expr})|0)")),
        TyKind::Int(IntTy::U32 | IntTy::Usize) => Ok(format!("(({expr})>>>0)")),
        TyKind::Float(FloatTy::F64) => Ok(format!("({expr})")),
        TyKind::Float(FloatTy::F32) => Ok(format!("Math.fround({expr})")),
        TyKind::Bool => Ok(format!("!!({expr})")),
        _ => Err(format!("unsupported conversion to {ty}")),
    }
}

pub fn quote(text: &str) -> String {
    serde_json::to_string(text).unwrap().replace('<', "\\u003c")
}

/// `object.name`, or the computed form for names JavaScript may treat
/// differently.
pub fn property(name: &str) -> String {
    if name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        format!(".{name}")
    } else {
        format!("[{}]", quote(name))
    }
}

fn key(name: &str) -> String {
    match property(name).strip_prefix('.') {
        Some(name) => name.into(),
        None => format!("[{}]", quote(name)),
    }
}

impl<'a> Program<'a> {
    pub fn new(hir: &'a Hir, sigs: &'a Signatures, mir: &'a FileMir) -> Self {
        let probe = Body {
            locals: Default::default(),
            region_annotations: Vec::new(),
            region_relations: Vec::new(),
            call_regions: Default::default(),
            item_callees: Default::default(),
            item_reifications: Default::default(),
            operand_type_args: Default::default(),
            blocks: Default::default(),
            param_count: 0,
            c_strings: Vec::new(),
            in_core: false,
            inherits_overflow_checks: false,
            live_drops: Vec::new(),
            init_errors: Vec::new(),
            upvars: None,
            capture_uses: Vec::new(),
            owner: None,
            constant_owner: None,
            promoted: Vec::new(),
            inline_constants: Vec::new(),
            bugs: Vec::new(),
            fn_spans: Default::default(),
        };
        Self {
            app: false,
            align: false,
            maps: Cell::default(),
            hir,
            sigs,
            mir,
            probe,
            options: Cell::default(),
            state: RefCell::default(),
        }
    }

    /// `ty` with its associated and hidden types replaced.
    pub fn normalize(&self, ty: Ty) -> Ty {
        if !ty.has_aliases_or_opaques() {
            return ty;
        }
        let mut probe = self.probe.clone();
        let local = probe.locals.alloc(flux_mir::LocalDecl {
            ty,
            kind: flux_mir::LocalKind::Temp,
        });
        flux_mir::mono::subst_body(self.hir, self.sigs, &probe, &[]).locals[local].ty
    }

    /// The implementation that a call of a trait's method reaches.
    pub fn resolve(&self, function: FunctionId, args: GenericArgs) -> Instance {
        let instance = Instance { function, args };
        if !matches!(
            self.hir.items.functions[function].owner,
            Some(Owner::Trait(_))
        ) {
            return instance;
        }
        let mut probe = self.probe.clone();
        probe.promoted.push(Value::Function(instance));
        match flux_mir::mono::subst_body(self.hir, self.sigs, &probe, &[]).promoted[0] {
            Value::Function(found) => found,
            _ => instance,
        }
    }

    pub fn is_program_type(&self, id: StructId) -> bool {
        id.index() >= self.hir.items.core.structs as usize
    }

    pub(crate) fn library(&self, id: StructId) -> Option<&'static str> {
        *self
            .state
            .borrow_mut()
            .library
            .entry(id)
            .or_insert_with(|| {
                let data = &self.hir.items.structs[id];
                let path = format!(
                    "{}::{}",
                    self.hir.items.module_path(data.loc.module),
                    data.name
                );
                LIBRARY
                    .iter()
                    .find(|(p, _)| *p == path)
                    .map(|(_, tag)| *tag)
            })
    }

    pub fn tag(&self, ty: Ty) -> Option<&'static str> {
        match ty.kind() {
            TyKind::Adt(id, _) if !self.is_program_type(id.strukt) => self.library(id.strukt),
            _ => None,
        }
    }

    // Only these keys have the same equality in Rust and JS Map / Set.
    fn key(&self, ty: Ty) -> bool {
        matches!(
            self.kind(ty),
            Kind::Int(_)
                | Kind::Bool
                | Kind::Char
                | Kind::Text
                | Kind::Ref(Mutability::Not, Ty::STR)
        )
    }

    pub fn kind(&self, ty: Ty) -> Kind {
        match ty.kind() {
            TyKind::Int(int) => Kind::Int(int),
            TyKind::Float(float) => Kind::Float(float),
            TyKind::Bool => Kind::Bool,
            TyKind::Char => Kind::Char,
            TyKind::Str => Kind::Text,
            TyKind::Never => Kind::Never,
            TyKind::Tuple([]) => Kind::Unit,
            TyKind::Tuple(types) => Kind::Tuple(types),
            TyKind::Array(item, _) | TyKind::Slice(item) => Kind::List(item),
            TyKind::Ref(mutability, inner) => Kind::Ref(mutability, inner),
            TyKind::Closure(..) | TyKind::FnDef(_) => Kind::Function,
            TyKind::FnPtr(sig) if !sig.is_unsafe && !sig.is_variadic => Kind::Function,
            TyKind::Dynamic(object) => {
                let data = &self.hir.items.traits[object.trait_];
                if flux_ty::fn_trait_kind(&self.hir.items, object.trait_).is_some() {
                    return Kind::Function;
                }
                match self.hir.items.module_path(data.loc.module).as_str() {
                    "core::fmt" if data.name.as_str() == "Debug" => Kind::Library("dyn Debug"),
                    "core::any" if data.name.as_str() == "Any" => Kind::Library("dyn Any"),
                    _ => Kind::Unsupported,
                }
            }
            TyKind::Adt(id, _) if self.is_program_type(id.strukt) => {
                let data = &self.hir.items.structs[id.strukt];
                match data.is_union {
                    true => Kind::Unsupported,
                    false if data.variants.is_some() => Kind::Enum(id.strukt),
                    false => Kind::Record(id.strukt),
                }
            }
            TyKind::Adt(id, args) => {
                let Some(tag) = self.library(id.strukt) else {
                    return Kind::Unsupported;
                };
                // Only the global allocator, which has no value of its own.
                let global = |i: usize| args.get(i).is_none_or(|&t| global(t));
                match (tag, args) {
                    ("String", _) => Kind::Text,
                    ("Vec", [item, ..]) if global(1) => Kind::List(*item),
                    ("Option", [item]) => Kind::Option(*item),
                    ("Bound", [_]) => Kind::Enum(id.strukt),
                    ("Result", [ok, err]) => Kind::Result(*ok, *err),
                    ("Ordering", _) => Kind::Ordering,
                    ("Reverse", [item]) => Kind::Same(*item),
                    ("Box", [item, ..]) if global(1) => Kind::Same(*item),
                    ("Rc" | "Arc", [item, ..]) if global(1) => Kind::Shared(*item),
                    ("VecDeque", [item]) => Kind::List(*item),
                    ("BTreeMap", [key, value]) if self.key(*key) => Kind::Map(*key, *value),
                    ("Entry", [key, value]) if self.key(*key) => Kind::Entry(*value),
                    ("BTreeSet", [key]) if self.key(*key) => Kind::Set(*key),
                    ("HashMap", [key, value, hash])
                        if self.key(*key) && self.tag(*hash) == Some("RandomState") =>
                    {
                        Kind::Map(*key, *value)
                    }
                    ("HashSet", [key, hash])
                        if self.key(*key) && self.tag(*hash) == Some("RandomState") =>
                    {
                        Kind::Set(*key)
                    }
                    ("Cell", [item]) => Kind::Cell(*item),
                    ("RefCell" | "RefMut", [_]) if self.app => Kind::Library(tag),
                    (
                        "Range" | "RangeInclusive" | "RangeFrom" | "RangeTo" | "RangeToInclusive"
                        | "RangeFull",
                        _,
                    ) => Kind::Range(tag, args.first().copied()),
                    ("PhantomData", _) => Kind::Unit,
                    ("Infallible", _) => Kind::Never,
                    ("vec::IntoIter" | "vec::Drain" | "vec::Splice", [_, ..]) if !global(1) => {
                        Kind::Unsupported
                    }
                    (
                        "Vec" | "Box" | "Rc" | "Arc" | "HashMap" | "HashSet" | "BTreeMap"
                        | "BTreeSet" | "VecDeque" | "RandomState" | "Entry",
                        _,
                    ) => Kind::Unsupported,
                    (tag, _) if tag.contains("::") && tag != "fmt::Error" => Kind::Iter(tag, args),
                    (
                        "Formatter" | "Arguments" | "fmt::Error" | "Argument" | "Placeholder"
                        | "Count" | "DebugStruct" | "DebugTuple" | "ParseIntError"
                        | "ParseFloatError" | "TryFromIntError" | "AssertKind",
                        _,
                    ) => Kind::Library(tag),
                    _ => Kind::Iter(tag, args),
                }
            }
            _ => Kind::Unsupported,
        }
    }

    /// The type of a field of a struct, or of one variant of an enum.
    pub fn field(&self, ty: Ty, variant: u32, index: usize) -> Ty {
        let place = PlaceTy {
            ty,
            variant: Some(variant),
        };
        self.normalize(
            place
                .project(ProjectionElem::Field(index as u32), self.sigs)
                .ty,
        )
    }

    /// The types of the fields of each variant of a program type.
    pub fn variants(&self, ty: Ty, id: StructId) -> Vec<Vec<Ty>> {
        let data = &self.hir.items.structs[id];
        let count = data.variants.as_ref().map_or(1, |v| v.len());
        (0..count)
            .map(|v| {
                (0..data.variant(v as u32).fields.len())
                    .map(|i| self.field(ty, v as u32, i))
                    .collect()
            })
            .collect()
    }

    /// Whether an enum is held as its variant's number.
    pub fn plain_enum(&self, id: StructId) -> bool {
        let variants = self.hir.items.structs[id].variants.as_deref();
        variants.is_some_and(|v| v.iter().all(|v| v.fields.is_empty()))
    }

    pub fn supported(&self, ty: Ty) -> bool {
        if let Some(&known) = self.state.borrow().supported.get(&ty) {
            return known;
        }
        // A recursive type is supported if the rest of it is.
        self.state.borrow_mut().supported.insert(ty, true);
        let ok = match self.kind(ty) {
            Kind::Unsupported => false,
            Kind::Tuple(types) => types.iter().all(|&t| self.supported(t)),
            Kind::List(t) => self.supported(t) && self.present(t),
            Kind::Map(_, v) | Kind::Entry(v) => {
                self.maps.set(true);
                self.supported(v) && self.present(v)
            }
            Kind::Set(_) => {
                self.maps.set(true);
                true
            }
            Kind::Option(t) => self.supported(t) && self.nonnull(t),
            Kind::Result(a, b) => self.supported(a) && self.supported(b),
            Kind::Record(id) | Kind::Enum(id) => self
                .variants(ty, id)
                .iter()
                .flatten()
                .all(|&t| self.supported(t)),
            Kind::Ref(_, t) | Kind::Same(t) | Kind::Shared(t) | Kind::Cell(t) => self.supported(t),
            Kind::Range(_, Some(t)) => t.as_int().is_some(),
            Kind::Iter(_, args) => args
                .iter()
                // An array's length or the allocator has no value of its own.
                .all(|&t| self.supported(t) || t.as_value().is_some() || global(t)),
            _ => true,
        };
        let known = &mut self.state.borrow_mut().supported;
        if !ok {
            // Types inside this one may have counted on it.
            known.retain(|_, ok| !*ok);
        }
        known.insert(ty, ok);
        ok
    }

    /// Whether no value of the type is `undefined`, which ends a
    /// JavaScript iteration.
    pub fn present(&self, ty: Ty) -> bool {
        match self.kind(ty) {
            Kind::Unit | Kind::Never => false,
            Kind::Same(t) | Kind::Ref(Mutability::Not, t) => self.present(t),
            _ => true,
        }
    }

    /// Whether `Some` of the type is distinct from `None`.
    pub fn nonnull(&self, ty: Ty) -> bool {
        match self.kind(ty) {
            Kind::Unit | Kind::Never | Kind::Option(_) => false,
            Kind::Same(t) | Kind::Ref(Mutability::Not, t) => self.nonnull(t),
            _ => true,
        }
    }

    /// Whether the JavaScript value of the type never changes in place, so
    /// that two Rust values can share it.
    pub fn immutable(&self, ty: Ty) -> bool {
        match self.kind(ty) {
            Kind::Option(t) | Kind::Same(t) => self.immutable(t),
            Kind::Tuple(types) => types.iter().all(|&t| self.immutable(t)),
            Kind::Enum(id) => self.plain_enum(id),
            Kind::Unit
            | Kind::Never
            | Kind::Bool
            | Kind::Char
            | Kind::Int(_)
            | Kind::Float(_)
            | Kind::Text
            | Kind::Ordering
            | Kind::Ref(..)
            | Kind::Shared(_) => true,
            Kind::Library(tag) => !matches!(tag, "Formatter" | "DebugStruct" | "DebugTuple"),
            _ => false,
        }
    }

    /// Whether `&mut T` is the object `T` is held as.
    pub fn identity(&self, ty: Ty) -> bool {
        match self.kind(ty) {
            Kind::Same(t) => self.identity(t),
            Kind::List(_) => matches!(ty.kind(), TyKind::Slice(_)),
            Kind::Record(_)
            | Kind::Range(..)
            | Kind::Iter(..)
            | Kind::Cell(_)
            | Kind::Function
            | Kind::Library("Formatter" | "DebugStruct" | "DebugTuple") => true,
            _ => false,
        }
    }

    /// Follows references and boxes to what they hold.
    pub fn view(&self, mut expr: String, mut ty: Ty) -> (String, Ty) {
        loop {
            ty = match self.kind(ty) {
                Kind::Ref(Mutability::Mut, t) => {
                    if !self.identity(t) {
                        expr.push_str(".value");
                    }
                    t
                }
                Kind::Ref(_, t) => t,
                Kind::Shared(t) => {
                    expr.push_str(".value");
                    t
                }
                Kind::Same(t) if self.tag(ty) != Some("Reverse") => t,
                _ => return (expr, ty),
            };
        }
    }

    pub fn need(&self, helper: &'static str) -> &'static str {
        self.state.borrow_mut().helpers.insert(helper);
        helper
    }

    pub fn helpers(&self) -> Vec<&'static str> {
        self.state.borrow().helpers.iter().copied().collect()
    }

    /// The JavaScript name of an instance, queueing its body on first use.
    pub fn name(&self, instance: Instance) -> String {
        let mut state = self.state.borrow_mut();
        if let Some(name) = state.names.get(&instance) {
            return name.clone();
        }
        let name = if instance.args.is_empty() {
            format!("f{}", instance.function.index())
        } else {
            format!("g{}", state.names.len())
        };
        state.names.insert(instance, name.clone());
        state.queue.push_back((instance, name.clone()));
        name
    }

    pub fn next_queued(&self) -> Option<(Instance, String)> {
        self.state.borrow_mut().queue.pop_front()
    }

    pub fn share(&self, instance: Instance, name: &str) {
        self.state.borrow_mut().names.insert(instance, name.into());
    }

    /// The body of an instance with concrete types.
    pub fn body(&self, instance: Instance) -> Res<Body> {
        let (body, args) = self
            .mir
            .instance_body(&self.hir.items, self.sigs, instance)
            .ok_or("function without a body")?;
        Ok(flux_mir::mono::subst_body(self.hir, self.sigs, body, args))
    }

    fn member(&self, functions: &[FunctionId], name: &str) -> Option<FunctionId> {
        let named = |f: &&FunctionId| self.hir.items.functions[**f].name.as_str() == name;
        functions.iter().find(named).copied()
    }

    /// The method `name` of the library trait at `path`.
    pub fn method(&self, path: &str, name: &str) -> Res<FunctionId> {
        let (module, trait_name) = path.rsplit_once("::").unwrap();
        self.hir
            .items
            .traits
            .iter()
            .find(|(_, t)| {
                t.name.as_str() == trait_name && self.hir.items.module_path(t.loc.module) == module
            })
            .and_then(|(_, t)| self.member(&t.functions, name))
            .ok_or_else(|| format!("missing library method {path}::{name}"))
    }

    /// The program's implementation of a library trait's method, if the
    /// types select one.
    pub fn implementation(&self, path: &str, name: &str, types: &[Ty]) -> Res {
        let function = self.method(path, name)?;
        let found = self.resolve(function, Ty::list(types));
        if self.hir.is_program(found.function) {
            Ok(self.name(found))
        } else {
            Err(format!("unsupported {path} for {}", types[0]))
        }
    }

    /// What an iterator of type `ty` yields.
    pub fn item(&self, ty: Ty) -> Res<Ty> {
        let next = self.method("core::iter::Iterator", "next")?;
        let ret = self.normalize(self.sigs.fns[next].ret.subst(&[ty]));
        match self.kind(ret) {
            Kind::Option(item) if self.supported(item) => Ok(item),
            _ => Err(format!("unsupported iterator {ty}")),
        }
    }

    /// A callable value as a JavaScript function.
    pub fn function(&self, function: FunctionId, args: GenericArgs) -> Res {
        let found = self.resolve(function, args);
        if self.hir.is_program(found.function)
            && self.hir.items.functions[found.function].ctor.is_none()
        {
            return Ok(self.name(found));
        }
        // A closure without captures, or a function item, as a pointer.
        if flux_mir::fn_method_kind(&self.hir.items, function).is_some() {
            match args[0].kind() {
                TyKind::Closure(..) => return self.closure(args[0], &[]),
                TyKind::FnDef(f) => return self.function(f.function, f.args),
                _ => {}
            }
        }
        let sig = &self.sigs.fns[function];
        let types: Vec<_> = sig
            .params
            .iter()
            .map(|t| self.normalize(t.subst(args)))
            .collect();
        let ret = self.normalize(sig.ret.subst(args));
        let names: Vec<_> = (0..types.len()).map(|i| format!("a{i}")).collect();
        let params = names.join(",");
        let values: Vec<_> = names.into_iter().zip(types).collect();
        let call = stdlib::call(self, function, args, &values, ret, false)?;
        Ok(match self.kind(ret) {
            Kind::Unit => format!("(({params})=>{{{call}}})"),
            _ if call.starts_with('{') => format!("(({params})=>({call}))"),
            _ => format!("(({params})=>{call})"),
        })
    }

    pub fn closure_instance(&self, ty: Ty) -> Res<Instance> {
        let TyKind::Closure(_, args) = ty.kind() else {
            return Err("expected a closure".into());
        };
        let kind = ClosureArgs::split(args)
            .closure_kind()
            .ok_or("closure without a kind")?;
        let (path, method) = match kind {
            ClosureKind::Fn => ("Fn", "call"),
            ClosureKind::FnMut => ("FnMut", "call_mut"),
            ClosureKind::FnOnce => ("FnOnce", "call_once"),
        };
        let function = self
            .hir
            .items
            .traits
            .iter()
            .find(|(id, _)| flux_ty::fn_trait_kind(&self.hir.items, *id) == Some(kind))
            .and_then(|(_, t)| self.member(&t.functions, method))
            .ok_or_else(|| format!("missing library trait {path}"))?;
        Ok(Instance {
            function,
            args: Ty::list(&[ty]),
        })
    }

    /// A closure over the captured values.
    pub fn closure(&self, ty: Ty, captures: &[String]) -> Res {
        let name = self.name(self.closure_instance(ty)?);
        Ok(if captures.is_empty() {
            name
        } else {
            format!("{name}.bind(null,[{}])", captures.join(","))
        })
    }

    /// A struct or enum value from its fields.
    pub fn aggregate(&self, ty: Ty, variant: u32, args: &[String]) -> Res {
        match (self.kind(ty), args) {
            (Kind::Record(id), _) => {
                let fields = &self.hir.items.structs[id].fields;
                if args.len() != fields.len() {
                    return Err("incomplete record".into());
                }
                let mut value = String::from("({");
                for (field, arg) in fields.iter().zip(args) {
                    write!(value, "{}:{arg},", key(field.name.as_str())).unwrap();
                }
                if !fields.is_empty() {
                    value.pop();
                }
                value.push_str("})");
                Ok(value)
            }
            (Kind::Enum(id), []) if self.plain_enum(id) => Ok(variant.to_string()),
            (Kind::Enum(_) | Kind::Result(..), _) => {
                let mut value = format!("[{variant}");
                for arg in args {
                    write!(value, ",{arg}").unwrap();
                }
                value.push(']');
                Ok(value)
            }
            (Kind::Option(_), []) => Ok("null".into()),
            (Kind::Option(_), [value]) => Ok(value.clone()),
            (Kind::Ordering, []) => Ok(["(-1)", "0", "1"][variant as usize].into()),
            (Kind::Same(_), [value]) if self.tag(ty) == Some("Reverse") => Ok(value.clone()),
            (Kind::Range("RangeInclusive", _), _) => Err("unsupported range literal".into()),
            (Kind::Range(..), _) => {
                let TyKind::Adt(id, _) = ty.kind() else {
                    return Err("expected a range".into());
                };
                let fields = &self.hir.items.structs[id.strukt].fields;
                let list: Vec<_> = fields
                    .iter()
                    .zip(args)
                    .map(|(f, a)| format!("{}:{a}", f.name))
                    .collect();
                Ok(format!("({{{}}})", list.join(",")))
            }
            (Kind::Unit, _) => Ok("undefined".into()),
            // A width or precision: a number, a parameter's index or absent.
            (Kind::Library("Count"), []) => Ok("null".into()),
            (Kind::Library("Count"), [value]) if variant == 0 => Ok(value.clone()),
            (Kind::Library("Count"), [value]) => Ok(format!("[{value}]")),
            (Kind::Library("AssertKind"), []) => Ok(variant.to_string()),
            _ => Err(format!("unsupported value of type {ty}")),
        }
    }

    // A shared borrow of a constant table can reuse the same data for
    // every lookup. Keep owned constants fresh for moves and mutation.
    pub fn borrow_table(&self, expr: String, inner: Ty) -> String {
        if expr.len() < 256 {
            return expr;
        }
        // Include transparent alignment wrappers, but never pool a cell or
        // another object with interior mutability.
        let data = match self.kind(inner) {
            Kind::Record(id) if self.hir.items.structs[id].fields.len() == 1 => {
                self.field(inner, 0, 0)
            }
            _ => inner,
        };
        if !matches!(data.kind(), TyKind::Slice(_) | TyKind::Array(..))
            || !matches!(self.kind(data), Kind::List(t) if self.immutable(t))
        {
            return expr;
        }
        let mut state = self.state.borrow_mut();
        let id = state
            .tables
            .iter()
            .position(|old| old == &expr)
            .unwrap_or_else(|| {
                state.tables.push(expr);
                state.tables.len() - 1
            });
        format!("table{id}")
    }

    pub fn emit_tables(&self, js: &mut String) {
        for (id, expr) in self.state.borrow().tables.iter().enumerate() {
            writeln!(js, "const table{id}={expr};").unwrap();
        }
    }

    // Delta encode disjoint inclusive ranges. Store the gap explicitly
    // because even a complete character table skips the surrogate range.
    fn packed_ranges(&self, items: &[Value], item: Ty) -> Res<Option<String>> {
        let Kind::Tuple(&[low, high, payload]) = self.kind(item) else {
            return Ok(None);
        };
        if low != high
            || !matches!(
                self.kind(low),
                Kind::Char | Kind::Int(IntTy::U32 | IntTy::U16 | IntTy::U8)
            )
        {
            return Ok(None);
        }
        let mut next = 0;
        let mut data = String::new();
        for row in items {
            let Value::Aggregate(fields) = row else {
                return Ok(None);
            };
            let [
                Value::Int { bits: a, .. },
                Value::Int { bits: b, .. },
                value,
            ] = fields.as_ref()
            else {
                return Ok(None);
            };
            if *a < next || a > b || *b > u128::from(u32::MAX) {
                return Ok(None);
            }
            write!(
                data,
                "{},{},{},",
                a - next,
                b - a,
                self.constant(value, payload)?
            )
            .unwrap();
            next = b + 1;
        }
        Ok(Some(format!("{}([{data}])", self.need("rangeTable"))))
    }

    /// A constant that Flux evaluated.
    pub fn item_constant(&self, id: flux_hir::ConstId, args: GenericArgs, ty: Ty) -> Res {
        if let Some(value) = self.mir.const_values.get(id, args) {
            return self.constant(value, self.normalize(ty));
        }
        // A generic body may refer to an associated constant whose concrete
        // implementation is known only after specializing this call.
        let value = flux_mir::eval::Evaluator::new(
            &self.hir.items,
            self.sigs,
            &self.mir.bodies,
            &self.mir.consts,
            &|id| format!("{id:?}"),
        )
        .with_file_mir(self.mir)
        .eval_instance(flux_ty::ConstInstance { konst: id, args })
        .map_err(|e| e.message.to_string())?;
        self.constant(&value, self.normalize(ty))
    }

    pub fn constant(&self, value: &Value, ty: Ty) -> Res {
        let fail = || format!("unsupported constant of type {ty}");
        match (value, self.kind(ty)) {
            (Value::Int { bits, ty: int }, Kind::Int(_)) => {
                if *int == IntTy::Usize
                    && *bits > u128::from(u32::MAX)
                    && *bits != u128::from(u64::MAX)
                {
                    return Err("usize literal outside the 32-bit web target".into());
                }
                Ok(integer(*bits, *int))
            }
            (Value::Int { bits, .. }, Kind::Char) => Ok(bits.to_string()),
            (Value::Bool(value), _) => Ok(value.to_string()),
            (Value::Float { bits, ty }, _) => Ok(float(*bits, *ty)),
            (Value::Aggregate(bytes), Kind::Text) if ty == Ty::STR => {
                let bytes = bytes
                    .iter()
                    .map(|v| match v {
                        Value::Int { bits, .. } => Ok(*bits as u8),
                        _ => Err(fail()),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(quote(
                    std::str::from_utf8(&bytes).map_err(|e| e.to_string())?,
                ))
            }
            (Value::Aggregate(items), Kind::List(item))
                if matches!(ty.kind(), TyKind::Array(..) | TyKind::Slice(_)) =>
            {
                if items.len() >= 128 {
                    if item.as_int() == Some(IntTy::U8) {
                        let mut hex = String::with_capacity(items.len() * 2);
                        for value in items.iter() {
                            let Value::Int { bits, .. } = value else {
                                return Err(fail());
                            };
                            write!(hex, "{bits:02x}").unwrap();
                        }
                        return Ok(format!("{}(\"{hex}\")", self.need("byteTable")));
                    }
                    if let Some(ranges) = self.packed_ranges(items, item)? {
                        return Ok(ranges);
                    }
                }
                Ok(format!("[{}]", self.constants(items, |_| item)?.join(",")))
            }
            (Value::Aggregate(items), Kind::Tuple(types)) if items.len() == types.len() => Ok(
                format!("[{}]", self.constants(items, |i| types[i])?.join(",")),
            ),
            (Value::Aggregate(items), Kind::Record(_) | Kind::Range(..)) => {
                self.aggregate(ty, 0, &self.constants(items, |i| self.field(ty, 0, i))?)
            }
            (Value::Aggregate(items), Kind::Unit) if items.is_empty() => Ok("undefined".into()),
            (
                Value::Variant { index, fields, .. },
                Kind::Enum(_) | Kind::Option(_) | Kind::Result(..) | Kind::Ordering,
            ) => {
                let fields = self.constants(fields, |i| self.field(ty, *index, i))?;
                self.aggregate(ty, *index, &fields)
            }
            (Value::Ref(inner), Kind::Ref(Mutability::Not, target)) => {
                self.constant(inner, self.normalize(target))
            }
            (Value::Function(instance), Kind::Function) => {
                self.function(instance.function, instance.args)
            }
            (Value::Aggregate(items), Kind::Function) if items.is_empty() => self.closure(ty, &[]),
            _ => Err(fail()),
        }
    }

    fn constants(&self, items: &[Value], ty: impl Fn(usize) -> Ty) -> Res<Vec<String>> {
        let items = items.iter().enumerate();
        items.map(|(i, v)| self.constant(v, ty(i))).collect()
    }

    /// The copy of a value of a `Copy` type.
    pub fn copy(&self, expr: &str, ty: Ty) -> Res {
        if self.immutable(ty) {
            return Ok(expr.into());
        }
        self.duplicate(expr, ty, &|t, x| self.copy(x, t))
    }

    /// `Clone::clone` of the value a reference points to.
    pub fn clone(&self, expr: &str, ty: Ty) -> Res {
        match self.kind(ty) {
            Kind::Iter("Chars", _) => Ok(format!("{expr}.copy()")),
            Kind::Record(_) | Kind::Enum(_) => {
                let name = self.implementation("core::clone::Clone", "clone", &[ty])?;
                Ok(format!("{name}({expr})"))
            }
            Kind::Ref(Mutability::Not, _) | Kind::Shared(_) => Ok(expr.into()),
            Kind::Option(t) | Kind::Same(t) if self.immutable(t) => self.clone(expr, t),
            Kind::Tuple(types) if types.iter().all(|&t| self.shares_clone(t)) => Ok(expr.into()),
            _ if self.immutable(ty) && self.shares_clone(ty) => Ok(expr.into()),
            _ => self.duplicate(expr, ty, &|t, x| self.clone(x, t)),
        }
    }

    /// Whether cloning has no effect other than another equal value.
    fn shares_clone(&self, ty: Ty) -> bool {
        match self.kind(ty) {
            Kind::Record(_) | Kind::Enum(_) => false,
            Kind::Option(t) | Kind::Same(t) => self.shares_clone(t),
            Kind::Tuple(types) => types.iter().all(|&t| self.shares_clone(t)),
            _ => self.immutable(ty),
        }
    }

    // The JS runtime cannot ask the GC whether an object is unique. Eager
    // detachment is sound only when cloning has no user-visible effects.
    pub fn detachable(&self, ty: Ty) -> bool {
        self.clone_is_pure(ty, &mut HashSet::new())
    }

    fn clone_is_pure(&self, ty: Ty, seen: &mut HashSet<Ty>) -> bool {
        if !seen.insert(ty) {
            return true;
        }
        match self.kind(ty) {
            Kind::List(t) | Kind::Map(_, t) | Kind::Cell(t) | Kind::Option(t) | Kind::Same(t) => {
                self.clone_is_pure(t, seen)
            }
            Kind::Set(_) => true,
            Kind::Tuple(ts) => ts.iter().all(|&t| self.clone_is_pure(t, seen)),
            Kind::Result(a, b) => self.clone_is_pure(a, seen) && self.clone_is_pure(b, seen),
            Kind::Record(id) | Kind::Enum(id) => {
                let Ok(method) = self.method("core::clone::Clone", "clone") else {
                    return false;
                };
                let instance = self.resolve(method, Ty::list(&[ty]));
                match self.hir.items.functions[instance.function].derived {
                    Some((_, Derive::Copy)) => true,
                    Some((_, Derive::Clone)) => self
                        .variants(ty, id)
                        .iter()
                        .flatten()
                        .all(|&field| self.clone_is_pure(field, seen)),
                    _ => false,
                }
            }
            _ => self.shares_clone(ty),
        }
    }

    fn duplicate(&self, expr: &str, ty: Ty, item: &dyn Fn(Ty, &str) -> Res) -> Res {
        let fields = |types: &[Ty], first: usize| -> Res<Vec<String>> {
            let fields = types.iter().enumerate();
            fields
                .map(|(i, &t)| item(t, &format!("{expr}[{}]", i + first)))
                .collect()
        };
        match self.kind(ty) {
            Kind::List(t) => match item(t, "x")?.as_str() {
                "x" => Ok(format!("{expr}.slice()")),
                copy => Ok(format!("{expr}.map(x=>{copy})")),
            },
            Kind::Map(_, t) => match item(t, "v")?.as_str() {
                "v" => Ok(format!("new Map({expr})")),
                copy => Ok(format!("new Map(Array.from({expr},([k,v])=>[k,{copy}]))")),
            },
            Kind::Set(_) => Ok(format!("new Set({expr})")),
            Kind::Option(t) => Ok(format!("({expr}===null?null:{})", item(t, expr)?)),
            Kind::Same(t) => item(t, expr),
            Kind::Tuple(types) => Ok(format!("[{}]", fields(types, 0)?.join(","))),
            Kind::Range(..) => Ok(format!("({{...{expr}}})")),
            Kind::Cell(t) => Ok(format!(
                "({{value:{}}})",
                item(t, &format!("{expr}.value"))?
            )),
            Kind::Result(a, b) => Ok(format!(
                "({expr}[0]?[1,{}]:[0,{}])",
                item(b, &format!("{expr}[1]"))?,
                item(a, &format!("{expr}[1]"))?
            )),
            Kind::Record(id) => {
                let data = &self.hir.items.structs[id];
                let mut value = format!("({{...{expr}");
                for (i, field) in data.fields.iter().enumerate() {
                    let from = format!("{expr}{}", property(field.name.as_str()));
                    let copy = item(self.field(ty, 0, i), &from)?;
                    if copy != from {
                        write!(value, ",{}:{copy}", key(field.name.as_str())).unwrap();
                    }
                }
                Ok(value + "})")
            }
            Kind::Enum(id) => {
                // The discriminant occupies slot zero. Copy only the active
                // variant and detach any mutable field storage inside it.
                let mut copy = format!("{expr}.slice()");
                for (tag, types) in self.variants(ty, id).iter().enumerate() {
                    if types.iter().all(|&t| self.immutable(t)) {
                        continue;
                    }
                    let values = fields(types, 1)?.join(",");
                    copy = format!("({expr}[0]==={tag}?[{tag},{values}]:{copy})");
                }
                Ok(copy)
            }
            Kind::Function if self.shareable(ty) => Ok(expr.into()),
            _ => Err(format!("unsupported copy of {ty}")),
        }
    }

    /// Whether calls of a callable cannot change what its copies do.
    fn shareable(&self, ty: Ty) -> bool {
        match ty.kind() {
            TyKind::FnDef(_) | TyKind::FnPtr(_) => true,
            TyKind::Closure(id, args) => ClosureArgs::split(args)
                .closure_kind()
                .and_then(|kind| self.mir.closure_body(id, kind))
                .and_then(|body| body.upvars.as_ref())
                .is_some_and(|upvars| !upvars.mutable.contains(&true)),
            _ => false,
        }
    }

    // Only a compiler-derived implementation can compare the variant
    // numbers directly. User equality may ignore the discriminant.
    pub fn tag_equality(&self, function: FunctionId) -> bool {
        matches!(self.hir.items.functions[function].derived,Some((id,flux_hir::Derive::PartialEq)) if self.plain_enum(id))
    }

    /// `PartialEq::eq`.
    pub fn equal(&self, a: (&str, Ty), b: (&str, Ty)) -> Res {
        let (x, l) = self.view(a.0.into(), a.1);
        let (y, r) = self.view(b.0.into(), b.1);
        let by_item = |l: Ty, r: Ty| -> Res<String> {
            Ok(format!("(x,y)=>{}", self.equal(("x", l), ("y", r))?))
        };
        let at = |x: &str, i: usize| format!("{x}[{i}]");
        match (self.kind(l), self.kind(r)) {
            (Kind::Text, Kind::Text)
            | (Kind::Bool, Kind::Bool)
            | (Kind::Char, Kind::Char)
            | (Kind::Ordering, Kind::Ordering)
            | (Kind::Library("ParseIntError"), Kind::Library("ParseIntError")) => {
                Ok(format!("({x}==={y})"))
            }
            (Kind::Int(l), Kind::Int(r)) if l == r => Ok(format!("({x}==={y})")),
            (Kind::Float(l), Kind::Float(r)) if l == r => Ok(format!("({x}==={y})")),
            (Kind::Unit, Kind::Unit) => Ok("true".into()),
            (Kind::Option(l), Kind::Option(r)) => match by_item(l, r)?.as_str() {
                "(x,y)=>(x===y)" => Ok(format!("({x}==={y})")),
                item => Ok(format!("{}({x},{y},{item})", self.need("sameOption"))),
            },
            (Kind::Same(l), Kind::Same(r)) => self.equal((&x, l), (&y, r)),
            (Kind::Map(_, l), Kind::Map(_, r)) => Ok(format!(
                "{}({x},{y},{})",
                self.need("sameMap"),
                by_item(l, r)?
            )),
            (Kind::Set(_), Kind::Set(_)) => Ok(format!(
                "({x}.size==={y}.size&&Array.from({x}).every(k=>{y}.has(k)))"
            )),
            (Kind::List(l), Kind::List(r)) => Ok(format!(
                "{}({x},{y},{})",
                self.need("sameList"),
                by_item(l, r)?
            )),
            (Kind::Tuple(l), Kind::Tuple(r)) if l.len() == r.len() => {
                let parts = l
                    .iter()
                    .zip(r)
                    .enumerate()
                    .map(|(i, (&l, &r))| self.equal((&at(&x, i), l), (&at(&y, i), r)));
                Ok(format!("({})", parts.collect::<Res<Vec<_>>>()?.join("&&")))
            }
            (Kind::Result(a, b), Kind::Result(c, d)) => Ok(format!(
                "({x}[0]==={y}[0]&&({x}[0]?{}:{}))",
                self.equal((&at(&x, 1), b), (&at(&y, 1), d))?,
                self.equal((&at(&x, 1), a), (&at(&y, 1), c))?
            )),
            (Kind::Range("Range", Some(t)), Kind::Range("Range", Some(u))) if t == u => {
                Ok(format!("({x}.start==={y}.start&&{x}.end==={y}.end)"))
            }
            (Kind::Cell(l), Kind::Cell(r)) => {
                self.equal((&format!("{x}.value"), l), (&format!("{y}.value"), r))
            }
            _ => {
                if matches!(self.kind(l), Kind::Enum(_)) {
                    let eq = self.method("core::cmp::PartialEq", "eq")?;
                    if self.tag_equality(self.resolve(eq, Ty::list(&[l, r])).function) {
                        return Ok(format!("({x}==={y})"));
                    }
                }
                let name = self.implementation("core::cmp::PartialEq", "eq", &[l, r])?;
                Ok(format!("{name}({x},{y})"))
            }
        }
    }

    /// `PartialOrd::partial_cmp`, which has `null` for unordered values,
    /// or with `total` `Ord::cmp`.
    pub fn compare(&self, a: (&str, Ty), b: (&str, Ty), total: bool) -> Res {
        let (x, l) = self.view(a.0.into(), a.1);
        let (y, r) = self.view(b.0.into(), b.1);
        let by_item = |l: Ty, r: Ty| -> Res<String> {
            Ok(format!(
                "(x,y)=>{}",
                self.compare(("x", l), ("y", r), total)?
            ))
        };
        match (self.kind(l), self.kind(r)) {
            (Kind::Text, Kind::Text) => Ok(format!("{}({x},{y})", self.need("compareText"))),
            (Kind::Bool, Kind::Bool)
            | (Kind::Char, Kind::Char)
            | (Kind::Ordering, Kind::Ordering)
            | (Kind::Int(_), Kind::Int(_)) => Ok(format!("{}({x},{y})", self.need("compare"))),
            (Kind::Float(_), Kind::Float(_)) if !total => {
                Ok(format!("{}({x},{y})", self.need("compareFloat")))
            }
            (Kind::Unit, Kind::Unit) => Ok("0".into()),
            (Kind::Same(l), Kind::Same(r)) => self.compare((&y, r), (&x, l), total),
            (Kind::Option(l), Kind::Option(r)) => {
                let item = by_item(l, r)?;
                Ok(format!("{}({x},{y},{item})", self.need("compareOption")))
            }
            (Kind::List(l), Kind::List(r)) => {
                let item = by_item(l, r)?;
                Ok(format!("{}({x},{y},{item})", self.need("compareList")))
            }
            (Kind::Tuple(l), Kind::Tuple(r)) if l.len() == r.len() => {
                let parts = l.iter().zip(r).map(|(&l, &r)| by_item(l, r));
                let parts = parts.collect::<Res<Vec<_>>>()?.join(",");
                Ok(format!("{}({x},{y},[{parts}])", self.need("compareTuple")))
            }
            _ => {
                let name = if total {
                    self.implementation("core::cmp::Ord", "cmp", &[l])?
                } else {
                    self.implementation("core::cmp::PartialOrd", "partial_cmp", &[l, r])?
                };
                Ok(format!("{name}({x},{y})"))
            }
        }
    }

    pub fn default(&self, ty: Ty) -> Res {
        if let TyKind::Array(item, len) = ty.kind() {
            let n = len.as_usize().ok_or("array without a length")?;
            return if n == 0 {
                Ok("[]".into())
            } else {
                Ok(format!(
                    "Array.from({{length:{n}}},()=>{})",
                    self.default(item)?
                ))
            };
        }
        Ok(match self.kind(ty) {
            Kind::Unit => "undefined".into(),
            Kind::Bool => "false".into(),
            Kind::Int(int) => integer(0, int),
            Kind::Float(_) | Kind::Char => "0".into(),
            Kind::Text if self.tag(ty) == Some("String") => "''".into(),
            Kind::Text => return Err(format!("unsupported default for {ty}")),
            Kind::Ref(Mutability::Not, Ty::STR) => "''".into(),
            Kind::List(_) if matches!(self.tag(ty), Some("Vec" | "VecDeque")) => "[]".into(),
            Kind::Map(..) => "new Map()".into(),
            Kind::Set(_) => "new Set()".into(),
            Kind::Range("Range", Some(item)) => {
                let default = self.default(item)?;
                format!("({{start:{default},end:{default}}})")
            }
            Kind::Option(_) => "null".into(),
            Kind::Same(t) => self.default(t)?,
            Kind::Shared(t) | Kind::Cell(t) => format!("({{value:{}}})", self.default(t)?),
            Kind::Tuple(types) => {
                let items = types.iter().map(|&t| self.default(t));
                format!("[{}]", items.collect::<Res<Vec<_>>>()?.join(","))
            }
            _ => format!(
                "{}()",
                self.implementation("core::default::Default", "default", &[ty])?
            ),
        })
    }

    /// The text a formatting trait gives for a value. `options` names a
    /// placeholder's options, or is empty for `{}` and `{:?}`.
    pub fn text(&self, style: &str, value: &str, ty: Ty, options: &str) -> Res {
        let (x, ty) = self.view(value.into(), ty);
        let plain = options.is_empty();
        let o = if plain { "" } else { ",o" };
        let by_item = |ty: Ty| -> Res<String> {
            let item = self.text(style, "x", ty, options)?;
            Ok(format!("x=>{item}"))
        };
        let group = |name: &str, types: &[Ty], first: usize| -> Res<String> {
            let parts = types
                .iter()
                .enumerate()
                .map(|(i, &t)| self.text(style, &format!("{x}[{}]", i + first), t, options));
            let parts = parts.collect::<Res<Vec<_>>>()?.join(",");
            Ok(format!(
                "{}('{name}(',[{parts}],')'{o})",
                self.need("group")
            ))
        };
        let debug = style == "Debug";
        let numeric = debug || style == "Display";
        Ok(match self.kind(ty) {
            Kind::Text | Kind::Library("Arguments") if style == "Display" => {
                if plain {
                    x
                } else {
                    format!("{}({x},o)", self.need("padText"))
                }
            }
            Kind::Text if debug => format!("{}({x},'\"')", self.need("escapeText")),
            Kind::Char if debug => {
                format!(
                    "{}(String.fromCodePoint({x}),\"'\")",
                    self.need("escapeText")
                )
            }
            Kind::Char if style == "Display" => self.text(
                style,
                &format!("String.fromCodePoint({x})"),
                Ty::STR,
                options,
            )?,
            Kind::Bool if numeric => {
                self.text("Display", &format!("String({x})"), Ty::STR, options)?
            }
            Kind::Unit if debug => self.text("Display", "'()'", Ty::STR, options)?,
            Kind::Int(_) if numeric && plain => format!("String({x})"),
            Kind::Int(_) if numeric => format!("{}({x},o)", self.need("showInteger")),
            Kind::Int(int) if matches!(style, "LowerHex" | "UpperHex" | "Binary" | "Octal") => {
                let bits = match int {
                    IntTy::Usize => IntTy::U32,
                    IntTy::Isize | IntTy::I32 => IntTy::U32,
                    IntTy::I8 => IntTy::U8,
                    IntTy::I16 => IntTy::U16,
                    IntTy::I64 => IntTy::U64,
                    IntTy::I128 => IntTy::U128,
                    unsigned => unsigned,
                };
                let bits = convert(x, Ty::int(bits))?;
                let radix = match style {
                    "Binary" => 2,
                    "Octal" => 8,
                    _ => 16,
                };
                let upper = style == "UpperHex";
                format!("{}({bits},{radix},{upper}{o})", self.need("showRadix"))
            }
            Kind::Float(FloatTy::F64) if numeric => {
                format!("{}({x},{debug}{o})", self.need("showFloat"))
            }
            Kind::Ordering if debug => format!("['Equal','Greater','Less'].at({x})"),
            Kind::Option(t) if debug => {
                let some = self.text(style, &x, t, options)?;
                format!(
                    "({x}===null?'None':{}('Some(',[{some}],')'{o}))",
                    self.need("group")
                )
            }
            Kind::Result(a, b) if debug => {
                format!(
                    "({x}[0]?{}:{})",
                    group("Err", &[b], 1)?,
                    group("Ok", &[a], 1)?
                )
            }
            Kind::Tuple(types) if debug => group("", types, 0)?,
            Kind::List(t) if debug => {
                let item = by_item(t)?;
                format!("{}('[',Array.from({x},{item}),']'{o})", self.need("group"))
            }
            Kind::Same(t) if debug => {
                let inner = self.text(style, &x, t, options)?;
                format!("{}('Reverse(',[{inner}],')'{o})", self.need("group"))
            }
            Kind::Range(tag, Some(t)) if debug && tag != "RangeInclusive" => {
                let mut parts = Vec::new();
                if matches!(tag, "Range" | "RangeFrom") {
                    parts.push(self.text(style, &format!("{x}.start"), t, options)?);
                }
                parts.push(
                    if tag == "RangeToInclusive" {
                        "'..='"
                    } else {
                        "'..'"
                    }
                    .into(),
                );
                if tag != "RangeFrom" {
                    parts.push(self.text(style, &format!("{x}.end"), t, options)?);
                }
                format!("({})", parts.join("+"))
            }
            Kind::Library("ParseIntError") if debug => {
                format!("{}({x}{o})", self.need("showParseError"))
            }
            Kind::Library("ParseIntError" | "ParseFloatError" | "TryFromIntError")
                if style == "Display" =>
            {
                self.text(style, &x, Ty::STR, options)?
            }
            Kind::Library("TryFromIntError") if debug => {
                format!("{}('TryFromIntError(',['()'],')'{o})", self.need("group"))
            }
            Kind::Library("dyn Debug") if debug => {
                format!("{x}({})", if plain { "" } else { "o" })
            }
            Kind::Record(_) | Kind::Enum(_) => {
                let path = format!("core::fmt::{style}");
                let name = self.implementation(&path, "fmt", &[ty])?;
                format!("{}({name},{x}{o})", self.need("show"))
            }
            _ => return Err(format!("unsupported {style} formatting of {ty}")),
        })
    }

    /// An iterator over a value that is one already.
    pub fn iterator(&self, expr: &str, ty: Ty) -> Res {
        match self.kind(ty) {
            Kind::Iter(..) => Ok(expr.into()),
            Kind::Range("Range", _) => Ok(format!("{}({expr})", self.need("range"))),
            Kind::Range("RangeInclusive", _) => {
                Ok(format!("{}({expr})", self.need("rangeInclusive")))
            }
            Kind::Range("RangeFrom", Some(t)) => {
                let next = convert(format!("r.start+{}", if wide(t) { "1n" } else { "1" }), t)?;
                Ok(format!(
                    "{}({expr},r=>{{let x=r.start;r.start={next};return x}})",
                    self.need("rangeFrom")
                ))
            }
            Kind::Ref(Mutability::Mut, t) => {
                let access = if self.identity(t) { "" } else { ".value" };
                self.iterator(&format!("{expr}{access}"), t)
            }
            Kind::Same(t) => self.iterator(expr, t),
            Kind::Record(_) | Kind::Enum(_) => {
                self.item(ty)?;
                let next = self.implementation("core::iter::Iterator", "next", &[ty])?;
                let back =
                    self.implementation("core::iter::DoubleEndedIterator", "next_back", &[ty]);
                let this = if self.identity(ty) {
                    expr.into()
                } else {
                    format!("{{value:{expr}}}")
                };
                let back = back.map_or(String::new(), |b| format!(",{b}"));
                Ok(format!("{}({this},{next}{back})", self.need("custom")))
            }
            _ => Err(format!("unsupported iterator {ty}")),
        }
    }

    // BTree iteration follows Rust key order, even when JS string order differs.
    // A mutable reference to a scalar needs a setter into the original Map.
    pub fn map_iter(&self, map: &str, ty: Ty, method: &str) -> Res {
        let (key, value) = match self.kind(ty) {
            Kind::Map(key, value) => (key, Some(value)),
            Kind::Set(key) => (key, None),
            _ => return Err(String::new()),
        };
        let mut keys = format!("Array.from({map}.keys())");
        if matches!(self.tag(ty), Some("BTreeMap" | "BTreeSet")) {
            let compare = self.compare(("a", key), ("b", key), true)?;
            write!(keys, ".sort((a,b)=>{compare})").unwrap();
        }
        if method != "keys"
            && let Some(v) = value
        {
            let item = if matches!(method, "iter_mut" | "values_mut") && !self.identity(v) {
                format!("{}({map},k)", self.need("mapCell"))
            } else {
                format!("{map}.get(k)")
            };
            let element = if matches!(method, "values" | "values_mut") {
                item
            } else {
                format!("[k,{item}]")
            };
            write!(keys, ".map(k=>{element})").unwrap();
        }
        Ok(format!("{}({keys})", self.need("iter")))
    }

    /// `IntoIterator::into_iter`: the iterator's value and its type.
    pub fn iterate(&self, expr: &str, ty: Ty) -> Res<(String, Ty)> {
        let method = self.method("core::iter::IntoIterator", "into_iter")?;
        let found = self.resolve(method, Ty::list(&[ty]));
        let ret = self.normalize(self.sigs.fns[method].ret.subst(&[ty]));
        let iter = |v: &str| format!("{}({v})", self.need("iter"));
        if self.hir.is_program(found.function) {
            return Ok((format!("{}({expr})", self.name(found)), ret));
        }
        let value = match self.kind(ty) {
            Kind::Map(..) | Kind::Set(_) => self.map_iter(expr, ty, "iter")?,
            Kind::Ref(m, t) if matches!(self.kind(t), Kind::Map(..) | Kind::Set(_)) => {
                let (map, _) = self.view(expr.into(), ty);
                self.map_iter(
                    &map,
                    t,
                    if m == Mutability::Mut {
                        "iter_mut"
                    } else {
                        "iter"
                    },
                )?
            }
            Kind::List(_) => iter(expr),
            Kind::Option(_) => iter(&format!("{expr}===null?[]:[{expr}]")),
            Kind::Ref(Mutability::Not, t) => match self.kind(t) {
                Kind::List(_) => iter(expr),
                Kind::Option(_) => iter(&format!("{expr}===null?[]:[{expr}]")),
                _ => return Err(format!("unsupported iteration of {ty}")),
            },
            Kind::Ref(Mutability::Mut, t) if matches!(self.kind(t), Kind::List(_)) => {
                let (list, inner) = self.view(expr.into(), ty);
                self.iter_mut(&list, inner)?
            }
            _ if ret == ty => expr.into(),
            _ => return Err(format!("unsupported iteration of {ty}")),
        };
        Ok((value, ret))
    }

    /// The elements of a list as `&mut T`.
    pub fn iter_mut(&self, list: &str, ty: Ty) -> Res {
        let Kind::List(item) = self.kind(ty) else {
            return Err(format!("unsupported iteration of {ty}"));
        };
        let iter = self.need("iter");
        Ok(if self.identity(item) {
            format!("{iter}({list})")
        } else {
            format!("{iter}({list},{})", self.need("cell"))
        })
    }

    /// Notes whether a function's placeholders have options.
    pub fn enter(&self, body: &Body) {
        self.options.set(body.blocks.iter().any(|(_, block)| {
            matches!(block.terminator.kind, flux_mir::TerminatorKind::Call { func, .. }
                if self.hir.items.functions[func].name.as_str() == "new_v1_formatted")
        }));
    }

    /// Whether an iterator can also run from its end.
    pub fn double_ended(&self, ty: Ty) -> bool {
        match self.kind(ty) {
            Kind::Range("Range" | "RangeInclusive", _) => true,
            Kind::Ref(Mutability::Mut, t) | Kind::Same(t) => self.double_ended(t),
            Kind::Iter(tag, args) => match tag {
                "Map" | "Filter" | "FilterMap" | "Rev" | "Copied" | "Cloned" | "Inspect" => {
                    self.double_ended(args[0])
                }
                "Enumerate" => self.double_ended(args[0]) && self.exact(args[0]),
                "Chain" => self.double_ended(args[0]) && self.double_ended(args[1]),
                "Chars" | "CharIndices" | "Bytes" | "Split" | "SplitInclusive"
                | "SplitWhitespace" | "Lines" | "Once" | "Empty" => true,
                _ => tag.contains("::"),
            },
            Kind::Record(_) | Kind::Enum(_) => self
                .implementation("core::iter::DoubleEndedIterator", "next_back", &[ty])
                .is_ok(),
            _ => false,
        }
    }

    /// Whether an iterator knows how many items remain.
    pub fn exact(&self, ty: Ty) -> bool {
        match self.kind(ty) {
            Kind::Range("Range", _) => true,
            Kind::Same(t) | Kind::Ref(Mutability::Mut, t) => self.exact(t),
            Kind::Iter(tag, args) => match tag {
                "Map" | "Rev" | "Copied" | "Cloned" | "Inspect" | "Enumerate" => {
                    self.exact(args[0])
                }
                "Bytes" | "Once" | "Empty" => true,
                _ => tag.contains("::"),
            },
            _ => false,
        }
    }

    /// Whether a type can cross the boundary to JavaScript.
    pub fn exportable(&self, ty: Ty) -> bool {
        self.boundary(ty, &mut HashSet::new(), false)
    }

    /// The browser observes owned records and arrays recursively. Interior
    /// mutation through a shared handle could bypass the proxy for the model.
    pub fn tracked(&self, ty: Ty) -> bool {
        self.boundary(ty, &mut HashSet::new(), true)
    }

    fn boundary(&self, ty: Ty, seen: &mut HashSet<Ty>, reactive: bool) -> bool {
        if !seen.insert(ty) {
            return true;
        }
        match self.kind(ty) {
            // A view can carry an empty optional capture handle. Construction
            // of a RefCell still has no lowering and fails at compile time.
            Kind::Option(t) if self.app && self.kind(t) == Kind::Library("RefCell") => true,
            Kind::Entry(_) | Kind::Iter(..) | Kind::Library(_) | Kind::Unsupported => false,
            Kind::Function => !reactive && matches!(ty.kind(), TyKind::FnPtr(_)),
            Kind::Cell(_) if reactive => false,
            Kind::Map(_, t) => self.boundary(t, seen, reactive),
            Kind::Shared(_) if reactive && !self.app => false,
            Kind::Record(id)
                if self.app
                    && self.hir.items.structs[id].name.as_str() == "Derived"
                    && self.hir.items.modules[self.hir.items.structs[id].loc.module]
                        .parent
                        .is_none() =>
            {
                matches!(ty.kind(),TyKind::Adt(_, [t]) if self.boundary(*t, seen, reactive))
            }
            Kind::Ref(m, t) if reactive => m == Mutability::Not && t == Ty::STR,
            Kind::Tuple(types) => types.iter().all(|&t| self.boundary(t, seen, reactive)),
            Kind::Record(id) | Kind::Enum(id) => self
                .variants(ty, id)
                .iter()
                .flatten()
                .all(|&t| self.boundary(t, seen, reactive)),
            Kind::Result(a, b) => {
                self.boundary(a, seen, reactive) && self.boundary(b, seen, reactive)
            }
            Kind::List(t)
            | Kind::Option(t)
            | Kind::Ref(_, t)
            | Kind::Same(t)
            | Kind::Shared(t)
            | Kind::Cell(t) => self.boundary(t, seen, reactive),
            _ => true,
        }
    }
}

pub fn float(bits: u64, ty: FloatTy) -> String {
    let value = match ty {
        FloatTy::F32 => f64::from(f32::from_bits(bits as u32)),
        FloatTy::F64 => f64::from_bits(bits),
    };
    if value.is_nan() {
        "NaN".into()
    } else if value.is_infinite() {
        if value < 0.0 {
            "(-Infinity)"
        } else {
            "Infinity"
        }
        .into()
    } else {
        // Rust prints the shortest digits that read back as the value.
        let text = format!("{value:?}");
        let text = text.strip_suffix(".0").unwrap_or(&text);
        if value.is_sign_negative() {
            format!("({text})")
        } else {
            text.into()
        }
    }
}

fn global(ty: Ty) -> bool {
    matches!(ty.kind(), TyKind::Adt(id, []) if id.name.as_str() == "Global")
}
