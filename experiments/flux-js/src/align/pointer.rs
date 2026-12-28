//! Read-only slice cursors. A raw pointer here has separate JavaScript
//! locals for the slice, its length at acquisition, and the element index.
use crate::types::{Program, Res};
use flux_hir::{Expr, FunctionId, UnaryOp};
use flux_mir::{
    Body, Local, Operand, Place, ProjectionElem, Rvalue, StatementKind, TerminatorKind,
};
use flux_ty::{IntTy, Mutability, Ty, TyKind};
use std::collections::HashMap;

pub(crate) const UNSUPPORTED: &str = "unsupported raw pointer operation";

fn builtin(p: &Program, function: FunctionId, module: &str, path: &str) -> bool {
    let data = &p.hir.items.functions[function];
    !p.hir.is_program(function)
        && p.hir.items.module_path(data.loc.module) == module
        && p.hir.items.function_path(data) == path
}

fn const_add(p: &Program, function: FunctionId) -> bool {
    builtin(p, function, "core::ptr", "const_ptr::add")
}

/// Check resolved operations once per source body, before specialization.
/// A safe user method can have the same name as a slice operation.
pub(crate) fn check_unsafe(p: &Program, typed: &flux_ty::TypedFile) -> Res<()> {
    for (owner, inferred) in typed.bodies.iter() {
        if !p.hir.is_program(owner) {
            continue;
        }
        let Some((body, _)) = p.hir.body(owner) else {
            continue;
        };
        for (_, expr) in body.exprs.iter() {
            let Expr::Block {
                tail: Some(tail),
                is_unsafe: true,
                ..
            } = expr
            else {
                continue;
            };
            let allowed = match &body.exprs[*tail] {
                Expr::Unary {
                    op: UnaryOp::Deref,
                    operand,
                } => inferred
                    .expr_types
                    .get(*operand)
                    .is_some_and(|ty| matches!(ty.kind(), TyKind::RawPtr(Mutability::Not, _))),
                Expr::MethodCall { method, .. } => {
                    inferred
                        .calls
                        .get(*tail)
                        .is_some_and(|target| match method.as_str() {
                            "add" => const_add(p, target.function),
                            "align_to" => {
                                builtin(p, target.function, "core::slice", "slice::align_to")
                            }
                            "get_unchecked" => {
                                builtin(p, target.function, "core::slice", "slice::get_unchecked")
                            }
                            _ => false,
                        })
                }
                _ => false,
            };
            if !allowed {
                return Err(format!(
                    "unsupported unsafe operation in {}",
                    p.hir.items.functions[owner].name
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn element(ty: Ty) -> Option<Ty> {
    match ty.kind() {
        TyKind::RawPtr(Mutability::Not, inner)
            if matches!(
                inner.kind(),
                TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Char
            ) =>
        {
            Some(inner)
        }
        _ => None,
    }
}

fn shared(ty: Ty) -> Option<Ty> {
    match ty.kind() {
        TyKind::Ref(Mutability::Not, inner) => Some(inner),
        _ => None,
    }
}

pub(crate) fn width(ty: Ty) -> u32 {
    match ty.kind() {
        TyKind::Int(int) => crate::types::width(int) / 8,
        TyKind::Float(float) => float.bits() / 8,
        TyKind::Char => 4,
        TyKind::Bool => 1,
        _ => unreachable!("slice pointer element checked"),
    }
}

enum Source {
    SharedAlias(Local),
    Other,
}

/// A shared slice argument is borrowed for the duration of the call. Follow
/// local aliases and shared reborrows back to that argument so the cursor
/// cannot survive a mutation or move of its backing storage.
#[derive(Default)]
pub(crate) struct Sources {
    defs: HashMap<Local, Source>,
}

impl Sources {
    pub(crate) fn new(p: &Program, body: &Body) -> Self {
        let mut defs = HashMap::new();
        if !body
            .locals
            .iter()
            .any(|(_, decl)| matches!(decl.ty.kind(), TyKind::RawPtr(..)))
        {
            return Self { defs };
        }
        let mut record = |dest: &Place, source| {
            if dest.projection.is_empty()
                && shared(p.normalize(body.locals[dest.local].ty)).is_some()
            {
                defs.entry(dest.local)
                    .and_modify(|old| *old = Source::Other)
                    .or_insert(source);
            }
        };
        for (_, block) in body.blocks.iter() {
            for stmt in &block.statements {
                if let StatementKind::Assign(dest, rhs) = &stmt.kind {
                    if let Rvalue::Ref {
                        mutability: Mutability::Mut,
                        place,
                        ..
                    } = rhs
                    {
                        record(place, Source::Other);
                    }
                    let from = match rhs {
                        Rvalue::Use(Operand::Copy(place) | Operand::Move(place))
                        | Rvalue::Unsize(Operand::Copy(place) | Operand::Move(place), _)
                            if place.projection.is_empty() =>
                        {
                            Some(place.local)
                        }
                        Rvalue::Ref {
                            raw: false,
                            mutability: Mutability::Not,
                            place,
                            ..
                        } if matches!(&*place.projection, [ProjectionElem::Deref]) => {
                            Some(place.local)
                        }
                        _ => None,
                    };
                    record(dest, from.map_or(Source::Other, Source::SharedAlias));
                }
            }
            match &block.terminator.kind {
                TerminatorKind::Call {
                    func,
                    args,
                    dest,
                    generic_args,
                    ..
                } => {
                    let source = match args.as_slice() {
                        [Operand::Copy(place) | Operand::Move(place), ..]
                            if place.projection.is_empty()
                                && (builtin(p, *func, "core::str", "str::as_bytes")
                                    || (builtin(p, *func, "core::ops::index", "Index::index")
                                        && !p.hir.is_program(
                                            p.resolve(*func, generic_args).function,
                                        ))) =>
                        {
                            Source::SharedAlias(place.local)
                        }
                        _ => Source::Other,
                    };
                    record(dest, source);
                }
                TerminatorKind::CallIndirect { dest, .. } => record(dest, Source::Other),
                _ => {}
            }
        }
        Self { defs }
    }

    fn stable(&self, p: &Program, body: &Body, operand: &Operand) -> bool {
        let (Operand::Copy(place) | Operand::Move(place)) = operand else {
            return false;
        };
        if !place.projection.is_empty() {
            return false;
        }
        let mut local = place.local;
        for _ in 0..=self.defs.len() {
            let Some(inner) = shared(p.normalize(body.locals[local].ty)) else {
                return false;
            };
            match self.defs.get(&local) {
                Some(Source::SharedAlias(from)) if !body.is_param(local) => local = *from,
                None if body.is_param(local) => {
                    return matches!(
                        inner.kind(),
                        TyKind::Array(..) | TyKind::Slice(_) | TyKind::Str
                    );
                }
                _ => return false,
            }
        }
        false
    }

    pub(crate) fn is_base(
        &self,
        p: &Program,
        body: &Body,
        function: FunctionId,
        slice: &Operand,
        item: Ty,
    ) -> bool {
        let ty = p.normalize(body.operand_ty(slice, p.sigs));
        shared(ty).is_some_and(|inner| inner.kind() == TyKind::Slice(item))
            && builtin(p, function, "core::slice", "slice::as_ptr")
            && self.stable(p, body, slice)
    }
}

pub(crate) fn is_add(p: &Program, function: FunctionId, offset: Ty) -> bool {
    offset == Ty::int(IntTy::Usize) && const_add(p, function)
}

#[cfg(test)]
mod tests {
    use crate::{compile, tests::assert_module};

    #[test]
    fn slice_pointer_reads_and_scans() {
        let js = compile(
            r#"
            fn read<T:Copy>(s:&[T], i:usize)->T { unsafe { *s.as_ptr().add(i) } }
            pub fn wide(s:&[i64], i:usize)->i64 { read(s, i) }
            pub fn array(s:&[u16; 2], i:usize)->u16 { unsafe { *s.as_ptr().add(i) } }
            pub fn from_subslice(s:&[u8], a:usize, b:usize, i:usize)->u8 {
                read(&s[a..b], i)
            }
            pub fn char_at(s:&[char], i:usize)->char { read(s, i) }
            pub fn byte(s:&str, i:usize)->u8 { unsafe { *s.as_bytes().as_ptr().add(i) } }
            pub fn scan(s:&[u16], needle:u16)->usize {
                let view = &*s;
                let mut cursor = view.as_ptr();
                let mut i = 0;
                while i < view.len() {
                    if unsafe { *cursor } == needle { return i; }
                    cursor = unsafe { cursor.add(1) };
                    i += 1;
                }
                i
            }
            pub fn chained(s:&[u8], a:usize, b:usize)->u8 {
                let p = s.as_ptr();
                let alias = p;
                unsafe { *(alias.add(a).add(b)) }
            }
            pub fn end(s:&[u8], n:usize) {
                let _end = unsafe { s.as_ptr().add(n) };
            }
            pub fn from_view(s:&[u8], a:usize, b:usize, i:usize)->u8 {
                let view = &s[a..b];
                unsafe { *view.as_ptr().add(i) }
            }
            pub fn direct(s:&[u8])->u8 { unsafe { *s.as_ptr() } }
            pub fn select(a:&[u8], b:&[u8], choose_a:bool, i:usize)->u8 {
                let p = if choose_a { a.as_ptr() } else { b.as_ptr() };
                unsafe { *p.add(i) }
            }
        "#,
        )
        .unwrap();
        assert!(js.contains("return v[i]"));
        assert!(js.contains("sliceOffset("));
        assert_module(
            &js,
            r#"
            assert.equal(m.wide([4n,-7n],1),-7n);
            assert.equal(m.array(new Uint16Array([900,42]),0),900);
            assert.equal(m.char_at([0x1f642],0),0x1f642);
            assert.equal(m.byte("é",1),0xa9);
            assert.equal(m.scan(new Uint16Array([6,7,999]),999),2);
            assert.equal(m.scan([1,2,3],7),3);
            assert.equal(m.scan([],7),0);
            assert.equal(m.chained([3,5,7,9],1,2),9);
            assert.equal(m.direct([37]),37);
            assert.equal(m.select([37],[26,13],false,1),13);
            assert.throws(()=>m.select([37],[26,13],true,1),/bounds/);
            assert.equal(m.end([1,2],2),undefined);
            assert.equal(m.end([],0),undefined);
            assert.equal(m.from_subslice([3,5,7,9],1,3,1),7);
            const view = new Uint8Array([3,5,7,9]).subarray(1);
            assert.equal(m.from_view(view,1,2,0),7);
            assert.throws(()=>m.from_view(view,1,2,1),/bounds/);
            assert.throws(()=>m.direct([]),/bounds/);
            assert.throws(()=>m.chained([3,5],1,1),/bounds/);
            assert.throws(()=>m.chained([3,5],3,0),/pointer add.*bounds/);
            assert.throws(()=>m.end([1,2],3),/pointer add.*bounds/);
            assert.throws(()=>m.end([1,2],0xffffffff),/pointer add.*bounds/);
            assert.throws(()=>m.wide({length:0xffffffff},0x10000000),/pointer add.*bounds/);
        "#,
        );
    }

    #[test]
    fn slice_pointer_evaluation_stays_in_source_order() {
        let js = compile(
            r#"
            pub fn read(s:&[u8], start:usize, end:usize, step:fn()->usize, next:fn()->usize)->u8 {
                unsafe { *(&s[start..end]).as_ptr().add(step()).add(next()) }
            }
            pub fn after(s:&[u8], step:fn()->usize)->u8 {
                unsafe { *s.as_ptr().add(step()) }
            }
        "#,
        )
        .unwrap();
        assert_module(
            &js,
            r#"
            const seen = [];
            const s = {
                length: 4,
                slice(a,b) {
                    seen.push('base');
                    return new Proxy([2,4,6,8].slice(a,b), {
                        get(target,key) {
                            if (key !== 'length') seen.push('read:' + key);
                            return target[key];
                        }
                    });
                }
            };
            const step = () => (seen.push('step'), 1);
            const next = () => (seen.push('next'), 1);
            assert.equal(m.read(s,1,4,step,next),8);
            assert.deepEqual(seen.splice(0),['base','step','next','read:2']);
            assert.throws(()=>m.read(s,1,3,()=>3,next),/pointer add.*bounds/);
            assert.deepEqual(seen.splice(0),['base']);
            assert.throws(()=>m.read(s,3,8,step,next),/bounds/);
            assert.deepEqual(seen,[]);
            const grown = [];
            assert.throws(()=>m.after(grown,()=>{grown.push(3);return 0}),/bounds/);
            assert.throws(()=>m.after([1,2],()=>-1),/pointer add.*bounds/);
            assert.throws(()=>m.after([1,2],()=>0.5),/pointer add.*bounds/);
        "#,
        );
    }

    #[test]
    fn slice_pointers_fail_closed() {
        for code in [
            "pub fn f(s:&[u8]) { let p=s.as_ptr(); let _x=p as usize; }",
            "pub fn f(s:&[u8]) { let p=s.as_ptr(); let _x=p as _; let _ = unsafe { *_x }; }",
            "pub fn f(s:&[u8]) { let p=s.as_ptr(); let _x=Some(p); }",
            "pub fn f(s:&[u8]) -> bool { let p=s.as_ptr(); p==p }",
            "pub fn f(s:&[u8]) -> u8 { let p=s.as_ptr().wrapping_add(1); unsafe { *p } }",
            "pub fn f(s:&[u8]) -> u8 { let p=s.as_ptr(); let g=|| unsafe { *p }; g() }",
            "pub fn f(s:&[u8]) -> u8 { let p=s.as_ptr(); unsafe { *p.sub(0) } }",
            "pub fn f(s:&[u8], i:i32) -> u8 { unsafe { *s.as_ptr().add(i) } }",
            "pub fn f(s:&[u8]) -> u8 { let p=s.as_ptr(); unsafe { let x=0; *p.add(x) } }",
            "pub fn f(s:&[u8]) -> u8 { let p=s.as_ptr(); unsafe { *p = 1 }; 1 }",
            "pub fn f(s:&[u8]) -> &u8 { let p=s.as_ptr(); unsafe { &*p } }",
            "pub fn f(s:&[()]) { let p=s.as_ptr(); unsafe { *p } }",
            "pub fn f(s:&[(u8,u8)]) -> (u8,u8) { unsafe { *s.as_ptr() } }",
            "pub fn f(p:*const u8) -> u8 { unsafe { *p } }",
            "pub fn f(x:u8) -> u8 { let p = &raw const x; unsafe { *p } }",
            "pub fn f() -> u8 { let p = core::ptr::null::<u8>(); unsafe { *p } }",
            "pub fn f(s:&mut [u8]) -> u8 { unsafe { *s.as_mut_ptr() } }",
            "pub fn f(s:&mut [u8]) -> u8 { unsafe { *s.as_ptr() } }",
            "pub fn f(s:Vec<u8>) -> u8 { unsafe { *s.as_ptr() } }",
            "pub fn f() -> u8 { let a=[1u8]; let s:&[u8]=&a; unsafe { *s.as_ptr() } }",
            "pub fn f(s:&u8) -> u8 { unsafe { *s } }",
            "const X:u8 = unsafe { *&1 }; pub fn f()->u8 { X }",
            "pub fn f()->u8 { const { unsafe { *&1 } } }",
            "pub const fn f(s:&[u8])->u8 { unsafe { *s.as_ptr() } }",
            "pub fn f()->usize { [0; unsafe { *&3 }].len() }",
            "pub fn f(s:&[u8]) -> u8 { let p=s.as_ptr(); *p }",
            "struct S; impl S { fn get_unchecked(self,_i:usize)->u8 {1} } pub fn f()->u8 { unsafe { S.get_unchecked(0) } }",
            "struct S; impl S { fn add(self,_i:usize)->u8 {1} } pub fn f()->u8 { unsafe { S.add(0) } }",
            "struct S; impl S { fn as_ptr(&self)->&u8 {&1} } pub fn f()->u8 { unsafe { *S.as_ptr() } }",
            "fn replace<'a>(r:&mut &'a [u8], s:&'a [u8]) { *r=s; }
             pub fn f(s:&[u8], v:&mut [u8])->u8 { let mut r=s; replace(&mut r,v); unsafe { *r.as_ptr() } }",
        ] {
            assert!(compile(code).is_err(), "accepted {code}");
        }
    }
}
