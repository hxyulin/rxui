//! Replace a non-escaping integer slice iterator with a cursor in a for loop.
use crate::{stdlib, types::Program};
use flux_mir::{
    BasicBlock, Body, Local, Operand, ProjectionElem::*, Rvalue, StatementKind, TerminatorKind,
};
use std::collections::HashSet;

// The cursor can flow only through single-use moves or reborrows to next.
// Other consumers, including next_back, need the ordinary iterator protocol.
pub fn next(
    p: &Program,
    body: &Body,
    once: &HashSet<Local>,
    mut cursor: Local,
) -> Option<BasicBlock> {
    let mut seen = HashSet::new();
    while once.contains(&cursor) && seen.insert(cursor) {
        let mut successor = None;
        for (block, data) in body.blocks.iter() {
            for stmt in &data.statements {
                let StatementKind::Assign(to, rhs) = &stmt.kind else {
                    continue;
                };
                let from = match rhs {
                    Rvalue::Use(Operand::Move(place)) if place.projection.is_empty() => place,
                    Rvalue::Ref {
                        place, raw: false, ..
                    } if matches!(&*place.projection, [] | [Deref]) => place,
                    _ => continue,
                };
                if from.local == cursor && to.projection.is_empty() {
                    successor = Some(to.local);
                }
            }
            if let TerminatorKind::Call { func, args, .. } = &data.terminator.kind
                && let [Operand::Move(arg) | Operand::Copy(arg)] = args.as_slice()
                && arg.local == cursor
                && arg.projection.is_empty()
                && !p.hir.is_program(*func)
                && stdlib::path(p, *func) == "Iterator::next"
            {
                return Some(block);
            }
        }
        cursor = successor?;
    }
    None
}

// The Option must only be tested and unpacked once. The unpacked slice
// may be indexed or measured. Taking the slice itself, storing it for the
// next iteration or passing it into another function prevents replacement.
pub fn indexed_group(body: &Body, next: BasicBlock) -> Option<Local> {
    let TerminatorKind::Call { dest, .. } = &body.blocks[next].terminator.kind else {
        return None;
    };
    if !dest.projection.is_empty() || dest.local == Body::RETURN {
        return None;
    }
    let option = dest.local;
    let mut binding = None;
    for (_, data) in body.blocks.iter() {
        for stmt in &data.statements {
            if let StatementKind::Assign(to, Rvalue::Use(Operand::Copy(from))) = &stmt.kind
                && from.local == option
                && matches!(&*from.projection, [Downcast(1), Field(0)])
                && to.projection.is_empty()
                && to.local != Body::RETURN
            {
                if binding.is_some() {
                    return None;
                }
                binding = Some((to.local, stmt));
            }
        }
    }
    let (group, unpack) = binding?;
    let other = |l| l != option && l != group;
    let index =
        |p: &flux_mir::Place| p.local == group && matches!(&*p.projection, [Deref, Index(_)]);
    let valid = |op: &Operand| match op {
        Operand::Copy(p) | Operand::Move(p) => other(p.local) || index(p),
        Operand::Const(_) => true,
    };
    for (bb, data) in body.blocks.iter() {
        for stmt in &data.statements {
            let StatementKind::Assign(to, rhs) = &stmt.kind else {
                continue;
            };
            if std::ptr::eq(unpack, stmt) {
                continue;
            }
            if !other(to.local) || !rhs.operands().all(valid) {
                return None;
            }
            match rhs {
                Rvalue::Ref { place, .. } if !other(place.local) && !index(place) => return None,
                Rvalue::Len { place, .. }
                    if !other(place.local)
                        && !(place.local == group && matches!(&*place.projection, [Deref])) =>
                {
                    return None;
                }
                Rvalue::Discriminant(place) | Rvalue::DiscriminantForDrop(place)
                    if !other(place.local)
                        && !(place.local == option && place.projection.is_empty()) =>
                {
                    return None;
                }
                _ => {}
            }
        }
        let term = &data.terminator.kind;
        if !term.operands().all(valid) {
            return None;
        }
        if let TerminatorKind::Call { dest, .. } | TerminatorKind::CallIndirect { dest, .. } = term
            && bb != next
            && !other(dest.local)
        {
            return None;
        }
    }
    Some(group)
}

#[cfg(test)]
mod tests {
    use crate::{compile, tests::assert_module};

    #[test]
    fn only_indexed_groups_use_direct_reads() {
        let js = compile(
            r#"
            pub fn read(s:&[u8], k:usize)->(usize,usize) {
                let (_,w,_)=unsafe{s.align_to::<u16>()};
                let mut sum=0;
                for group in w.chunks_exact(3){sum+=group[k] as usize;}
                for item in w.chunks_exact(3).remainder(){sum+=*item as usize;}
                (sum,w.len())
            }
            pub fn save(s:&[u8])->Vec<u16> {
                let (_,w,_)=unsafe{s.align_to::<u16>()};
                let mut saved=Vec::new();
                for g in w.chunks_exact(2) { saved.push(g); }
                let mut out=Vec::new();
                for g in saved { out.push(g[0]); }
                out
            }
        "#,
        )
        .unwrap();
        assert!(js.contains(".i-3+") && js.contains("chunkTail("));
        assert!(!js.contains(".i-2+"));
        assert_module(
            &js,
            r#"
            const b=Uint8Array.from([1,0,2,0,3,0,4,0,5,0,6,0,7,0]);
            assert.deepEqual(m.read(b,2),[16,7]);
            assert.deepEqual(m.read(b.subarray(1),0),[7,6]);
            assert.deepEqual(m.read([],4),[0,0]);
            assert.throws(()=>m.read(b,3),RangeError);
            assert.deepEqual(m.save(b),[1,3,5]);
        "#,
        );
    }
}
