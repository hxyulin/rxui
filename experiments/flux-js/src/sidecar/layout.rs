//! Evaluate exported capacities before checking storage. Use Flux's native
//! 64-bit constant evaluator on the original formulas, independently of the
//! web target's word operations. Only literal results enter the application.
use super::{Res, Sources, unique};
use flux_mir::eval::Value;
use syn::{Ident, Item, UseTree, Visibility, parse_quote};

fn active(attrs: &[syn::Attribute], features: &[String]) -> Res<bool> {
    for attr in attrs {
        if attr.path().is_ident("doc") {
            continue;
        }
        if !attr.path().is_ident("cfg") {
            return Err("unsupported layout attribute".into());
        }
        if !crate::source::cfg(&attr.meta, false, Some(features))? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn calculate(body: &[Item], context: &[Item], names: &[Ident], union: bool) -> Res<Vec<Item>> {
    let mut input: syn::File = parse_quote!();
    for item in body {
        match item {
            Item::Use(u)
                if *u
                    == parse_quote!(
                        use smallvec::SmallVec;
                    ) =>
            {
                // Only the layout is used. A heap pointer and length take
                // two words. The union feature removes the discriminant.
                if union {
                    input
                        .items
                        .push(parse_quote!(union InlineOrHeap<A:Copy>{inline:A,heap:[usize;2]}));
                } else {
                    input.items.push(parse_quote!(
                        enum InlineOrHeap<A: Copy> {
                            Inline(A),
                            Heap(usize, usize),
                        }
                    ));
                }
                input.items.push(parse_quote!(
                    struct SmallVec<A: Copy> {
                        capacity: usize,
                        data: InlineOrHeap<A>,
                    }
                ));
            }
            Item::Use(syn::ItemUse {
                tree: UseTree::Path(path),
                ..
            }) if path.ident == "super" => {
                let UseTree::Group(list) = &*path.tree else {
                    return Err("expected grouped layout imports".into());
                };
                for name in &list.items {
                    let UseTree::Name(n) = name else {
                        return Err("expected named layout imports".into());
                    };
                    // Omitted types may occur only in the package's native
                    // allocation assertion. Flux diagnoses unresolved uses.
                    for item in context {
                        if matches!(item,Item::Struct(s) if s.ident==n.ident && s.fields.iter().all(|f|crate::storage::primitive(&f.ty,context)))
                        {
                            input.items.push(item.clone());
                        }
                    }
                }
            }
            Item::Use(u) if matches!(&u.tree, UseTree::Path(p) if p.ident=="std" || p.ident=="core") => {
                input.items.push(item.clone())
            }
            Item::Fn(f) if f.sig.constness.is_some() => input.items.push(item.clone()),
            // Anonymous assertions about the native allocator are not
            // required to evaluate any named constant.
            Item::Const(c) if c.ident == "_" => {}
            Item::Const(c) if c.attrs.iter().all(|a| a.path().is_ident("doc")) => {
                input.items.push(item.clone())
            }
            _ => return Err("unsupported item in layout module".into()),
        }
    }
    input.items.extend(
        context
            .iter()
            .filter(|i| matches!(i,Item::Type(t) if crate::storage::primitive(&t.ty,&[])))
            .cloned(),
    );
    let src = prettyplease::unparse(&input);
    let (db, _, hir) = flux_hir::lower_text("layout.rs", &src);
    crate::check(&db.syntax_errors(), None)?;
    crate::check(&hir.diagnostics, None)?;
    let typed = flux_mir::check_file(&hir);
    crate::check(&typed.diagnostics, None)?;
    let mir = flux_mir::build_file(&hir, &typed);
    crate::check(&mir.diagnostics, None)?;
    names
        .iter()
        .map(|name| {
            let id = unique(
                hir.items.consts.iter().filter_map(|(id, c)| {
                    (id.index() >= hir.items.core.consts as usize
                        && hir.items.modules[c.loc.module].parent.is_none()
                        && c.name.is_some_and(|n| name == n.as_str())
                        && matches!(c.loc.vis, flux_hir::Visibility::Public))
                    .then_some(id)
                }),
                name,
            )?;
            let Some(Value::Int {
                bits,
                ty: flux_ty::IntTy::Usize,
            }) = mir.const_values.get(id, &[])
            else {
                return Err(format!("expected usize layout constant {name}"));
            };
            let value = u32::try_from(*bits)
                .map_err(|_| format!("layout constant {name} exceeds web usize"))?;
            let lit = syn::LitInt::new(&value.to_string(), name.span());
            Ok(parse_quote!(pub const #name:usize=#lit;))
        })
        .collect()
}

// Restore the namespace of a flattened mod.rs for public constant groups
// re-exported from an inline module. No package or constant names are assumed.
pub(super) fn infer(
    sources: &Sources,
    output: &mut Vec<Item>,
    features: &[String],
    union: bool,
) -> Res<()> {
    for (path, src) in &sources.files {
        if !path.ends_with("mod.rs") {
            continue;
        }
        for (_, constants) in groups(&src.items, output, features, union, false)
            .map_err(|e| format!("{}: {e}", path.display()))?
        {
            let names: Vec<_> = constants
                .iter()
                .filter_map(|c| {
                    if let Item::Const(c) = c {
                        Some(c.ident.clone())
                    } else {
                        None
                    }
                })
                .collect();
            let module = syn::parse_str::<Ident>(
                path.parent()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .ok_or("missing module name")?,
            )
            .map_err(|e| e.to_string())?;
            output.push(parse_quote!(mod #module {#(#constants)*}));
            output.push(parse_quote!(pub use #module::{#(#names),*};));
        }
    }
    Ok(())
}

// Explicit file selections opt into layout inference. In a complete
// module tree only replace groups that depend on the modeled SmallVec
// layout. Leave ordinary re-exported constants and their helpers intact.
pub(super) fn groups(
    items: &[Item],
    output: &[Item],
    features: &[String],
    union: bool,
    only_smallvec: bool,
) -> Res<Vec<(Ident, Vec<Item>)>> {
    let mut groups = Vec::new();
    for item in items {
        let Item::Use(u) = item else { continue };
        if !matches!(u.vis, Visibility::Public(_)) {
            continue;
        }
        let UseTree::Path(root) = &u.tree else {
            continue;
        };
        let UseTree::Path(child) = &*root.tree else {
            continue;
        };
        let UseTree::Group(group) = &*child.tree else {
            continue;
        };
        if root.ident != "self" || !active(&u.attrs, features)? {
            continue;
        }
        let Some((m, body)) = items.iter().find_map(|i| match i {
            Item::Mod(m) if m.ident == child.ident => {
                m.content.as_ref().map(|(_, items)| (m, items))
            }
            _ => None,
        }) else {
            continue;
        };
        if only_smallvec
            && !body.contains(&parse_quote!(
                use smallvec::SmallVec;
            ))
        {
            continue;
        }
        let names: Vec<_> = group
            .items
            .iter()
            .filter_map(|i| match i {
                UseTree::Name(n) => Some(n.ident.clone()),
                _ => None,
            })
            .collect();
        if names.is_empty()
            || names.len() != group.items.len()
            || !names.iter().all(|n| {
                body.iter().any(
                    |i| matches!(i,Item::Const(c) if c.ident==*n && *c.ty==parse_quote!(usize)),
                )
            })
        {
            continue;
        }
        if !active(&m.attrs, features)? {
            return Err(format!("inactive layout module {}", m.ident));
        }
        let constants =
            calculate(body, output, &names, union).map_err(|e| format!("{}: {e}", m.ident))?;
        groups.push((m.ident.clone(), constants));
    }
    Ok(groups)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovers_configured_constants_and_rejects_invalid_layouts() {
        let mut sources = Sources::default();
        let path = std::path::PathBuf::from("pages/mod.rs");
        let src: syn::File = parse_quote! {
            #[cfg(not(feature="tiny"))]
            mod bounds{
                use super::{Meta};
                use std::mem::size_of;
                const fn bytes()->usize{ 200 }
                pub const LIMIT:usize=bytes()/size_of::<Meta>();
            }
            #[cfg(feature="tiny")]
            mod short{pub const LIMIT:usize=2;}
            #[cfg(not(feature="tiny"))]
            pub use self::bounds::{LIMIT};
            #[cfg(feature="tiny")]
            pub use self::short::{LIMIT};
        };
        sources.files.insert(path, src);
        for (features, n) in [(vec![], 25), (vec!["tiny".to_owned()], 2)] {
            let mut output = vec![
                parse_quote!(
                    type Word = u32;
                ),
                parse_quote!(
                    struct Meta {
                        a: Word,
                        b: Word,
                    }
                ),
            ];
            infer(&sources, &mut output, &features, false).unwrap();
            let Item::Mod(m) = &output[2] else { panic!() };
            assert_eq!(m.ident, "pages");
            let Item::Const(c) = &m.content.as_ref().unwrap().1[0] else {
                panic!()
            };
            let syn::Expr::Lit(l) = &*c.expr else {
                panic!()
            };
            let syn::Lit::Int(x) = &l.lit else { panic!() };
            assert_eq!(x.base10_parse::<usize>().unwrap(), n);
        }
        assert!(infer(&sources, &mut vec![], &[], false).is_err());
    }
}
