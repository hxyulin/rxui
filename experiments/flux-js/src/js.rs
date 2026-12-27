//! Emit an ES module from the checked subset of Flux MIR.
use crate::stdlib::{self, Nullable, scalar};
use std::fmt::Write;

use flux_mir::{
    AggregateKind, BinOp, Body, Constant, Operand, Place, ProjectionElem, Rvalue, StatementKind,
    TerminatorKind, UnOp,
};
use flux_ty::{IntTy, Mutability, Signatures, Ty, TyKind};

// The web ABI has 32-bit indices. Narrow big integers before converting
// to Number so the low bits of a large value survive the conversion.
pub fn wide(ty: Ty) -> bool {
    matches!(
        ty.as_int(),
        Some(IntTy::I64 | IntTy::U64 | IntTy::I128 | IntTy::U128)
    )
}

fn integer(bits: u128, ty: IntTy) -> String {
    let width = match ty {
        IntTy::Usize | IntTy::Isize => 32,
        _ => ty.bits(),
    };
    let suffix = if width > 32 { "n" } else { "" };
    if ty.is_signed() {
        let shift = 128 - width;
        let signed = ((bits << shift) as i128) >> shift;
        format!("({signed}{suffix})")
    } else {
        format!("{bits}{suffix}")
    }
}

// Round at each Rust operation, including unsigned shifts and casts.
pub fn convert(expr: String, ty: Ty) -> Result<String, String> {
    match ty.kind() {
        TyKind::Int(int) if wide(ty) => {
            let op = if int.is_signed() { "asIntN" } else { "asUintN" };
            Ok(format!("BigInt.{op}({},{expr})", int.bits()))
        }
        TyKind::Int(IntTy::I8) => Ok(format!("({expr})<<24>>24")),
        TyKind::Int(IntTy::U8) => Ok(format!("({expr})&255")),
        TyKind::Int(IntTy::I16) => Ok(format!("({expr})<<16>>16")),
        TyKind::Int(IntTy::U16) => Ok(format!("({expr})&65535")),
        TyKind::Int(IntTy::I32) => Ok(format!("({expr})|0")),
        TyKind::Int(IntTy::U32 | IntTy::Usize) => Ok(format!("({expr})>>>0")),
        TyKind::Bool => Ok(format!("!!({expr})")),
        _ => Err(format!("unsupported conversion to {ty}")),
    }
}

pub struct Emitter<'a> {
    pub body: &'a Body,
    pub hir: &'a flux_hir::Hir,
    pub sigs: &'a Signatures,
}

impl Emitter<'_> {
    fn record(&self, ty: Ty) -> Option<&flux_hir::Struct> {
        match ty.kind() {
            TyKind::Adt(id, []) if id.strukt.index() >= self.hir.items.core.structs as usize => {
                Some(&self.hir.items.structs[id.strukt])
            }
            _ => None,
        }
    }

    fn place(&self, p: &Place) -> Result<String, String> {
        let body = self.body;
        let index = p.local.index();
        let ty = body.locals[p.local].ty;
        let (base, fields, access) = match (ty.kind(), &*p.projection) {
            (TyKind::Ref(m, inner), [ProjectionElem::Deref, rest @ ..]) => {
                let access = if m == Mutability::Mut && self.record(inner).is_none() {
                    ".value"
                } else {
                    ""
                };
                (inner, rest, access)
            }
            (_, proj) => (ty, proj, ""),
        };
        match fields {
            [] => Ok(format!("v{index}{access}")),
            [ProjectionElem::Index(i)] if stdlib::slice(ty) => {
                Ok(format!("v{index}[v{}]", i.index()))
            }
            [ProjectionElem::Field(i)] if self.record(base).is_some() => {
                let field = &self.record(base).unwrap().fields[*i as usize];
                Ok(format!("v{index}{access}[{:?}]", field.name.as_str()))
            }
            [ProjectionElem::Downcast(0), ProjectionElem::Field(0)]
                if stdlib::nullable(ty) == Some(Nullable::Parsed) =>
            {
                Ok(format!("v{index}"))
            }
            [ProjectionElem::Downcast(1), ProjectionElem::Field(0)]
                if stdlib::nullable(ty) == Some(Nullable::Option) =>
            {
                Ok(format!("v{index}"))
            }
            [
                ProjectionElem::Downcast(1),
                ProjectionElem::Field(0),
                ProjectionElem::Field(i @ 0..=1),
            ] if stdlib::nullable(ty) == Some(Nullable::Pair) => Ok(format!("v{index}[{i}]")),
            _ => Err(format!("unsupported place {p:?}")),
        }
    }

    fn operand(&self, value: &Operand) -> Result<String, String> {
        match value {
            Operand::Copy(p) | Operand::Move(p) => self.place(p),
            Operand::Const(Constant::Int {
                bits,
                ty: IntTy::Usize,
            }) if *bits > u128::from(u32::MAX) => {
                Err("usize literal outside the 32-bit web target".into())
            }
            Operand::Const(Constant::Int { bits, ty }) => Ok(integer(*bits, *ty)),
            Operand::Const(Constant::Bool(b)) => Ok(b.to_string()),
            Operand::Const(Constant::Char(c)) => Ok((*c as u32).to_string()),
            Operand::Const(Constant::Promoted { index, ty }) if stdlib::string(*ty) => {
                stdlib::literal(self.body, *index)
            }
            Operand::Const(Constant::Unit) => Ok("undefined".into()),
            _ => Err(format!("unsupported operand {value:?}")),
        }
    }

    fn expression(&self, rhs: &Rvalue, ty: Ty) -> Result<String, String> {
        use BinOp::*;
        let body = self.body;
        let operand = |x: &Operand| self.operand(x);
        let value = match rhs {
            Rvalue::Use(x) => return operand(x),
            Rvalue::Len { place, .. }
                if matches!(body.place_ty(place, self.sigs).kind(), TyKind::Slice(_)) =>
            {
                return Ok(format!("{}.length", self.place(place)?));
            }
            Rvalue::Cast(x, _)
                if ty == Ty::CHAR && body.operand_ty(x, self.sigs).as_int() == Some(IntTy::U8) =>
            {
                return operand(x);
            }
            Rvalue::Cast(x, _) => {
                let value = operand(x)?;
                match (wide(body.operand_ty(x, self.sigs)), wide(ty)) {
                    (true, false) => format!("Number(BigInt.asUintN(32,{value}))"),
                    (false, true) => format!("BigInt({value})"),
                    _ => value,
                }
            }
            Rvalue::Ref {
                raw: false,
                mutability,
                place: p,
                ..
            } => {
                let target = self.place(p)?;
                // Records have stable object identity. Mutable references to other
                // places need a write-through setter, including borrows of fields.
                if *mutability == Mutability::Not
                    || self.record(body.place_ty(p, self.sigs)).is_some()
                {
                    return Ok(target);
                }
                return Ok(format!(
                    "({{get value(){{return {target}}},set value(x){{{target}=x}}}})"
                ));
            }
            Rvalue::Aggregate(AggregateKind::Struct(id), args) if self.record(ty).is_some() => {
                let fields = &self.hir.items.structs[*id].fields;
                if args.len() != fields.len() {
                    return Err("incomplete record".into());
                }
                let mut value = String::from("({");
                for (f, arg) in fields.iter().zip(args) {
                    write!(value, "[{:?}]:{},", f.name.as_str(), operand(arg)?).unwrap();
                }
                value.push_str("})");
                return Ok(value);
            }
            Rvalue::Aggregate(AggregateKind::Variant(_, variant), args)
                if stdlib::nullable(ty) == Some(Nullable::Option) =>
            {
                return match (variant, args.as_slice()) {
                    (0, []) => Ok("null".into()),
                    (1, [value]) => operand(value),
                    _ => Err("unsupported Option payload".into()),
                };
            }
            Rvalue::Discriminant(p) if p.projection.is_empty() => {
                let op = match stdlib::nullable(body.locals[p.local].ty) {
                    Some(Nullable::Parsed) => "===",
                    Some(Nullable::Option | Nullable::Pair) => "!==",
                    _ => return Err("unsupported discriminant".into()),
                };
                return Ok(format!("+({}{op}null)", self.place(p)?));
            }
            Rvalue::UnaryOp(op, x) => {
                let op = match op {
                    UnOp::Neg => "-",
                    UnOp::Not if ty == Ty::BOOL => "!",
                    UnOp::Not => "~",
                };
                format!("{op}{}", operand(x)?)
            }
            Rvalue::BinaryOp(op, a, b) => {
                let rhs_ty = body.operand_ty(b, self.sigs);
                let (a, mut b) = (operand(a)?, operand(b)?);
                if matches!(op, Shl | Shr) {
                    if wide(ty) {
                        let mask = ty.as_int().unwrap().bits() - 1;
                        b = format!("(BigInt({b})&{mask}n)");
                    } else if wide(rhs_ty) {
                        b = format!("Number({b}&31n)");
                    }
                    match ty.as_int() {
                        Some(IntTy::U8 | IntTy::I8) => b = format!("({b}&7)"),
                        Some(IntTy::U16 | IntTy::I16) => b = format!("({b}&15)"),
                        _ => {}
                    }
                }
                let op = match op {
                    Add => "+",
                    Sub => "-",
                    Mul if wide(ty) => "*",
                    Mul => return convert(format!("Math.imul({a},{b})"), ty),
                    Shl => "<<",
                    Shr if matches!(ty.as_int(), Some(IntTy::U32 | IntTy::Usize)) => ">>>",
                    Shr => ">>",
                    BitAnd => "&",
                    BitOr => "|",
                    BitXor => "^",
                    Eq => "===",
                    Ne => "!==",
                    Lt => "<",
                    Le => "<=",
                    Gt => ">",
                    Ge => ">=",
                    // Flux emits Assert terminators before potentially trapping operations.
                    Div => "/",
                    Rem => "%",
                };
                format!("{a}{op}{b}")
            }
            _ => return Err(format!("unsupported expression {rhs:?}")),
        };
        convert(value, ty)
    }

    fn supported(&self, ty: Ty) -> bool {
        stdlib::owned(ty)
            || self.record(ty).is_some()
            || stdlib::string(ty)
            || stdlib::slice(ty)
            || stdlib::nullable(ty) == Some(Nullable::Option)
    }

    fn locals(&self, js: &mut String) -> Result<(), String> {
        let body = self.body;
        for (id, local) in body.locals.iter() {
            let i = id.index();
            let param = (1..=body.param_count).contains(&i);
            let ty = local.ty;
            if ty == Ty::UNIT {
                // Even a unit local may be passed to another function.
                if param {
                    writeln!(js, "v{i}=undefined;").unwrap();
                } else if i != 0 {
                    writeln!(js, "let v{i};").unwrap();
                }
                continue;
            }
            let temporary = i != 0 && !param;
            let valid = self.supported(ty)
                || (temporary
                    && (ty == Ty::NEVER
                        || stdlib::nullable(ty).is_some()
                        || stdlib::iterator(ty)
                        || matches!(ty.kind(),TyKind::Ref(Mutability::Mut,t) if stdlib::iterator(t))
                        || matches!(ty.kind(), TyKind::Int(IntTy::Isize))))
                || (i != 0 && matches!(ty.kind(),TyKind::Ref(_,inner) if self.supported(inner)));
            if !valid {
                return Err(format!("unsupported type {ty} for local {i}"));
            }
            if !param {
                writeln!(js, "let v{i};").unwrap();
            } else if scalar(ty) {
                writeln!(js, "v{i}={};", convert(format!("v{i}"), ty)?).unwrap();
            }
        }
        Ok(())
    }

    pub fn function(
        &self,
        js: &mut String,
        name: &str,
        helpers: &mut stdlib::Helpers,
    ) -> Result<(), String> {
        let Self { body, hir, sigs } = *self;
        let params = body
            .params()
            .map(|p| format!("v{}", p.index()))
            .collect::<Vec<_>>();
        writeln!(js, "function {name}({}) {{", params.join(",")).unwrap();
        self.locals(js)?;
        // Keep straight-line callbacks small. For branching functions a
        // program counter preserves MIR control flow, including back edges.
        let dispatch = body
            .blocks
            .iter()
            .any(|(id, block)| match &block.terminator.kind {
                TerminatorKind::Goto(target)
                | TerminatorKind::Drop { target, .. }
                | TerminatorKind::Assert { target, .. }
                | TerminatorKind::Call {
                    target: Some(target),
                    ..
                } => target.index() != id.index() + 1,
                TerminatorKind::Return | TerminatorKind::Unreachable => false,
                _ => true,
            });
        if dispatch {
            js.push_str("let pc=0; for (;;) switch(pc) {\n");
        }
        for (block, data) in body.blocks.iter() {
            if dispatch {
                writeln!(js, "case {}:", block.index()).unwrap();
            }
            for statement in &data.statements {
                match &statement.kind {
                    StatementKind::Assign(dest, rhs) => {
                        let ty = body.place_ty(dest, sigs);
                        let value = self.expression(rhs, ty)?;
                        if self.record(ty).is_some()
                            && matches!(&*dest.projection, [ProjectionElem::Deref])
                        {
                            writeln!(js, "Object.assign({},{value});", self.place(dest)?).unwrap();
                        } else if ty != Ty::UNIT {
                            writeln!(js, "{}={value};", self.place(dest)?).unwrap();
                        }
                    }
                    StatementKind::StorageDead(_) | StatementKind::PlaceMention(_) => {}
                }
            }
            match &data.terminator.kind {
                TerminatorKind::Return if body.locals[Body::RETURN].ty == Ty::UNIT => {
                    js.push_str("return;\n")
                }
                TerminatorKind::Return => js.push_str("return v0;\n"),
                TerminatorKind::Unreachable => js.push_str("throw new Error('unreachable');\n"),
                TerminatorKind::Assert {
                    cond,
                    expected,
                    msg,
                    target,
                } => {
                    writeln!(
                        js,
                        "if({}!=={expected}) throw new RangeError({:?});",
                        self.operand(cond)?,
                        msg.lang_fn()
                    )
                    .unwrap();
                    if dispatch {
                        writeln!(js, "pc={};continue;", target.index()).unwrap();
                    }
                }
                // Admitted types have no observable destructor.
                TerminatorKind::Goto(target) | TerminatorKind::Drop { target, .. } => {
                    if dispatch {
                        writeln!(js, "pc={};continue;", target.index()).unwrap()
                    }
                }
                TerminatorKind::Call {
                    func,
                    args,
                    dest,
                    target: Some(target),
                    generic_args,
                } => {
                    let ty = body.place_ty(dest, sigs);
                    if ty != Ty::UNIT {
                        write!(js, "{}=", self.place(dest)?).unwrap();
                    }
                    let args = args
                        .iter()
                        .map(|arg| self.operand(arg))
                        .collect::<Result<Vec<_>, _>>()?;
                    let call = if hir.is_program(*func) {
                        format!("f{}({})", func.index(), args.join(","))
                    } else {
                        let path = hir.items.function_path(&hir.items.functions[*func]);
                        helpers.call(&path, generic_args, &args, ty)?
                    };
                    writeln!(js, "{call};").unwrap();
                    if dispatch {
                        writeln!(js, "pc={};continue;", target.index()).unwrap();
                    }
                }
                TerminatorKind::SwitchInt {
                    discr,
                    targets,
                    otherwise,
                    ..
                } => {
                    let ty = body.operand_ty(discr, sigs);
                    let discr = self.operand(discr)?;
                    let value = if ty == Ty::BOOL {
                        format!("+{discr}")
                    } else {
                        discr
                    };
                    write!(js, "switch({value}){{").unwrap();
                    for (bits, target) in targets {
                        let literal = integer(*bits, ty.as_int().unwrap_or(IntTy::U32));
                        write!(js, "case {literal}:pc={};continue;", target.index()).unwrap();
                    }
                    writeln!(js, "default:pc={};continue;}}", otherwise.index()).unwrap();
                }
                term => return Err(format!("unsupported terminator {term:?}")),
            }
        }
        if dispatch {
            js.push_str("}\n");
        }
        js.push_str("}\n");
        Ok(())
    }
}
