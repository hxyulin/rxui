//! Decide whether repeated measurements of immutable text can share a result
//! within one synchronous entry into the module.
use crate::{stdlib, types::Program};
use flux_mir::{Body, TerminatorKind};
use flux_ty::{Instance, IntTy, Ty, TyKind};
use std::collections::HashSet;

// Start only from &str -> usize. Descend through the actual specialized
// implementations, including iterator closures. No host calls, formatting,
// dynamic callbacks, writes to caller data or unrecognized library methods.
pub fn reusable(p: &Program, root: Instance) -> bool {
    let mut pending = vec![root];
    let mut checked = HashSet::new();
    let mut aligned = false;
    while let Some(f) = pending.pop() {
        if !checked.insert(f) {
            continue;
        }
        // Bound specialization even for recursive generic instantiations.
        if checked.len() > 64 {
            return false;
        }
        let Ok(body) = p.body(f) else { return false };
        if f == root
            && (body.param_count != 1
                || !body.params().all(|l| stdlib::string(body.locals[l].ty))
                || body.locals[Body::RETURN].ty != Ty::int(IntTy::Usize))
        {
            return false;
        }
        for (_, local) in body.locals.iter() {
            match local.ty.kind() {
                TyKind::Closure(..) => {
                    let Ok(c) = p.closure_instance(local.ty) else {
                        return false;
                    };
                    pending.push(c);
                }
                TyKind::FnPtr(_) | TyKind::FnDef(..) | TyKind::Dynamic(_) => return false,
                _ => {}
            }
        }
        for (_, block) in body.blocks.iter() {
            let term = &block.terminator.kind;
            if matches!(term, TerminatorKind::CallIndirect { .. }) {
                return false;
            }
            let TerminatorKind::Call {
                func, generic_args, ..
            } = term
            else {
                continue;
            };
            let callee = p.resolve(*func, generic_args);
            if p.hir.is_program(callee.function) {
                pending.push(callee);
                continue;
            }
            match stdlib::path(p, *func).as_str() {
                "slice::align_to" => aligned = true,
                "str::as_bytes"
                | "str::len"
                | "slice::len"
                | "slice::iter"
                | "slice::chunks"
                | "slice::chunks_exact"
                | "ChunksExact::remainder"
                | "Index::index"
                | "IntoIterator::into_iter"
                | "Iterator::next"
                | "Iterator::map"
                | "Iterator::filter"
                | "Iterator::count"
                | "Iterator::sum"
                | "BitAnd::bitand"
                | "usize::wrapping_mul" => {}
                _ => return false,
            }
        }
    }
    aligned
}

#[cfg(test)]
mod tests {
    use crate::{compile, tests::assert_module};

    #[test]
    fn reuse_is_scoped_and_does_not_skip_observable_calls() {
        let mut js = compile(
            r#"
            fn total(s:&str)->usize{
                let (_,w,_)=unsafe{s.as_bytes().align_to::<u32>()};
                let mut sum=0;
                for x in w.iter(){sum+=*x as usize;}
                sum
            }
            fn observed(s:&str)->usize{println!("visited");total(s)}
            pub fn twice(s:&str)->usize{s.len()+total(s)+total(s)+observed(s)+observed(s)}
            pub fn fail(s:&str)->usize{let v=twice(s); assert!(v==0);v}
        "#,
        )
        .unwrap();
        assert!(js.contains("=measureText("));
        js.push_str("\nexport function active(){return !!measurements}\n");
        assert_module(
            &js,
            r#"
            let prints=0;
            console.log=()=>++prints;
            const s="a".repeat(256);
            assert.equal(m.twice(s),(256+256*0x61616161)>>>0);
            assert.equal(prints,2);
            assert(!m.active());
            assert.throws(()=>m.fail(s));
            assert.equal(prints,4);
            assert(!m.active());
        "#,
        );
    }
}
