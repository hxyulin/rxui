//! Keep dependency namespaces intact while selecting the active module tree.
use super::{Res, layout, lower_stack, read};
use std::path::Path;
use syn::{
    Ident, Item, Type, UseTree, parse_quote,
    visit_mut::{self, VisitMut},
};

// An inner cfg would change whether the declaring module exists. Reject
// unsupported attributes before incorporating a file into another crate.
fn source(path: &Path) -> Res<syn::File> {
    let mut file = read(path)?;
    for a in &file.attrs {
        if !["allow", "warn", "deny", "forbid", "doc", "no_std"]
            .iter()
            .any(|id| a.path().is_ident(id))
        {
            return Err(format!("unsupported inner attribute in {}", path.display()));
        }
    }
    file.attrs.clear();
    Ok(file)
}

fn enabled(attrs: &[syn::Attribute], features: &[String]) -> Res<bool> {
    for a in attrs {
        if a.path().is_ident("test")
            || (a.path().is_ident("cfg") && !crate::source::cfg(&a.meta, false, Some(features))?)
        {
            return Ok(false);
        }
        if a.path().is_ident("cfg_attr") || a.path().is_ident("path") {
            return Err("unsupported module redirection".into());
        }
    }
    Ok(true)
}

fn load(items: &mut Vec<Item>, dir: &Path, features: &[String], depth: usize) -> Res<()> {
    if depth > 32 {
        return Err("module tree exceeds 32 levels".into());
    }
    let mut keep = Vec::new();
    for mut item in std::mem::take(items) {
        match &mut item {
            Item::Mod(m) => {
                if !enabled(&m.attrs, features)? {
                    continue;
                }
                let skip: syn::Attribute = syn::parse_quote!(#[rustfmt::skip]);
                m.attrs.retain(|a| a != &skip);
                let name = m.ident.to_string();
                if m.content.is_none() {
                    let path = crate::link::child(dir, &name)?;
                    let file = source(&path)?;
                    m.content = Some((Default::default(), file.items));
                    m.semi = None;
                }
                load(
                    &mut m.content.as_mut().unwrap().1,
                    &dir.join(name),
                    features,
                    depth + 1,
                )?;
            }
            Item::ExternCrate(e) if e.rename.is_none() && e.attrs.is_empty() => continue,
            _ => {}
        }
        keep.push(item)
    }
    *items = keep;
    Ok(())
}

// Imports in the dependency start at its own root inside the linked file.
struct Root(usize);
impl VisitMut for Root {
    fn visit_item_mod_mut(&mut self, m: &mut syn::ItemMod) {
        self.0 += 1;
        visit_mut::visit_item_mod_mut(self, m);
        self.0 -= 1;
    }
    fn visit_use_tree_mut(&mut self, t: &mut UseTree) {
        if let UseTree::Path(p) = t
            && p.ident == "crate"
        {
            p.ident = Ident::new(if self.0 == 0 { "self" } else { "super" }, p.ident.span());
            for _ in 1..self.0 {
                *t = parse_quote!(super::#t);
            }
        } else if let UseTree::Group(g) = t {
            for child in &mut g.items {
                self.visit_use_tree_mut(child)
            }
        }
    }
    fn visit_visibility_mut(&mut self, visibility: &mut syn::Visibility) {
        if let syn::Visibility::Restricted(v) = visibility
            && v.path.is_ident("crate")
        {
            *visibility = match self.0 {
                0 => syn::Visibility::Inherited,
                1 => parse_quote!(pub(super)),
                depth => {
                    let mut path: syn::Path = parse_quote!(super);
                    for _ in 1..depth {
                        path.segments.push(parse_quote!(super));
                    }
                    parse_quote!(pub(in #path))
                }
            };
        } else {
            visit_mut::visit_visibility_mut(self, visibility);
        }
    }
    fn visit_path_mut(&mut self, p: &mut syn::Path) {
        if let Some(first) = p.segments.first_mut()
            && first.ident == "crate"
            && p.segments.len() > 1
        {
            p.segments[0].ident = Ident::new(
                if self.0 == 0 { "self" } else { "super" },
                p.segments[0].ident.span(),
            );
            for _ in 1..self.0 {
                p.segments.insert(0, parse_quote!(super));
            }
        }
        visit_mut::visit_path_mut(self, p)
    }
}

// A layout calculation can refer to records re-exported by this module.
// Never resolve a type by looking for a matching name in unrelated files.
fn declarations(items: &[Item]) -> Vec<Item> {
    let mut context = Vec::new();
    for item in items {
        match item {
            Item::Struct(_) | Item::Enum(_) | Item::Type(_) | Item::Const(_) => {
                context.push(item.clone())
            }
            Item::Use(u) if u.attrs.is_empty() => {
                if let UseTree::Path(root) = &u.tree
                    && root.ident == "self"
                    && let UseTree::Path(sub) = &*root.tree
                    && let UseTree::Name(n) = &*sub.tree
                    && let Some(body) = items.iter().find_map(|i| match i {
                        Item::Mod(m) if m.ident == sub.ident => m.content.as_ref().map(|(_, b)| b),
                        _ => None,
                    })
                {
                    context.extend(
                        body.iter()
                            .filter(|i| match i {
                                Item::Struct(s) => s.ident == n.ident,
                                Item::Enum(e) => e.ident == n.ident,
                                _ => false,
                            })
                            .cloned(),
                    );
                }
            }
            _ => {}
        }
    }
    context
}

// Ordinary fields of type module::Record must keep their Rust implementation.
// Only attempt the checked storage translation for the memory representations
// the existing analysis understands.
fn lower_storage(body: &mut Vec<Item>, name: &Ident, context: &[Item]) -> Res<()> {
    let Some(record) = body.iter().find_map(|i| match i {
        Item::Struct(s) if s.ident == *name => Some(s),
        _ => None,
    }) else {
        return Ok(());
    };
    let requires_lowering = record.fields.iter().any(|f| match &f.ty {
        Type::Array(a) => crate::storage::wrapped(&a.elem, "MaybeUninit").is_some(),
        ty => crate::storage::wrapped(ty, "SmallVec").is_some(),
    });
    if !requires_lowering {
        return Ok(());
    }
    let small: Item = parse_quote!(
        use smallvec::{Array, SmallVec};
    );
    let uninit: Item = parse_quote!(
        use std::mem::MaybeUninit;
    );
    if !body.contains(&small) && !body.contains(&uninit) {
        return Ok(());
    }
    let mut lowered = crate::storage::lower(body, name, context)?;
    for i in &mut lowered {
        if let Item::Struct(s) = i {
            s.vis = record.vis.clone();
        }
    }
    // The original references to types in the parent and to Arc remain.
    let arc: Item = parse_quote!(
        use std::sync::Arc;
    );
    for item in body.iter() {
        let Item::Use(import) = item else { continue };
        if *item == arc || matches!(&import.tree, UseTree::Path(p) if p.ident == "super") {
            lowered.push(item.clone());
        }
    }
    *body = lowered;
    Ok(())
}

fn prepare(
    items: &mut [Item],
    module: Option<&Ident>,
    parent: &[Item],
    features: &[String],
    union: bool,
) -> Res<()> {
    let mut context = declarations(items);
    let smallvec: Item = parse_quote!(
        use smallvec::SmallVec;
    );
    // Evaluate exported capacities before proving private storage in children.
    let layouts = layout::groups(items, &context, features, union, true)?;
    if let Some(name) = module
        && !layouts.is_empty()
    {
        let constants = layouts.iter().flat_map(|(_, v)| v);
        context.push(parse_quote!(mod #name {#(#constants)*}));
    }
    let mut wrapped = Vec::new();
    let mut stack = false;
    let small = items.contains(&smallvec);
    for item in items.iter_mut() {
        let Item::Struct(s) = item else { continue };
        if small {
            stack |= lower_stack(s);
        }
        for f in &s.fields {
            if let Type::Path(p) = &f.ty
                && p.qself.is_none()
                && p.path.leading_colon.is_none()
                && p.path.segments.len() == 2
                && p.path.segments.iter().all(|s| s.arguments.is_empty())
            {
                wrapped.push((
                    p.path.segments[0].ident.clone(),
                    p.path.segments[1].ident.clone(),
                ));
            }
        }
    }
    let mut storage_context = Vec::new();
    if !wrapped.is_empty() {
        storage_context.extend_from_slice(&context);
        storage_context.extend_from_slice(parent);
    }
    for item in items.iter_mut() {
        if stack && item == &smallvec {
            *item = parse_quote!(
                use std::vec::Vec as SmallVec;
            );
        }
        let Item::Mod(m) = item else { continue };
        let Some((_, body)) = &mut m.content else {
            return Err(format!("unresolved module {}", m.ident));
        };
        if let Some((_, constants)) = layouts.iter().find(|(name, _)| *name == m.ident) {
            *body = constants.clone();
            continue;
        }
        for (module, name) in &wrapped {
            if *module == m.ident {
                lower_storage(body, name, &storage_context)?;
            }
        }
        prepare(body, Some(&m.ident), &context, features, union)?;
    }
    Ok(())
}

// A locked package can ship a portable reference implementation separately
// from its platform-specific API. Only expose functions with an unconditional
// public re-export and the same Rust signature in the production module.
pub(super) fn reference(lib: &Path, path: &Path) -> Res {
    let dir = lib.parent().ok_or("missing package source directory")?;
    if !path
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return Err("expected a relative reference path".into());
    }
    let mut file = read(&dir.join(path))?;
    if !file.attrs.is_empty() || file.items.is_empty() {
        return Err("expected a plain reference file".into());
    }
    let root = read(lib)?;
    let mut sources = super::Sources::default();
    for item in &mut file.items {
        let Item::Fn(f) = item else {
            return Err("expected only reference functions".into());
        };
        let name = &f.sig.ident;
        let module = super::unique(
            root.items.iter().filter_map(|i| {
                let Item::Use(u) = i else { return None };
                if !matches!(u.vis, syn::Visibility::Public(_))
                    || !u.attrs.is_empty()
                    || u.leading_colon.is_some()
                {
                    return None;
                }
                let UseTree::Path(base) = &u.tree else {
                    return None;
                };
                let UseTree::Path(module) = &*base.tree else {
                    return None;
                };
                let UseTree::Group(group) = &*module.tree else {
                    return None;
                };
                (base.ident == "crate"
                    && group
                        .items
                        .iter()
                        .any(|entry| matches!(entry, UseTree::Name(n) if n.ident == *name)))
                .then_some(&module.ident)
            }),
            name,
        )?;
        let declared = root.items.iter().any(|i| {
            matches!(i, Item::Mod(m) if m.ident == *module && m.content.is_none() && m.attrs.is_empty())
        });
        if !declared {
            return Err(format!("missing unconditional module {module}"));
        }
        let path = crate::link::child(dir, &module.to_string())?;
        let api = sources.file(path)?;
        let original = super::unique(
            api.iter().filter_map(|i| match i {
                Item::Fn(g)
                    if g.sig.ident == *name
                        && matches!(g.vis, syn::Visibility::Public(_))
                        && g.attrs
                            .iter()
                            .all(|a| a.path().is_ident("doc") || a.path().is_ident("inline")) =>
                {
                    Some(g)
                }
                _ => None,
            }),
            name,
        )?;
        if !f.attrs.is_empty()
            || f.sig.unsafety.is_some()
            || super::signature(f.sig.clone()) != super::signature(original.sig.clone())
        {
            return Err(format!("reference signature mismatch for {name}"));
        }
        f.vis = original.vis.clone();
    }
    Ok(prettyplease::unparse(&file))
}

pub(super) fn expand(lib: &Path, features: &[String], union: bool) -> Res {
    let mut file = source(lib)?;
    load(
        &mut file.items,
        lib.parent().ok_or("missing package source directory")?,
        features,
        0,
    )?;
    prepare(&mut file.items, None, &[], features, union)?;
    Root(0).visit_file_mut(&mut file);
    Ok(prettyplease::unparse(&file))
}

#[cfg(test)]
mod tests {
    use crate::{link::Graph, source::Sources, tests::assert_module};
    use std::{collections::BTreeMap, fs, path::Path};

    #[test]
    fn reference_source_must_match_the_public_api() {
        let dir = std::env::temp_dir().join(format!("flux-reference-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let lib = dir.join("lib.rs");
        let reference = Path::new("scalar.rs");
        let api = dir.join("api.rs");
        fs::write(&lib, "pub use crate::api::{read}; mod api;").unwrap();
        fs::write(dir.join(reference), "pub(crate) fn read(x:u8)->u8{x}").unwrap();
        fs::write(&api, "pub fn read(byte:u8)->u8{byte}").unwrap();
        let output = super::reference(&lib, reference).unwrap();
        assert!(output.contains("pub fn read(x: u8)"));
        for invalid in [
            "pub fn read(x:u16)->u8{0}",
            "pub unsafe fn read(x:u8)->u8{x}",
            "fn read(x:u8)->u8{x}",
            "#[cfg(test)] pub fn read(x:u8)->u8{x}",
            "pub fn other(x:u8)->u8{x}",
        ] {
            fs::write(&api, invalid).unwrap();
            assert!(super::reference(&lib, reference).is_err(), "{invalid}");
        }
        fs::write(&api, "pub fn read(x:u8)->u8{x}").unwrap();
        fs::write(&lib, "use crate::api::{read}; mod api;").unwrap();
        assert!(super::reference(&lib, reference).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cargo_tree_selects_active_modules_and_resolves_traits_in_place() {
        let dir = std::env::temp_dir().join(format!("flux-module-tree-{}", std::process::id()));
        let app = dir.join("app/lib.rs");
        let root = dir.join("library");
        let lib = root.join("lib.rs");
        let child = root.join("arithmetic");
        fs::create_dir_all(&child).unwrap();
        fs::write(
            &lib,
            r#"
            #[cfg(feature="disabled")] mod missing;
            #[cfg(test)] mod tests;
            pub mod arithmetic;
            mod other;
            pub use crate::arithmetic::Value;
            pub(crate) fn base()->u32{40}
            pub fn other()->u32{other::Value(5).0}
        "#,
        )
        .unwrap();
        fs::write(root.join("other.rs"), "pub struct Value(pub u32);").unwrap();
        fs::write(
            child.join("mod.rs"),
            r#"
            use std::ops::Add;
            #[cfg(feature="fast")] mod operations;
            pub struct Value(pub u32);
            impl From<u32> for Value {fn from(x:u32)->Self{Self(x)}}
            impl Add for Value {
                type Output=Self;
                fn add(self,rhs:Self)->Self{operations::add(self,rhs)}
            }
            pub trait Read{fn read(self)->u32;}
            impl Read for Value{fn read(self)->u32{self.0}}
            pub(crate) fn hidden()->u32{3}
        "#,
        )
        .unwrap();
        fs::write(
            child.join("operations.rs"),
            r#"
            use crate::arithmetic::Value;
            pub(super) fn add(a:Value,b:Value)->Value{Value(a.0+b.0+crate::base())}
        "#,
        )
        .unwrap();
        let key = |p: &Path| p.to_str().unwrap().to_owned();
        let graph = Graph {
            edges: BTreeMap::from([
                (key(&app), BTreeMap::from([("alias".into(), key(&lib))])),
                (key(&lib), BTreeMap::new()),
            ]),
            features: BTreeMap::from([(key(&lib), vec!["fast".into()])]),
            module_trees: [lib.clone()].into(),
            registry: BTreeMap::from([(lib.clone(), None)]),
            ..Graph::default()
        };
        let run = |src: &str| {
            let joined = Sources::linked(src, &app, &graph, false)?;
            assert_eq!(joined.linked_files(), std::slice::from_ref(&lib));
            crate::emit_program(&joined.text, &[], Some(&joined), false)
        };
        let src = r#"
            use alias::arithmetic::{Read,Value as Direct};
            use alias::Value;
            fn base()->u32{900}
            pub fn result()->u32{(Value::from(1u32)+Direct(1)).read()+alias::other()}
        "#;
        assert_module(&run(src).unwrap(), "assert.equal(m.result(),47)");
        let private = run("use alias::arithmetic::hidden;pub fn bad()->u32{hidden()}").unwrap_err();
        assert!(private.contains("private"), "{private}");
        fs::write(root.join("arithmetic.rs"), "").unwrap();
        assert!(run(src).unwrap_err().contains("ambiguous module"));
        fs::remove_file(root.join("arithmetic.rs")).unwrap();
        fs::write(
            child.join("operations.rs"),
            "#[path=\"elsewhere.rs\"] mod redirect;",
        )
        .unwrap();
        assert!(run(src).unwrap_err().contains("redirection"));
        fs::remove_dir_all(dir).unwrap();
    }
}
