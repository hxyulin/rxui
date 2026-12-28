//! Emit the JavaScript for one function from its MIR.
use crate::{
    align::pointer,
    flow::{self, Chunk, Jump},
    stdlib,
    types::{Kind, Program, Res, convert, integer, property, wide},
};
use flux_mir::{
    AggregateKind, BasicBlock, BinOp, Body, Constant, Local, Operand, Place, ProjectionElem,
    Rvalue, Statement, StatementKind, TerminatorKind, UnOp,
};
use flux_ty::{Instance, IntTy, Mutability, Ty, TyKind};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fmt::Write,
};

/// A place in JavaScript terms.
enum Loc {
    /// A variable.
    Var(String),
    /// `object[key]`, with the key as written after the object.
    Prop(String, String),
    /// An element of a tuple, which changes by replacing the tuple.
    Part(Box<Loc>, u32),
    /// Only a value, such as part of a slice.
    Value(String),
}

impl Loc {
    fn read(&self) -> String {
        match self {
            Loc::Var(name) | Loc::Value(name) => name.clone(),
            Loc::Prop(object, key) => format!("{object}{key}"),
            Loc::Part(tuple, i) => format!("{}[{i}]", tuple.read()),
        }
    }

    fn write(&self, value: &str) -> Res {
        match self {
            Loc::Var(_) | Loc::Prop(..) => Ok(format!("{}={value};", self.read())),
            Loc::Part(tuple, i) => tuple.write(&format!("{}.with({i},{value})", tuple.read())),
            Loc::Value(_) => Err("unsupported assignment".into()),
        }
    }

    /// A cell that reads and writes the place. Its object and key are
    /// evaluated now. A variable is one place for the whole call.
    fn cell(&self, p: &Program) -> Res {
        match self {
            Loc::Var(v) => Ok(format!(
                "({{get value(){{return {v}}},set value(x){{{v}=x}}}})"
            )),
            Loc::Prop(object, key) if key == ".value" => Ok(object.clone()),
            Loc::Prop(object, key) => {
                let key = match key.strip_prefix('.') {
                    Some(name) => format!("'{name}'"),
                    None => key[1..key.len() - 1].into(),
                };
                Ok(format!("{}({object},{key})", p.need("cell")))
            }
            Loc::Part(tuple, i) => Ok(format!("{}({},{i})", p.need("part"), tuple.cell(p)?)),
            Loc::Value(_) => Err("unsupported mutable borrow".into()),
        }
    }
}

pub struct Emitter<'a, 'p> {
    p: &'a Program<'p>,
    body: Body,
    used: RefCell<BTreeSet<usize>>,
    pointer_locals: RefCell<BTreeSet<usize>>,
    pointer_sources: pointer::Sources,
    /// Single uses of a temporary in the block that sets it.
    moves: HashSet<Local>,
    fused: HashMap<BasicBlock, crate::fusion::Step>,
    groups: HashMap<Local, usize>,
    cells: HashSet<usize>,
    aliases: RefCell<HashMap<Local, String>>,
    /// The number of edges into each reachable block.
    edges: HashMap<BasicBlock, usize>,
    pending: RefCell<BTreeSet<usize>>,
    jumps: RefCell<Vec<Jump>>,
}

/// Split deep branches into separate chunks to bound parser recursion.
const DEPTH: usize = 40;

impl<'a, 'p> Emitter<'a, 'p> {
    pub fn new(p: &'a Program<'p>, instance: Instance) -> Res<Self> {
        let body = p.body(instance)?;
        p.enter(&body);
        Self::with_body(p, body)
    }

    fn with_body(p: &'a Program<'p>, body: Body) -> Res<Self> {
        // Materialize each mutably borrowed local once per invocation.
        // Repeated Vec::push in a loop can then borrow the same slot without
        // allocating a getter and setter for every element.
        let mut cells = HashSet::new();
        for (_, block) in body.blocks.iter() {
            for stmt in &block.statements {
                if let StatementKind::Assign(
                    _,
                    Rvalue::Ref {
                        place,
                        raw: false,
                        mutability: Mutability::Mut,
                        ..
                    },
                ) = &stmt.kind
                    && place.projection.is_empty()
                    && !p.identity(p.normalize(body.locals[place.local].ty))
                {
                    cells.insert(place.local.index());
                }
            }
        }
        let (moves, once) = single_uses(&body);
        let mut emitter = Self {
            cells,
            p,
            moves,
            fused: HashMap::new(),
            groups: HashMap::new(),
            aliases: RefCell::default(),
            pointer_sources: pointer::Sources::new(p, &body),
            pointer_locals: RefCell::default(),
            body,
            used: RefCell::default(),
            edges: HashMap::new(),
            pending: RefCell::default(),
            jumps: RefCell::default(),
        };
        let mut stack = vec![Body::entry()];
        emitter.edges.insert(Body::entry(), 2);
        while let Some(block) = stack.pop() {
            for next in emitter.body.blocks[block].terminator.kind.successors() {
                let next = emitter.thread(next);
                let count = emitter.edges.entry(next).or_default();
                *count += 1;
                if *count == 1 {
                    stack.push(next);
                }
            }
        }
        emitter.fused = crate::fusion::text(p, &emitter.body, &once, &emitter.edges);
        for step in emitter.fused.values() {
            if let crate::fusion::Step::NextGroup(width, local) = *step {
                emitter.groups.insert(local, width);
            }
        }
        Ok(emitter)
    }

    /// Whether a statement has nothing to do in JavaScript.
    fn idle(&self, statement: &Statement) -> bool {
        match &statement.kind {
            StatementKind::Assign(place, Rvalue::Use(_) | Rvalue::Aggregate(..)) => {
                self.body.place_ty(place, self.p.sigs) == Ty::UNIT
            }
            StatementKind::Assign(..) => false,
            StatementKind::StorageDead(_) | StatementKind::PlaceMention(_) => true,
        }
    }

    /// Skips blocks that only jump.
    fn thread(&self, mut block: BasicBlock) -> BasicBlock {
        for _ in 0..self.body.blocks.iter().len() {
            let data = &self.body.blocks[block];
            match data.terminator.kind {
                TerminatorKind::Goto(next) | TerminatorKind::Drop { target: next, .. }
                    if data.statements.iter().all(|s| self.idle(s)) =>
                {
                    block = next;
                }
                _ => break,
            }
        }
        block
    }

    /// Admits a local the first time the code mentions it.
    fn local(&self, local: Local) -> Res<(Loc, Ty)> {
        let ty = self.p.normalize(self.body.locals[local].ty);
        if let Some(name) = self.aliases.borrow().get(&local) {
            return Ok((Loc::Value(name.clone()), ty));
        }
        if self.used.borrow_mut().insert(local.index()) && !self.p.supported(ty) {
            return Err(format!("unsupported type {ty} for local {}", local.index()));
        }
        let name = format!("v{}", local.index());
        if self.cells.contains(&local.index()) {
            Ok((Loc::Prop(name, ".value".into()), ty))
        } else {
            Ok((Loc::Var(name), ty))
        }
    }

    /// A cursor slot is only exposed to the dedicated pointer operations.
    fn pointer_local(&self, local: Local, item: Ty) -> Res<usize> {
        let ty = self.p.normalize(self.body.locals[local].ty);
        if local == Body::RETURN || self.body.is_param(local) || pointer::element(ty) != Some(item)
        {
            return Err(pointer::UNSUPPORTED.into());
        }
        let i = local.index();
        self.pointer_locals.borrow_mut().insert(i);
        Ok(i)
    }

    fn pointer_operand(&self, operand: &Operand, item: Ty) -> Res<usize> {
        if let Operand::Copy(place) | Operand::Move(place) = operand
            && place.projection.is_empty()
        {
            return self.pointer_local(place.local, item);
        }
        Err(pointer::UNSUPPORTED.into())
    }

    fn pointer_call(
        &self,
        js: &mut String,
        function: flux_hir::FunctionId,
        args: &[Operand],
        dest: &Place,
        item: Ty,
    ) -> Res<()> {
        let p = self.p;
        if !dest.projection.is_empty() {
            return Err(pointer::UNSUPPORTED.into());
        }
        let to = self.pointer_local(dest.local, item)?;
        match args {
            [slice]
                if self
                    .pointer_sources
                    .is_base(p, &self.body, function, slice, item) =>
            {
                let (value, _) = self.operand(slice)?;
                writeln!(js, "v{to}={value};v{to}l=v{to}.length;v{to}i=0;").unwrap();
            }
            [base, offset]
                if pointer::is_add(
                    p,
                    function,
                    p.normalize(self.body.operand_ty(offset, p.sigs)),
                ) =>
            {
                let base = self.pointer_operand(base, item)?;
                let (offset, _) = self.operand(offset)?;
                let limit = i32::MAX as u32 / pointer::width(item);
                let add = p.need("sliceOffset");
                writeln!(
                    js,
                    "v{to}i={add}(v{base}l,v{base}i,{offset},{limit});v{to}=v{base};v{to}l=v{base}l;"
                )
                .unwrap();
            }
            _ => return Err(pointer::UNSUPPORTED.into()),
        }
        Ok(())
    }

    /// The place, its type, and whether it is an object behind `&mut`,
    /// which an assignment overwrites instead of replacing.
    fn place(&self, place: &Place) -> Res<(Loc, Ty, bool)> {
        self.project(place, false)
    }

    fn project(&self, place: &Place, writable: bool) -> Res<(Loc, Ty, bool)> {
        let p = self.p;
        let (mut loc, mut ty) = self.local(place.local)?;
        let mut variant = 0;
        let mut through = false;
        for elem in &*place.projection {
            let kind = p.kind(ty);
            let unsupported = || Err(format!("unsupported place {place:?} in {ty}"));
            match *elem {
                ProjectionElem::Deref => match kind {
                    Kind::Ref(Mutability::Not, inner) => {
                        loc = Loc::Value(loc.read());
                        ty = inner;
                    }
                    Kind::Ref(Mutability::Mut, inner) => {
                        through = p.identity(inner);
                        if !through {
                            loc = Loc::Prop(loc.read(), ".value".into());
                        }
                        ty = inner;
                    }
                    _ => return unsupported(),
                },
                ProjectionElem::BoxDeref => match kind {
                    Kind::Same(inner) => ty = inner,
                    _ => return unsupported(),
                },
                ProjectionElem::Downcast(v) => {
                    variant = v;
                    continue;
                }
                ProjectionElem::Field(i) => {
                    // A box's own fields are its pointer and allocator.
                    if p.tag(ty) == Some("Box") {
                        return unsupported();
                    }
                    let next = match ty.kind() {
                        TyKind::Tuple(types) => types[i as usize],
                        TyKind::Closure(_, args) => {
                            flux_ty::ClosureArgs::split(args).upvar_types()[i as usize]
                        }
                        _ => p.field(ty, variant, i as usize),
                    };
                    let at = |i: u32| format!("[{i}]");
                    loc = match kind {
                        Kind::Tuple(_) => Loc::Part(Box::new(loc), i),
                        Kind::Function => Loc::Prop(loc.read(), at(i)),
                        Kind::Record(id) => {
                            let field = &p.hir.items.structs[id].fields[i as usize];
                            Loc::Prop(loc.read(), property(field.name.as_str()))
                        }
                        Kind::Enum(_) => Loc::Prop(loc.read(), at(i + 1)),
                        Kind::Result(..) => Loc::Prop(loc.read(), at(1)),
                        Kind::Option(_) if variant == 1 => loc,
                        Kind::Range(..) => {
                            let TyKind::Adt(id, _) = ty.kind() else {
                                return unsupported();
                            };
                            let field = &p.hir.items.structs[id.strukt].fields[i as usize];
                            Loc::Prop(loc.read(), property(field.name.as_str()))
                        }
                        Kind::Same(_) => loc,
                        _ => return unsupported(),
                    };
                    ty = next;
                    through = false;
                }
                ProjectionElem::Index(i) => {
                    let Kind::List(item) = kind else {
                        return unsupported();
                    };
                    let key = self.local(i)?.0.read();
                    loc = if let Some(width) = self.groups.get(&place.local) {
                        let list = loc.read();
                        Loc::Prop(format!("{list}.v"), format!("[{list}.i-{width}+{key}]"))
                    } else {
                        Loc::Prop(loc.read(), format!("[{key}]"))
                    };
                    ty = item;
                    through = false;
                }
                ProjectionElem::ConstantIndex {
                    offset, from_end, ..
                } => {
                    let Kind::List(item) = kind else {
                        return unsupported();
                    };
                    let list = loc.read();
                    let key = match from_end {
                        true => format!("[{list}.length-{offset}]"),
                        false => format!("[{offset}]"),
                    };
                    loc = Loc::Prop(list, key);
                    ty = item;
                    through = false;
                }
                ProjectionElem::Subslice { from, to, from_end } => {
                    let list = loc.read();
                    let end = match from_end {
                        true => format!("{list}.length-{to}"),
                        false => to.to_string(),
                    };
                    // A pattern such as [_, ref mut tail @ ..] borrows the
                    // original storage even though no IndexMut call is left.
                    loc = Loc::Value(if writable {
                        format!("{}({list},{from},{end})", p.need("sliceMut"))
                    } else if p.align
                        && matches!(kind,Kind::List(item) if item.as_int()==Some(flux_ty::IntTy::U8))
                    {
                        format!("{}({list},{from},{end})", p.need("byteRange"))
                    } else {
                        format!("{list}.slice({from},{end})")
                    });
                    ty = match ty.kind() {
                        TyKind::Array(item, _) => Ty::array(item, u64::from(to - from)),
                        _ => ty,
                    };
                    through = false;
                }
            }
            ty = p.normalize(ty);
            variant = 0;
        }
        Ok((loc, ty, through))
    }

    fn operand(&self, value: &Operand) -> Res<(String, Ty)> {
        let p = self.p;
        match value {
            Operand::Copy(place) | Operand::Move(place) => {
                if matches!(&*place.projection, [ProjectionElem::Deref])
                    && let Some(item) =
                        pointer::element(p.normalize(self.body.locals[place.local].ty))
                {
                    let i = self.pointer_local(place.local, item)?;
                    return Ok((format!("{}(v{i},v{i}i,v{i}l)", p.need("sliceRead")), item));
                }
                let (loc, ty, _) = self.place(place)?;
                if ty == Ty::UNIT {
                    return Ok(("undefined".into(), ty));
                }
                let moved = matches!(value, Operand::Move(_))
                    || (place.projection.is_empty() && self.moves.contains(&place.local));
                let expr = loc.read();
                Ok((if moved { expr } else { p.copy(&expr, ty)? }, ty))
            }
            Operand::Const(constant) => {
                let ty = p.normalize(constant.ty());
                let expr = match *constant {
                    Constant::Int { bits, ty } => {
                        p.constant(&flux_mir::eval::Value::Int { bits, ty }, Ty::int(ty))?
                    }
                    Constant::Bool(b) => b.to_string(),
                    Constant::Char(c) => (c as u32).to_string(),
                    Constant::Float { bits, ty } => crate::types::float(bits, ty),
                    Constant::Unit => "undefined".into(),
                    Constant::FnItem(ty) => match p.normalize(ty).kind() {
                        TyKind::FnDef(f) => p.function(f.function, f.args)?,
                        _ => return Err("unsupported function value".into()),
                    },
                    Constant::Fn { function, args, .. } => p.function(function, args)?,
                    Constant::Promoted { index, ty } => {
                        let value = self
                            .body
                            .promoted
                            .get(index as usize)
                            .ok_or("missing promoted constant")?;
                        match p.normalize(ty).kind() {
                            TyKind::Ref(Mutability::Not, inner) => p.constant(value, inner)?,
                            _ => return Err(format!("unsupported constant of type {ty}")),
                        }
                    }
                    Constant::Item { id, args, ty } => p.item_constant(id, args, ty)?,
                    // A static of a supported type cannot change.
                    Constant::ItemRef { id, ty, .. } | Constant::Static { id, ty } => {
                        let args = match *constant {
                            Constant::ItemRef { args, .. } => args,
                            _ => &[],
                        };
                        match p.normalize(ty).kind() {
                            TyKind::Ref(Mutability::Not, inner) => {
                                p.item_constant(id, args, inner)?
                            }
                            _ => return Err(format!("unsupported constant of type {ty}")),
                        }
                    }
                    Constant::Inline { index, .. } => {
                        let constant = self.body.inline_constants.get(index as usize);
                        let constant = constant.ok_or("missing inline constant")?.clone();
                        let mut code = String::new();
                        Self::with_body(p, constant)?.function(&mut code, "", false)?;
                        format!("({})()", code.trim_end())
                    }
                    _ => return Err(format!("unsupported operand {value:?}")),
                };
                let expr = if let TyKind::Ref(Mutability::Not, inner) = ty.kind() {
                    p.borrow_table(expr, inner)
                } else {
                    expr
                };
                Ok((expr, ty))
            }
        }
    }

    fn operands(&self, values: &[Operand]) -> Res<Vec<(String, Ty)>> {
        values.iter().map(|value| self.operand(value)).collect()
    }

    fn expression(&self, rhs: &Rvalue, ty: Ty) -> Res {
        let p = self.p;
        match rhs {
            Rvalue::Use(x) => Ok(self.operand(x)?.0),
            Rvalue::Len { place, .. } => {
                if let Some(width) = self.groups.get(&place.local) {
                    return Ok(width.to_string());
                }
                let (loc, list, _) = self.place(place)?;
                match p.kind(list) {
                    Kind::List(_) => Ok(format!("{}.length", loc.read())),
                    _ => Err(format!("unsupported length of {list}")),
                }
            }
            Rvalue::Cast(x, _) => {
                let (x, from) = self.operand(x)?;
                stdlib::cast(&x, from, ty, p)
            }
            Rvalue::Ref {
                raw: false,
                mutability: Mutability::Not,
                place,
                ..
            } => Ok(self.place(place)?.0.read()),
            Rvalue::Ref {
                raw: false, place, ..
            } => {
                let (loc, target, _) = self.project(place, true)?;
                if p.identity(target) {
                    Ok(loc.read())
                } else {
                    loc.cell(p)
                }
            }
            Rvalue::Aggregate(kind, args) => {
                let args: Vec<_> = self.operands(args)?.into_iter().map(|(x, _)| x).collect();
                match kind {
                    AggregateKind::Tuple | AggregateKind::Array(_) => {
                        Ok(format!("[{}]", args.join(",")))
                    }
                    AggregateKind::Struct(_) => p.aggregate(ty, 0, &args),
                    AggregateKind::Variant(_, variant) => p.aggregate(ty, *variant, &args),
                    AggregateKind::Closure => p.closure(ty, &args),
                    AggregateKind::Union(..) => Err("unsupported union".into()),
                }
            }
            Rvalue::Repeat(x, count) => {
                let (x, item) = self.operand(x)?;
                let count = count.as_usize().ok_or("array without a length")?;
                let copy = p.copy(&x, item)?;
                Ok(format!("Array.from({{length:{count}}},()=>{copy})"))
            }
            Rvalue::Discriminant(place) | Rvalue::DiscriminantForDrop(place) => {
                let (loc, enumeration, _) = self.place(place)?;
                stdlib::discriminant(p, &loc.read(), enumeration)
            }
            Rvalue::Unsize(x, _) => {
                let (x, from) = self.operand(x)?;
                self.unsize(x, from, ty)
            }
            Rvalue::UnaryOp(op, x) => {
                let (x, _) = self.operand(x)?;
                match op {
                    UnOp::Not if ty == Ty::BOOL => Ok(format!("!{x}")),
                    UnOp::Not => convert(format!("~{x}"), ty),
                    UnOp::Neg => convert(format!("-{x}"), ty),
                }
            }
            Rvalue::BinaryOp(op, a, b) => self.binary(*op, a, b, ty),
            _ => Err(format!("unsupported expression {rhs:?}")),
        }
    }

    fn unsize(&self, x: String, from: Ty, to: Ty) -> Res {
        let p = self.p;
        let unsupported = || Err(format!("unsupported conversion from {from} to {to}"));
        let (source, target) = match (p.kind(from), p.kind(to)) {
            (Kind::Ref(_, a), Kind::Ref(_, b)) | (Kind::Same(a), Kind::Same(b)) => (a, b),
            (Kind::Shared(a), Kind::Shared(b)) => (a, b),
            _ => return unsupported(),
        };
        match (p.kind(source), p.kind(target)) {
            // A mutable slice is the array itself.
            (Kind::List(_), Kind::List(_)) => match from.kind() {
                TyKind::Ref(Mutability::Mut, _) => Ok(format!("{x}.value")),
                _ => Ok(x),
            },
            (Kind::Function, Kind::Function) => Ok(x),
            // The host may borrow an opaque value. No downcasts or TypeId
            // operations are available in this target.
            (_, Kind::Library("dyn Any"))
                if matches!(from.kind(), TyKind::Ref(Mutability::Not, _)) =>
            {
                Ok(x)
            }
            (_, Kind::Library("dyn Debug")) => {
                Ok(format!("(x=>o=>{})({x})", p.text("Debug", "x", from, "o")?))
            }
            _ => unsupported(),
        }
    }

    fn binary(&self, op: BinOp, a: &Operand, b: &Operand, ty: Ty) -> Res {
        use BinOp::*;
        let ((a, operand), (b, amount)) = (self.operand(a)?, self.operand(b)?);
        // Pointers and function addresses have no JavaScript value.
        match self.p.kind(operand) {
            Kind::Int(_) | Kind::Float(_) | Kind::Bool | Kind::Char => {}
            _ => return Err(format!("unsupported operator on {operand}")),
        }
        if matches!(op, Shl | Shr) {
            return crate::types::shift(ty, &a, &b, amount, op == Shl);
        }
        let op = match op {
            Add => "+",
            Sub => "-",
            Mul if ty.as_int().is_some() && !wide(ty) => {
                return convert(format!("Math.imul({a},{b})"), ty);
            }
            Mul => "*",
            Shl | Shr => unreachable!(),
            BitAnd => "&",
            BitOr => "|",
            BitXor => "^",
            Eq => return Ok(format!("{a}==={b}")),
            Ne => return Ok(format!("{a}!=={b}")),
            Lt => return Ok(format!("{a}<{b}")),
            Le => return Ok(format!("{a}<={b}")),
            Gt => return Ok(format!("{a}>{b}")),
            Ge => return Ok(format!("{a}>={b}")),
            // Flux emits Assert terminators before potentially trapping operations.
            Div => "/",
            Rem => "%",
        };
        convert(format!("{a}{op}{b}"), ty)
    }

    /// Stores a value that is already evaluated without side effects.
    fn assign(&self, js: &mut String, dest: &Place, value: &str) -> Res<()> {
        let (loc, ty, through) = self.project(dest, true)?;
        if ty == Ty::UNIT {
            return Ok(());
        }
        if !through {
            writeln!(js, "{}", loc.write(value)?).unwrap();
            return Ok(());
        }
        match self.p.kind(self.p.view(String::new(), ty).1) {
            Kind::Record(_) | Kind::Range(..) | Kind::Cell(_) => {
                writeln!(js, "Object.assign({},{value});", loc.read()).unwrap();
                Ok(())
            }
            _ => Err(format!("unsupported assignment through &mut {ty}")),
        }
    }

    fn statement(
        &self,
        js: &mut String,
        statement: &Statement,
        last_write: &HashMap<Local, usize>,
        at: usize,
    ) -> Res<()> {
        if self.idle(statement) {
            return Ok(());
        }
        if let StatementKind::Assign(dest, rhs) = &statement.kind {
            let ty = self.p.normalize(self.body.place_ty(dest, self.p.sigs));
            if let Some(item) = pointer::element(ty) {
                if !dest.projection.is_empty() {
                    return Err(pointer::UNSUPPORTED.into());
                }
                let Rvalue::Use(from) = rhs else {
                    return Err(pointer::UNSUPPORTED.into());
                };
                let from = self.pointer_operand(from, item)?;
                let to = self.pointer_local(dest.local, item)?;
                writeln!(js, "v{to}=v{from};v{to}l=v{from}l;v{to}i=v{from}i;").unwrap();
                return Ok(());
            }
            let value = self.expression(rhs, ty)?;
            // The destination has exactly one read in this block. Forward a
            // plain variable only after its final assignment here. Never delay
            // a property read, clone, conversion or function call.
            let source = match rhs {
                Rvalue::Use(Operand::Copy(from) | Operand::Move(from))
                | Rvalue::Ref { place: from, .. } => Some(from.local),
                _ => None,
            };
            if self.moves.contains(&dest.local)
                && self.p.supported(ty)
                && source.is_some_and(|from| last_write.get(&from).is_none_or(|&last| last < at))
                && value
                    .strip_prefix('v')
                    .is_some_and(|n| n.parse::<usize>().is_ok())
            {
                self.aliases.borrow_mut().insert(dest.local, value);
                return Ok(());
            }
            self.assign(js, dest, &value)?;
        }
        Ok(())
    }

    fn call(&self, js: &mut String, call: String, dest: &Place, diverges: bool) -> Res<()> {
        let ty = self.p.normalize(self.body.place_ty(dest, self.p.sigs));
        if diverges || ty == Ty::UNIT {
            writeln!(js, "{call};").unwrap();
        } else if dest.projection.is_empty() {
            self.assign(js, dest, &call)?;
        } else {
            // The call may change other parts of the destination.
            writeln!(js, "{{const x={call};").unwrap();
            self.assign(js, dest, "x")?;
            js.push_str("}\n");
        }
        Ok(())
    }

    /// Continues at `target`, in place if nothing else reaches it.
    fn goto(&self, js: &mut String, target: BasicBlock, depth: usize) -> Res<()> {
        let target = self.thread(target);
        let data = &self.body.blocks[target];
        // A shared return needs no join label or extra jump.
        if (self.edges[&target] == 1 && depth < DEPTH)
            || (matches!(data.terminator.kind, TerminatorKind::Return)
                && data.statements.iter().all(|s| self.idle(s)))
        {
            return self.block(js, target, depth);
        }
        self.pending.borrow_mut().insert(target.index());
        self.jumps.borrow_mut().push(Jump {
            at: js.len(),
            target: target.index(),
        });
        Ok(())
    }

    fn block(&self, js: &mut String, mut block: BasicBlock, depth: usize) -> Res<()> {
        loop {
            let data = &self.body.blocks[block];
            let mut last_write = HashMap::new();
            for (at, stmt) in data.statements.iter().enumerate() {
                if let StatementKind::Assign(place, _) = &stmt.kind
                    && place.projection.is_empty()
                {
                    last_write.insert(place.local, at);
                }
            }
            for (at, statement) in data.statements.iter().enumerate() {
                self.statement(js, statement, &last_write, at)?;
            }
            let next = match &data.terminator.kind {
                TerminatorKind::Return => {
                    let ty = self.p.normalize(self.body.locals[Body::RETURN].ty);
                    if ty == Ty::UNIT {
                        js.push_str("return;\n");
                    } else {
                        let (loc, _) = self.local(Body::RETURN)?;
                        writeln!(js, "return {};", loc.read()).unwrap();
                    }
                    return Ok(());
                }
                TerminatorKind::Unreachable => {
                    js.push_str("throw new Error('unreachable');\n");
                    return Ok(());
                }
                TerminatorKind::Assert {
                    cond,
                    expected,
                    msg,
                    target,
                } => {
                    let (cond, _) = self.operand(cond)?;
                    let not = if *expected { "!" } else { "" };
                    let text = msg.text();
                    writeln!(js, "if({not}{cond})throw new RangeError('{text}');").unwrap();
                    *target
                }
                // Admitted types have no observable destructor.
                TerminatorKind::Goto(target) | TerminatorKind::Drop { target, .. } => *target,
                TerminatorKind::Call {
                    func,
                    args,
                    dest,
                    target,
                    generic_args,
                } => {
                    let ret = self.p.normalize(self.body.place_ty(dest, self.p.sigs));
                    if let Some(item) = pointer::element(ret) {
                        self.pointer_call(js, *func, args, dest, item)?;
                    } else {
                        let args = self.operands(args)?;
                        let call = match self.fused.get(&block) {
                            Some(crate::fusion::Step::PassCache) => {
                                stdlib::call(self.p, *func, generic_args, &args, ret, true)?
                            }
                            Some(step) => step.emit(self.p, &args),
                            None => stdlib::call(self.p, *func, generic_args, &args, ret, false)?,
                        };
                        self.call(js, call, dest, target.is_none())?;
                    }
                    let Some(target) = target else { return Ok(()) };
                    *target
                }
                TerminatorKind::CallIndirect {
                    callee,
                    args,
                    dest,
                    target,
                } => {
                    let (callee, _) = self.operand(callee)?;
                    let args: Vec<_> = self.operands(args)?.into_iter().map(|(x, _)| x).collect();
                    let call = format!("{callee}({})", args.join(","));
                    self.call(js, call, dest, target.is_none())?;
                    let Some(target) = target else { return Ok(()) };
                    *target
                }
                TerminatorKind::SwitchInt {
                    discr,
                    targets,
                    otherwise,
                    variants,
                } => return self.switch(js, discr, targets, *otherwise, *variants, depth),
                term => return Err(format!("unsupported terminator {term:?}")),
            };
            let next = self.thread(next);
            if self.edges[&next] != 1 {
                return self.goto(js, next, depth);
            }
            block = next;
        }
    }

    fn switch(
        &self,
        js: &mut String,
        discr: &Operand,
        targets: &[(u128, BasicBlock)],
        otherwise: BasicBlock,
        variants: Option<flux_hir::StructId>,
        depth: usize,
    ) -> Res<()> {
        let p = self.p;
        let (discr, ty) = self.operand(discr)?;
        let int = ty.as_int().unwrap_or(IntTy::U32);
        let literal = |bits: u128| -> Res {
            let bits = match variants {
                Some(id) => {
                    flux_mir::discriminant_bits(&p.hir.items, &p.mir.discriminants, id, bits as u32)
                        .ok_or("enum without known discriminants")?
                }
                None => bits,
            };
            Ok(integer(bits, int))
        };
        // An Option has exactly two valid tags. The synthetic default
        // is unreachable, so a loop can branch straight to its exit.
        if self.p.align
            && let Some(id) = variants
            && !p.is_program_type(id)
            && p.library(id) == Some("Option")
            && let [(0, none), (1, some)] = targets
        {
            write!(js, "if(!{discr}){{").unwrap();
            self.goto(js, *none, depth + 1)?;
            js.push_str("}\n");
            return self.goto(js, *some, depth + 1);
        }
        if let [(bits, target)] = targets {
            match (ty == Ty::BOOL, bits) {
                (true, 0) => write!(js, "if(!{discr}){{"),
                (true, _) => write!(js, "if({discr}){{"),
                _ => write!(js, "if({discr}==={}){{", literal(*bits)?),
            }
            .unwrap();
            self.goto(js, *target, depth + 1)?;
            js.push_str("}\n");
            return self.goto(js, otherwise, depth + 1);
        }
        let discr = if ty == Ty::BOOL {
            format!("+{discr}")
        } else {
            discr
        };
        write!(js, "switch({discr}){{").unwrap();
        for (bits, target) in targets {
            write!(js, "case {}:", literal(*bits)?).unwrap();
            self.goto(js, *target, depth + 1)?;
        }
        js.push_str("default:");
        self.goto(js, otherwise, depth + 1)?;
        js.push_str("}\n");
        Ok(())
    }

    /// The whole function. `exported` functions convert scalar arguments
    /// that JavaScript code may pass out of range.
    pub fn function(&self, js: &mut String, name: &str, exported: bool) -> Res<()> {
        let start = Body::entry().index();
        let mut chunks = BTreeMap::new();
        self.pending.borrow_mut().insert(start);
        loop {
            let Some(index) = self.pending.borrow_mut().pop_first() else {
                break;
            };
            if chunks.contains_key(&index) {
                continue;
            }
            let mut code = String::new();
            self.block(&mut code, BasicBlock::from_raw(index as u32), 0)?;
            chunks.insert(
                index,
                Chunk {
                    code,
                    jumps: self.jumps.take(),
                },
            );
        }
        let mut params: Vec<_> = self
            .body
            .params()
            .map(|v| format!("v{}", v.index()))
            .collect();
        if let Some(upvars) = &self.body.upvars {
            // A closure is bound to its captures. Calls spread the tuple
            // of its arguments.
            if let Some(last) = params.last_mut() {
                last.insert_str(0, "...");
            }
            if upvars.names.is_empty() {
                params.remove(0);
            }
        }
        let shared_cache = !exported
            && self.body.upvars.is_none()
            && self
                .fused
                .values()
                .any(|s| matches!(s, crate::fusion::Step::CachedBytes));
        if shared_cache {
            params.push("textCache={}".into());
        }
        writeln!(js, "function {name}({}){{", params.join(",")).unwrap();
        for param in self.body.params() {
            let (loc, ty) = self.local(param)?;
            if self.cells.contains(&param.index()) {
                let i = param.index();
                writeln!(js, "v{i}={{value:v{i}}};").unwrap();
            }
            if exported && (ty.as_int().is_some() || ty == Ty::BOOL) {
                let v = loc.read();
                writeln!(js, "{v}={};", convert(v.clone(), ty)?).unwrap();
            }
        }
        let locals: Vec<_> = self
            .used
            .borrow()
            .iter()
            .filter(|&&i| i == 0 || i > self.body.param_count)
            .map(|i| {
                if self.cells.contains(i) {
                    format!("v{i}={{}}")
                } else {
                    format!("v{i}")
                }
            })
            .chain(
                self.pointer_locals
                    .borrow()
                    .iter()
                    .map(|i| format!("v{i},v{i}l,v{i}i")),
            )
            .collect();
        if !locals.is_empty() {
            writeln!(js, "let {};", locals.join(",")).unwrap();
        }
        if !shared_cache
            && self.fused.values().any(|s| {
                matches!(
                    s,
                    crate::fusion::Step::CachedLength { .. } | crate::fusion::Step::CachedBytes
                )
            })
        {
            js.push_str("const textCache={};\n");
        }
        if exported && self.p.align && !self.p.app {
            self.p.need("beginMeasurements");
            js.push_str("const outer=beginMeasurements();try{\n");
            flow::emit(js, &chunks, start);
            js.push_str("}finally{measurements=outer}\n");
        } else {
            flow::emit(js, &chunks, start);
        }
        js.push_str("}\n");
        Ok(())
    }
}

/// Temporaries set once and read once, later in the same block. Reading
/// one of these is a move even where MIR says the type allows a copy.
pub(crate) fn single_uses(body: &Body) -> (HashSet<Local>, HashSet<Local>) {
    #[derive(Default)]
    struct Uses {
        set: Vec<usize>,
        read: Vec<usize>,
        other: usize,
    }
    let mut uses: HashMap<Local, Uses> = HashMap::new();
    let operand = |uses: &mut HashMap<Local, Uses>, op: &Operand, at: usize| {
        if let Operand::Copy(place) | Operand::Move(place) = op {
            let entry = uses.entry(place.local).or_default();
            if place.projection.is_empty() {
                entry.read.push(at);
            } else {
                entry.other += 1;
            }
            for index in place.index_locals() {
                uses.entry(index).or_default().other += 1;
            }
        }
    };
    let set = |uses: &mut HashMap<Local, Uses>, place: &Place, at: usize| {
        let entry = uses.entry(place.local).or_default();
        if place.projection.is_empty() {
            entry.set.push(at);
        } else {
            entry.other += 1;
        }
        for index in place.index_locals() {
            uses.entry(index).or_default().other += 1;
        }
    };
    for (id, data) in body.blocks.iter() {
        for statement in &data.statements {
            let StatementKind::Assign(dest, rhs) = &statement.kind else {
                continue;
            };
            rhs.operands()
                .for_each(|op| operand(&mut uses, op, id.index()));
            if let Rvalue::Ref { place, .. }
            | Rvalue::Len { place, .. }
            | Rvalue::Discriminant(place)
            | Rvalue::DiscriminantForDrop(place) = rhs
            {
                uses.entry(place.local).or_default().other += 1;
            }
            set(&mut uses, dest, id.index());
        }
        let term = &data.terminator.kind;
        term.operands()
            .for_each(|op| operand(&mut uses, op, id.index()));
        if let TerminatorKind::Call { dest, .. } | TerminatorKind::CallIndirect { dest, .. } = term
        {
            // The value arrives in the next block.
            set(&mut uses, dest, usize::MAX);
        }
    }
    let once = uses
        .iter()
        .filter_map(|(&local, u)| {
            (u.set.len() == 1
                && u.read.len() + u.other == 1
                && !body.is_param(local)
                && local != Body::RETURN)
                .then_some(local)
        })
        .collect();
    let moves = uses
        .into_iter()
        .filter(|(local, uses)| {
            matches!((&*uses.set, &*uses.read), ([a], [b]) if a == b)
                && uses.other == 0
                && !body.is_param(*local)
                && *local != Body::RETURN
        })
        .map(|(local, _)| local)
        .collect();
    (moves, once)
}
