//! Emit an ES module from Flux MIR. Mutable arguments use cells with a single `value` field.
use crate::text::{self, Nullable};
use std::fmt::Write;

use flux_mir::{
    AggregateKind, BinOp, Body, Constant, Operand, Place, ProjectionElem, Rvalue, StatementKind,
    TerminatorKind, UnOp,
};
use flux_ty::{IntTy, Mutability, Signatures, Ty, TyKind};

fn scalar(ty: Ty) -> bool {
    matches!(
        ty.kind(),
        TyKind::Bool | TyKind::Int(IntTy::I32 | IntTy::U32)
    )
}

// Round at each Rust operation, including unsigned shifts and casts.
fn convert(expr: String, ty: Ty) -> Result<String, String> {
    match ty.kind() {
        TyKind::Int(IntTy::I32) => Ok(format!("({expr})|0")),
        TyKind::Int(IntTy::U32) => Ok(format!("({expr})>>>0")),
        TyKind::Bool => Ok(format!("!!({expr})")),
        _ => Err(format!("unsupported conversion to {ty}")),
    }
}

fn place(body: &Body, p: &Place) -> Result<String, String> {
    let index = p.local.index();
    let ty = body.locals[p.local].ty;
    match &*p.projection {
        [] => Ok(format!("v{index}")),
        [ProjectionElem::Deref] if matches!(ty.kind(), TyKind::Ref(Mutability::Mut, _)) => {
            Ok(format!("v{index}.value"))
        }
        [ProjectionElem::Deref] if matches!(ty.kind(), TyKind::Ref(Mutability::Not, _)) => {
            Ok(format!("v{index}"))
        }
        [ProjectionElem::Downcast(0), ProjectionElem::Field(0)]
            if text::nullable(ty) == Some(Nullable::Number) =>
        {
            Ok(format!("v{index}"))
        }
        [ProjectionElem::Downcast(1), ProjectionElem::Field(0)]
            if text::nullable(ty) == Some(Nullable::Text) =>
        {
            Ok(format!("v{index}"))
        }
        [
            ProjectionElem::Downcast(1),
            ProjectionElem::Field(0),
            ProjectionElem::Field(i @ 0..=1),
        ] if text::nullable(ty) == Some(Nullable::Pair) => Ok(format!("v{index}[{i}]")),
        _ => Err(format!("unsupported place {p:?}")),
    }
}

fn operand(body: &Body, value: &Operand) -> Result<String, String> {
    match value {
        Operand::Copy(p) | Operand::Move(p) => place(body, p),
        Operand::Const(Constant::Int {
            bits,
            ty: IntTy::I32,
        }) => Ok(format!("({})", *bits as i32)),
        Operand::Const(Constant::Int {
            bits,
            ty: IntTy::U32,
        }) => Ok((*bits as u32).to_string()),
        Operand::Const(Constant::Bool(b)) => Ok(b.to_string()),
        Operand::Const(Constant::Char(c)) => Ok((*c as u32).to_string()),
        Operand::Const(Constant::Promoted { index, ty }) if text::string(*ty) => {
            text::literal(body, *index)
        }
        Operand::Const(Constant::Unit) => Ok("undefined".into()),
        _ => Err(format!("unsupported operand {value:?}")),
    }
}

fn expression(body: &Body, rhs: &Rvalue, ty: Ty) -> Result<String, String> {
    use BinOp::*;
    let operand = |x: &Operand| operand(body, x);
    let value = match rhs {
        Rvalue::Use(x) => return operand(x),
        Rvalue::Cast(x, _) => operand(x)?,
        Rvalue::Ref {
            raw: false,
            mutability: Mutability::Not,
            place: p,
            ..
        } if text::string(ty) || matches!(ty.kind(), TyKind::Ref(Mutability::Not, Ty::CHAR)) => {
            return place(body, p);
        }
        Rvalue::Aggregate(AggregateKind::Variant(_, variant), args)
            if text::nullable(ty) == Some(Nullable::Text) =>
        {
            return match (variant, args.as_slice()) {
                (0, []) => Ok("null".into()),
                (1, [value]) => operand(value),
                _ => Err("unsupported Option payload".into()),
            };
        }
        Rvalue::Discriminant(p) if p.projection.is_empty() => {
            let op = match text::nullable(body.locals[p.local].ty) {
                Some(Nullable::Number) => "===",
                Some(Nullable::Text | Nullable::Pair) => "!==",
                _ => return Err("unsupported discriminant".into()),
            };
            return Ok(format!("+({}{op}null)", place(body, p)?));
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
            let (a, b) = (operand(a)?, operand(b)?);
            let op = match op {
                Add => "+",
                Sub => "-",
                Mul => return convert(format!("Math.imul({a},{b})"), ty),
                Shl => "<<",
                Shr if ty.as_int() == Some(IntTy::U32) => ">>>",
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
                Div | Rem => {
                    return Err("division and remainder require Rust panic handling".into());
                }
            };
            format!("{a}{op}{b}")
        }
        _ => return Err(format!("unsupported expression {rhs:?}")),
    };
    convert(value, ty)
}

fn locals(js: &mut String, body: &Body) -> Result<(), String> {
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
        if param && matches!(ty.kind(), TyKind::Ref(Mutability::Mut, inner) if scalar(inner)) {
            continue;
        }
        if ty == Ty::CHAR
            || text::string(ty)
            || text::nullable(ty) == Some(Nullable::Text)
            || (!param
                && i != 0
                && (text::nullable(ty).is_some()
                    || matches!(
                        ty.kind(),
                        TyKind::Ref(Mutability::Not, Ty::CHAR) | TyKind::Int(IntTy::Isize)
                    )))
        {
            if !param {
                writeln!(js, "let v{i};").unwrap();
            }
            continue;
        }
        if !scalar(ty) {
            return Err(format!("unsupported type {ty} for local {i}"));
        }
        if param {
            writeln!(js, "v{i}={};", convert(format!("v{i}"), ty)?).unwrap();
        } else {
            writeln!(js, "let v{i};").unwrap();
        }
    }
    Ok(())
}

pub fn function(
    js: &mut String,
    name: &str,
    body: &Body,
    sigs: &Signatures,
    hir: &flux_hir::Hir,
    helpers: &mut text::Helpers,
) -> Result<(), String> {
    let params = body
        .params()
        .map(|p| format!("v{}", p.index()))
        .collect::<Vec<_>>();
    writeln!(js, "function {name}({}) {{", params.join(",")).unwrap();
    locals(js, body)?;
    // Keep straight-line callbacks small. For branching functions a
    // program counter preserves MIR control flow, including back edges.
    let dispatch = body.blocks.len() > 1
        || body.blocks.iter().any(|(_, block)| {
            !matches!(
                block.terminator.kind,
                TerminatorKind::Return | TerminatorKind::Unreachable
            )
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
                    let value = expression(body, rhs, ty)?;
                    if ty != Ty::UNIT {
                        writeln!(js, "{}={value};", place(body, dest)?).unwrap();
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
            TerminatorKind::Goto(target) => {
                writeln!(js, "pc={};continue;", target.index()).unwrap()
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
                    write!(js, "{}=", place(body, dest)?).unwrap();
                }
                let args = args
                    .iter()
                    .map(|arg| operand(body, arg))
                    .collect::<Result<Vec<_>, _>>()?;
                let call = if hir.is_program(*func) {
                    format!("f{}({})", func.index(), args.join(","))
                } else {
                    let path = hir.items.function_path(&hir.items.functions[*func]);
                    helpers.call(&path, generic_args, &args, ty)?
                };
                writeln!(js, "{call};pc={};continue;", target.index()).unwrap();
            }
            TerminatorKind::SwitchInt {
                discr,
                targets,
                otherwise,
                ..
            } => {
                write!(js, "switch({}>>>0){{", operand(body, discr)?).unwrap();
                for (bits, target) in targets {
                    write!(js, "case {}:pc={};continue;", *bits as u32, target.index()).unwrap();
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
