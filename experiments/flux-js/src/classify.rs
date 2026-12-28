//! Recognize byte reductions in specialized MIR. A word reduction is useful
//! only if it covers the same bytes and uses the same predicate as the scalar
//! paths. Unknown control flow or arithmetic leaves the original body intact.
use crate::{stdlib, types::Program};
use flux_mir::{
    AggregateKind, BasicBlock, BinOp, Body, Constant, Local, Operand, Place, ProjectionElem as P,
    Rvalue, StatementKind, TerminatorKind as T, UnOp,
};
use flux_ty::{Instance, IntTy, Mutability, Ty, TyKind};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Class {
    mask: u8,
    byte: u8,
    invert: bool,
}

impl Class {
    fn inverse(self) -> Self {
        Self {
            invert: !self.invert,
            ..self
        }
    }
}

// Disjoint intervals of the input. Exact groups and their remainder must
// have the same width. A bounded batch includes its own short last group.
const HEAD: u8 = 1;
const GROUPS: u8 = 2;
const REST: u8 = 4;
const END: u8 = 8;
const WORDS: u8 = GROUPS | REST;
const ALL: u8 = HEAD | WORDS | END;
// A sum over the current batch cannot be interchanged with a sum
// computed once over the entire middle slice before the loop.
const BATCH: u8 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Region {
    Bytes(u8),
    Groups(u32),
    Remainder,
    Batches,
    Batch,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Inc {
    Test(Class),
    Packed(Class),
    Group(Class),
    Batch(Class),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum V {
    Unit,
    N(u32),
    Text,
    Input,
    Len,
    Short,
    Limit,
    Prefix,
    Aligned,
    Seq(Region),
    Iter(Region),
    Cursor(Region),
    Closure(Instance),
    Arg,
    Group(u32),
    Byte(u8),
    Test(Class),
    GroupSum(Class, u64),
    Filter(Class, u8),
    Map(Class, u8),
    Word(u32, u8),
    Xor(u32, Class),
    Low(u32, Class),
    Added(u32, Class),
    Or(u32, Class),
    Not(u32, Class),
    High(u32, Class),
    // Each bit identifies a distinct word in the current unrolled group.
    Flags(Class, u64),
    Packed(Class, u8),
    Product(Class, u64, u8),
    Count(Class, u8),
    Carry(Local),
    Update(Local, Inc),
}
use V::*;

const ONES: u32 = 0x01010101;
const LOW: u32 = ONES * 127;
const HIGH: u32 = ONES * 128;

fn splat(n: u32) -> Option<u8> {
    (n == ONES * (n & 255)).then_some(n as u8)
}

fn add(a: V, b: V) -> Option<V> {
    Some(match (a, b) {
        (N(0), v) | (v, N(0)) => v,
        (N(x), N(y)) => N(x.wrapping_add(y)),
        (Low(i, c), N(LOW)) => Added(i, c),
        (Flags(c, x), Flags(d, y)) if c == d && x & y == 0 => Flags(c, x | y),
        (Count(c, x), Count(d, y)) if c == d && x & y == 0 => Count(c, x | y),
        (Carry(l), Count(c, BATCH)) => Update(l, Inc::Batch(c)),
        (Carry(l), GroupSum(c, bits)) if bits != 0 => Update(l, Inc::Group(c)),
        (Carry(l), Test(c)) => Update(l, Inc::Test(c)),
        (Carry(l), Flags(c, 1)) => Update(l, Inc::Packed(c)),
        _ => return None,
    })
}

// Byte equality in parallel. Clearing every high bit before adding 0x7f
// prevents carries into adjacent lanes. The original XOR supplies bit 7.
fn binary(op: BinOp, a: V, b: V) -> Option<V> {
    use BinOp as B;
    Some(match (op, a, b) {
        (B::Add, a, b) => return add(a, b),
        (B::Sub, N(x), N(y)) => N(x.wrapping_sub(y)),
        (B::Mul, N(x), N(y)) => N(x.wrapping_mul(y)),
        (B::Lt, N(i), N(n)) => N((i < n) as u32),
        (B::Lt, Len, N(4)) | (B::Le, Len, N(3)) => Short,
        (B::Sub, Len, N(3)) => Limit,
        (B::Sub, Len, Count(c, ALL)) => Count(c.inverse(), ALL),
        (B::BitAnd, Byte(m), N(mask)) => Byte(m & u8::try_from(mask).ok()?),
        (B::Eq | B::Ne, Byte(mask), N(n)) => Test(Class {
            mask,
            byte: u8::try_from(n).ok()?,
            invert: op == B::Ne,
        }),
        (B::BitAnd, Word(i, m), N(n)) => Word(i, m & splat(n)?),
        (B::BitXor, Word(i, mask), N(n)) => Xor(
            i,
            Class {
                mask,
                byte: splat(n)?,
                invert: false,
            },
        ),
        (B::BitAnd, Xor(i, c), N(LOW)) => Low(i, c),
        (B::BitOr, Added(i, c), Xor(j, d)) if i == j && c == d => Or(i, c),
        (B::BitAnd, Not(i, c), N(HIGH)) => High(i, c),
        (B::Shr, High(i, c), N(7)) => Flags(c, 1u64.checked_shl(i)?),
        // Multiplication by 0x01010101 sums the lanes into the high
        // byte. Never accept more than 63 four-byte words per batch.
        (B::Mul, Flags(c, words), N(ONES)) => Product(c, words, 0),
        (B::Mul, Packed(c, part), N(ONES)) => Product(c, 0, part),
        (B::Shr, Product(c, 0, part), N(24)) => Count(c, part),
        (B::Shr, Product(c, bits, 0), N(24)) => GroupSum(c, bits),
        _ => return None,
    })
}

#[derive(Default)]
struct Proof {
    width: Option<u32>,
    aligned: bool,
    whole: bool,
    cut: bool,
    guard: bool,
    short: Option<V>,
    // Limit recursion and analysis work on unrecognized functions.
    fuel: usize,
}

type Locals = HashMap<Local, V>;
fn read(locals: &Locals, place: &Place) -> Option<V> {
    let mut v = *locals.get(&place.local)?;
    for p in &*place.projection {
        v = match (v, *p) {
            (v, P::Deref) => v,
            (Aligned, P::Field(0)) => Seq(Region::Bytes(HEAD)),
            (Aligned, P::Field(1)) => Seq(Region::Bytes(WORDS)),
            (Aligned, P::Field(2)) => Seq(Region::Bytes(END)),
            (Arg, P::Field(0)) => Byte(255),
            (v, P::Downcast(1))
                if matches!(v, Byte(_) | Word(..) | Group(_) | Seq(Region::Batch)) =>
            {
                v
            }
            (v, P::Field(0)) if matches!(v, Byte(_) | Word(..) | Group(_) | Seq(Region::Batch)) => {
                v
            }
            (Group(n), P::Index(index)) => {
                let N(i) = *locals.get(&index)? else {
                    return None;
                };
                if i >= n {
                    return None;
                }
                Word(i, 255)
            }
            _ => return None,
        }
    }
    Some(v)
}

fn operand(p: &Program, locals: &Locals, op: &Operand) -> Option<V> {
    Some(match op {
        Operand::Copy(place) | Operand::Move(place) => return read(locals, place),
        Operand::Const(Constant::Int { bits, .. }) => N(u32::try_from(*bits).ok()?),
        Operand::Const(Constant::Item { id, args, ty }) => {
            N(p.item_constant(*id, args, *ty).ok()?.parse().ok()?)
        }
        Operand::Const(Constant::Unit) => Unit,
        _ => return None,
    })
}

fn value(p: &Program, l: &Locals, r: &Rvalue, ty: Ty) -> Option<V> {
    let get = |x| operand(p, l, x);
    match r {
        Rvalue::Use(x) => get(x),
        Rvalue::Ref {
            place, raw: false, ..
        } => read(l, place),
        Rvalue::Len { place, .. } => match read(l, place)? {
            Group(n) => Some(N(n)),
            _ => None,
        },
        Rvalue::Cast(x, _) if ty == Ty::int(IntTy::Usize) => match get(x)? {
            v @ (Test(_) | N(_)) => Some(v),
            _ => None,
        },
        Rvalue::Aggregate(AggregateKind::Closure, values) if values.is_empty() => {
            Some(Closure(p.closure_instance(ty).ok()?))
        }
        Rvalue::Aggregate(AggregateKind::Struct(_), values)
            if p.tag(ty) == Some("RangeTo") && values.len() == 1 && get(&values[0])? == Limit =>
        {
            Some(Limit)
        }
        Rvalue::UnaryOp(UnOp::Not, x) => match get(x)? {
            N(n) if ty == Ty::int(IntTy::Usize) || ty == Ty::int(IntTy::U32) => Some(N(!n)),
            Or(i, c) => Some(Not(i, c)),
            _ => None,
        },
        Rvalue::BinaryOp(op, x, y)
            if matches!(ty.as_int(), Some(IntTy::Usize | IntTy::U32))
                || ty == Ty::BOOL
                || (*op == BinOp::BitAnd && ty == Ty::int(IntTy::U8)) =>
        {
            binary(*op, get(x)?, get(y)?)
        }
        _ => None,
    }
}

impl Proof {
    fn call(&mut self, p: &Program, f: Instance, a: &[V], depth: usize) -> Option<V> {
        if depth > 12 {
            return None;
        }
        if p.hir.is_program(f.function) || matches!(a, [Unit, Arg]) {
            let b = p.body(f).ok()?;
            if b.param_count != a.len() {
                return None;
            }
            let mut l = b.params().zip(a.iter().copied()).collect();
            let had_guard = self.guard;
            let result = self.run(p, &b, &mut l, Body::entry(), None, depth + 1)?;
            // Check both returns in the guarded callee, before a caller
            // can transform the result (for example, by subtracting it).
            if !had_guard && let Some(short) = self.short.take() {
                if self.cut {
                    if short != N(0) || !matches!(result, Count(_, ALL)) {
                        return None;
                    }
                } else if short != result {
                    return None;
                }
            }
            return Some(result);
        }
        Some(match (stdlib::path(p, f.function).as_str(), a) {
            ("str::as_bytes", [Text]) => Input,
            ("slice::len", [Input]) => Len,
            ("Index::index", [Input, Limit]) if self.short == Some(N(0)) => Prefix,
            ("slice::align_to", [v @ (Input | Prefix)])
                if p.align
                    && matches!(f.args,[x,y] if x.as_int()==Some(IntTy::U8) && matches!(y.as_int(),Some(IntTy::Usize|IntTy::U32))) =>
            {
                if self.aligned {
                    return None;
                }
                self.aligned = true;
                self.cut = *v == Prefix;
                if self.whole && self.cut {
                    return None;
                }
                Aligned
            }
            ("slice::iter", [Input]) if !self.cut => {
                self.whole = true;
                Iter(Region::Bytes(ALL))
            }
            ("IntoIterator::into_iter", [Input]) if !self.cut => {
                self.whole = true;
                Cursor(Region::Bytes(ALL))
            }
            ("slice::iter", [Seq(r)]) => Iter(*r),
            ("IntoIterator::into_iter", [Seq(r) | Iter(r)]) => Cursor(*r),
            ("slice::chunks_exact", [Seq(Region::Bytes(WORDS)), N(n @ 1..=63)]) => {
                if self.width.replace(*n).is_some_and(|w| w != *n) {
                    return None;
                }
                Iter(Region::Groups(*n))
            }
            ("slice::chunks", [Seq(Region::Bytes(WORDS)), N(1..=63)]) => Iter(Region::Batches),
            ("ChunksExact::remainder", [Iter(Region::Groups(_))]) => Seq(Region::Remainder),
            (
                name @ ("Iterator::map" | "Iterator::filter"),
                [Iter(Region::Bytes(part)), Closure(c)],
            ) if *part != WORDS => {
                let Test(class) = self.call(p, *c, &[Unit, Arg], depth + 1)? else {
                    return None;
                };
                if name == "Iterator::map" {
                    Map(class, *part)
                } else {
                    Filter(class, *part)
                }
            }
            ("Iterator::sum", [Map(c, part)]) | ("Iterator::count", [Filter(c, part)]) => {
                Count(*c, *part)
            }
            ("BitAnd::bitand", [x, y]) => binary(BinOp::BitAnd, *x, *y)?,
            ("usize::wrapping_mul" | "u32::wrapping_mul", [x, y]) => binary(BinOp::Mul, *x, *y)?,
            _ => return None,
        })
    }

    fn run(
        &mut self,
        p: &Program,
        b: &Body,
        l: &mut Locals,
        mut bb: BasicBlock,
        stop: Option<BasicBlock>,
        depth: usize,
    ) -> Option<V> {
        if depth > 12 {
            return None;
        }
        while Some(bb) != stop {
            self.fuel = self.fuel.checked_sub(1)?;
            let block = &b.blocks[bb];
            for stmt in &block.statements {
                let StatementKind::Assign(to, r) = &stmt.kind else {
                    continue;
                };
                if !to.projection.is_empty() {
                    return None;
                }
                let ty = p.normalize(b.locals[to.local].ty);
                let result = value(p, l, r, ty)?;
                if result == Limit && self.short != Some(N(0)) {
                    return None;
                }
                if self.cut
                    && matches!(result, Count(..))
                    && matches!(r, Rvalue::BinaryOp(BinOp::Sub, ..))
                {
                    return None;
                }
                if let GroupSum(_, bits) = result
                    && bits != (1u64 << self.width?) - 1
                {
                    return None;
                }
                l.insert(to.local, result);
            }
            bb = match &block.terminator.kind {
                T::Return if stop.is_none() => return l.get(&Body::RETURN).copied(),
                T::Goto(to) => *to,
                T::Assert {
                    cond,
                    expected: true,
                    target,
                    ..
                } if operand(p, l, cond)? == N(1) => *target,
                T::SwitchInt {
                    discr,
                    targets,
                    otherwise,
                    ..
                } if stop.is_none() && !self.guard && operand(p, l, discr)? == Short => {
                    let [(0, long)] = targets.as_slice() else {
                        return None;
                    };
                    self.guard = true;
                    self.short =
                        Some(self.run(p, b, &mut l.clone(), *otherwise, None, depth + 1)?);
                    *long
                }
                T::Call {
                    func,
                    generic_args,
                    args,
                    dest,
                    target: Some(to),
                } if dest.projection.is_empty() => {
                    let a = args
                        .iter()
                        .map(|op| operand(p, l, op))
                        .collect::<Option<Vec<_>>>()?;
                    if !p.hir.is_program(*func) && stdlib::path(p, *func) == "Iterator::next" {
                        let [Cursor(region)] = a.as_slice() else {
                            return None;
                        };
                        self.reduce(p, b, l, bb, *to, dest.local, *region, depth + 1)?
                    } else {
                        let found = p.resolve(*func, generic_args);
                        let f = if p.hir.is_program(found.function) {
                            found
                        } else {
                            Instance {
                                function: *func,
                                args: generic_args,
                            }
                        };
                        let result = self.call(p, f, &a, depth)?;
                        if matches!(result, Count(..))
                            && p.normalize(b.locals[dest.local].ty) != Ty::int(IntTy::Usize)
                        {
                            return None;
                        }

                        if matches!(result, Cursor(_)) {
                            let once = crate::js::single_uses(b).1;
                            crate::words::next(p, b, &once, dest.local)?;
                        }
                        l.insert(dest.local, result);
                        *to
                    }
                }
                _ => return None,
            };
        }
        Some(Unit)
    }

    // Prove the loop recurrence with a fresh symbolic accumulator. No
    // other live-in may be modified. Discard the iteration's temporaries.
    #[allow(clippy::too_many_arguments)]
    fn reduce(
        &mut self,
        p: &Program,
        b: &Body,
        l: &mut Locals,
        header: BasicBlock,
        branch: BasicBlock,
        item: Local,
        region: Region,
        depth: usize,
    ) -> Option<BasicBlock> {
        // The header runs once more after the last item. Only allow
        // the iterator reborrow here, never an extra accumulator update.
        for stmt in &b.blocks[header].statements {
            if let StatementKind::Assign(to, r) = &stmt.kind
                && (!matches!(r, Rvalue::Ref { .. }) || l.get(&to.local) != Some(&Cursor(region)))
            {
                return None;
            }
        }
        let block = &b.blocks[branch];
        let T::SwitchInt {
            discr: Operand::Copy(tag),
            targets,
            ..
        } = &block.terminator.kind
        else {
            return None;
        };
        let [(0, exit), (1, enter)] = targets.as_slice() else {
            return None;
        };
        let mut test = false;
        for stmt in &block.statements {
            if let StatementKind::Assign(to, r) = &stmt.kind {
                if test
                    || to != tag
                    || !matches!(r,Rvalue::Discriminant(x) if x.local==item && x.projection.is_empty())
                {
                    return None;
                }
                test = true;
            }
        }
        if !test {
            return None;
        }
        let mut inner = l.clone();
        let mut todo = vec![*enter];
        let mut seen = HashSet::new();
        while let Some(i) = todo.pop() {
            if i == header || !seen.insert(i) {
                continue;
            }
            let data = &b.blocks[i];
            for stmt in &data.statements {
                if let StatementKind::Assign(to, _) = &stmt.kind
                    && l.contains_key(&to.local)
                {
                    inner.insert(to.local, Carry(to.local));
                }
            }
            if let T::Call { dest, .. } = &data.terminator.kind
                && l.contains_key(&dest.local)
            {
                return None;
            }
            todo.extend(data.terminator.kind.successors());
        }
        let symbol = match region {
            Region::Bytes(WORDS) => return None,
            Region::Bytes(_) => Byte(255),
            Region::Groups(n) => Group(n),
            Region::Remainder | Region::Batch => Word(0, 255),
            Region::Batches => Seq(Region::Batch),
        };
        inner.insert(item, symbol);
        self.run(p, b, &mut inner, *enter, Some(header), depth)?;
        let mut update = None;
        for (&local, &before) in l.iter() {
            let after = *inner.get(&local)?;
            if after == before {
                continue;
            }
            let Update(id, inc) = after else { return None };
            if id != local || update.is_some() {
                return None;
            }
            let contribution = match (region, inc) {
                (Region::Bytes(part), Inc::Test(c)) => Count(c, part),
                (Region::Groups(_), Inc::Group(c)) => Count(c, GROUPS),
                (Region::Batches, Inc::Batch(c)) => Count(c, WORDS),
                (Region::Batch, Inc::Packed(c)) if before == N(0) => Packed(c, BATCH),
                (Region::Remainder, Inc::Packed(c)) if before == N(0) => Packed(c, REST),
                _ => return None,
            };
            update = Some((local, add(before, contribution)?));
        }
        let (dst, v) = update?;
        l.insert(dst, v);
        Some(*exit)
    }
}

/// Specialize both direct counters on arbitrary bytes and thin wrappers
/// over str::as_bytes. Only a complete proof can bypass normal emission.
pub fn emit(p: &Program, f: Instance) -> Option<String> {
    if !p.hir.is_program(f.function) {
        return None;
    }
    let sig = &p.sigs.fns[f.function];
    let [arg] = sig.params.as_ref() else {
        return None;
    };
    if sig.ret != Ty::int(IntTy::Usize) {
        return None;
    }
    let text = stdlib::string(*arg);
    if !text
        && !matches!(arg.kind(),TyKind::Ref(Mutability::Not,t) if matches!(t.kind(),TyKind::Slice(i) if i.as_int()==Some(IntTy::U8)))
    {
        return None;
    }
    let mut proof = Proof {
        fuel: 512,
        ..Default::default()
    };
    let result = proof.call(p, f, &[if text { Text } else { Input }], 0)?;
    let Count(c, ALL) = result else { return None };
    let Class { mask, byte, invert } = c;
    // UTF-8 leading bytes correspond one-to-one to scalars. A four-byte
    // lead always has three following bytes, even with a shortened range.
    if text {
        match (mask, byte, invert, proof.cut) {
            (192, 128, true, false) => return Some(format!("{}(v1)", p.need("charCount"))),
            (240, 240, false, _) => {
                return Some(format!("(v1.length-{}(v1))", p.need("charCount")));
            }
            (255, b @ 0..=127, false, false) => {
                return Some(format!(
                    "({}(v1,String.fromCharCode({b}))-1)",
                    p.need("splitCount")
                ));
            }
            _ => {}
        }
    }
    let v = if text {
        format!("{}(v1)", p.need("encode"))
    } else {
        "v1".to_owned()
    };
    let cut = if proof.cut { 3 } else { 0 };
    Some(format!(
        "{}({v},{mask},{byte},{invert},{cut})",
        p.need("countBytes")
    ))
}

#[cfg(test)]
mod tests {
    use crate::{compile, tests::assert_module};

    const PACKED: &str = r#"
        fn flags(x:usize)->usize {
            let y=(x & 0xf0f0f0f0)^0xa0a0a0a0;
            (!(((y & 0x7f7f7f7f)+0x7f7f7f7f)|y)&0x80808080)>>7
        }
        fn fold(x:usize)->usize {x.wrapping_mul(0x01010101)>>24}
        pub fn detect(s:&[u8])->usize{
            let (a,m,z)=unsafe{s.align_to::<usize>()};
            let mut n=0;
            for b in a.iter(){n+=((*b & 240)==160) as usize;}
            for g in m.chunks_exact(2){n+=fold(flags(g[0])+flags(g[1]));}
            let mut acc=0;
            for x in m.chunks_exact(2).remainder(){acc+=flags(*x);}
            n+=fold(acc);
            for b in z.iter(){n+=((*b & 240)==160) as usize;}
            n
        }
    "#;

    #[test]
    fn packed_and_scalar_counts_agree_on_arbitrary_subviews() {
        let js = compile(PACKED).unwrap();
        assert!(js.contains("return countBytes(v1,240,160,false,0)"), "{js}");
        assert_module(
            &js,
            r##"
            for (const input of [Uint8Array.from({length:2057},(_,i)=>i),new Uint8Array(2057).fill(170)]) {
                for(let start=0;start<8;++start) for(const n of [0,1,2,3,4,7,8,15,16,17,251,252,253,256,2049]){
                    const s=input.subarray(start,start+n);
                    const want=s.filter(b=>(b&240)===160).length;
                    assert.equal(m.detect(s),want);
                    assert.equal(m.detect(Array.from(s)),want);
                }
            }
        "##,
        );
    }

    #[test]
    fn a_batch_must_count_its_own_words() {
        let grouped = PACKED
            .replace("for b in a.iter(){n+=((*b & 240)==160) as usize;}", "")
            .replace(
                "n+=fold(acc);",
                r#"
                let total=n+fold(acc);
                n=0;
                for b in a.iter(){n+=((*b & 240)==160) as usize;}
                for _group in m.chunks(2){n+=total;}
            "#,
            );
        let js = compile(&grouped).unwrap();
        assert!(!js.contains("function countBytes("));
        assert_module(
            &js,
            "assert.equal(m.detect(new Uint8Array(16).fill(160)),32)",
        );
    }

    #[test]
    fn require_identical_predicates_and_exact_coverage() {
        for (from, to) in [
            ("g[1]", "g[0]"),
            (
                "z.iter(){n+=((*b & 240)==160",
                "z.iter(){n+=((*b & 240)==144",
            ),
            ("chunks_exact(2).remainder", "chunks_exact(3).remainder"),
            ("0x7f7f7f7f)+", "0x7f7f7f7e)+"),
            ("let mut n=0;", "let mut n=0;println!(\"count\");"),
        ] {
            let js = compile(&PACKED.replace(from, to)).unwrap();
            assert!(!js.contains("function countBytes("), "{to}");
        }
    }

    #[test]
    fn a_wrapper_cannot_hide_a_different_short_input_result() {
        let js = compile(
            r#"
            fn count(s:&[u8])->usize{
                if s.len()<4{return s.iter().filter(|b|**b!=42).count()}
                s.iter().filter(|b|**b==42).count()
            }
            pub fn inverse(s:&[u8])->usize{s.len()-count(s)}
        "#,
        )
        .unwrap();
        assert!(!js.contains("function countBytes("));
        assert_module(
            &js,
            "assert.equal(m.inverse([42]),1);assert.equal(m.inverse([42,0,0,0]),3)",
        );
    }

    #[test]
    fn scalar_classification_handles_text_and_binary_inputs() {
        let js = compile(
            r#"
            pub fn marks(s:&str)->usize{s.as_bytes().iter().filter(|b| **b==b'#').count()}
            pub fn binary(s:&[u8])->usize{s.iter().map(|b|((*b&0xf0)!=0xa0) as usize).sum()}
        "#,
        )
        .unwrap();
        assert!(js.contains("return (splitCount("), "{js}");
        assert!(js.contains("return countBytes(v1,240,160,true,0)"), "{js}");
        assert_module(
            &js,
            r##"
            assert.equal(m.marks("#🚲#à#"),3);
            assert.equal(m.binary(Uint8Array.from({length:512},(_,i)=>i)),480);
        "##,
        );
    }
}
