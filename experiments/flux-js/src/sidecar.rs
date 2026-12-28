//! Assemble a safe Rust module from reviewed upstream items and local
//! replacements. The ordinary Flux syntax and type checks run afterwards.
mod automatic;
mod layout;
use crate::types::Res;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use syn::visit_mut::{self, VisitMut};
use syn::{
    FnArg, Ident, ImplItem, Item, ItemImpl, LitStr, Signature, Token, Type, UseTree,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
};

struct Selection {
    path: String,
    names: Vec<syn::Path>,
}

impl Parse for Selection {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let path = input.parse::<LitStr>()?.value();
        let names = if input.is_empty() {
            Vec::new()
        } else {
            input.parse::<Token![,]>()?;
            Punctuated::<syn::Path, Token![,]>::parse_terminated(input)?
                .into_iter()
                .collect()
        };
        Ok(Self { path, names })
    }
}

fn read(path: &Path) -> Res<syn::File> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    syn::parse_file(&text).map_err(|e| format!("{}: {e}", path.display()))
}

#[derive(Default)]
struct Sources {
    files: BTreeMap<PathBuf, syn::File>,
}

impl Sources {
    fn items(&mut self, root: &Path, selection: &Selection) -> Res<&[Item]> {
        self.file(root.join(&selection.path))
    }

    fn file(&mut self, path: PathBuf) -> Res<&[Item]> {
        let file = match self.files.entry(path) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let source = read(entry.key())?;
                entry.insert(source)
            }
        };
        Ok(&file.items)
    }
}

fn unique<T>(mut items: impl Iterator<Item = T>, name: &Ident) -> Res<T> {
    let first = items
        .next()
        .ok_or_else(|| format!("missing upstream item {name}"))?;
    if items.next().is_some() {
        return Err(format!("ambiguous upstream item {name}"));
    }
    Ok(first)
}

fn implementations<'a>(items: &'a [Item], name: &Ident) -> impl Iterator<Item = &'a ItemImpl> {
    items.iter().filter_map(move |item| {
        let Item::Impl(block) = item else {
            return None;
        };
        let Type::Path(ty) = block.self_ty.as_ref() else {
            return None;
        };
        (ty.path.segments.len() == 1 && ty.path.segments[0].ident == *name).then_some(block)
    })
}

fn method<'a>(
    items: &'a [Item],
    ty: &Ident,
    name: &Ident,
) -> Res<(&'a ItemImpl, &'a syn::ImplItemFn)> {
    unique(
        implementations(items, ty)
            .filter(|b| b.trait_.is_none())
            .flat_map(|block| {
                block.items.iter().filter_map(move |m| match m {
                    ImplItem::Fn(f) if f.sig.ident == *name => Some((block, f)),
                    _ => None,
                })
            }),
        name,
    )
}

// Ignore parameter bindings but keep receivers, mutability, generic bounds,
// ABI, argument types and return types. An unsafe function never matches a
// safe replacement.
fn signature(mut sig: Signature) -> Signature {
    for arg in &mut sig.inputs {
        if let FnArg::Typed(t) = arg {
            *t.pat = syn::parse_quote!(_);
        }
    }
    sig
}

fn nested<'a>(mut items: &'a [Item], modules: &[syn::Path]) -> Res<&'a [Item]> {
    for path in modules {
        let name = simple(path)?;
        items = unique(
            items.iter().filter_map(|i| match i {
                Item::Mod(m)
                    if m.ident == *name && m.attrs.iter().all(|a| a.path().is_ident("doc")) =>
                {
                    m.content.as_ref().map(|(_, items)| items.as_slice())
                }
                _ => None,
            }),
            name,
        )?;
    }
    Ok(items)
}

fn check_replacements(items: &[Item], modules: &[syn::Path], block: &ItemImpl) -> Res<()> {
    let items = nested(items, modules)?;
    let Type::Path(ty) = block.self_ty.as_ref() else {
        return Err("expected a named type".into());
    };
    if ty.qself.is_some() || ty.path.leading_colon.is_some() || ty.path.segments.len() != 1 {
        return Err("expected an unqualified replacement type".into());
    }
    let ty = &ty.path.segments[0].ident;
    if block.trait_.is_some() {
        return Err("expected an inherent implementation".into());
    }
    for member in &block.items {
        let ImplItem::Fn(f) = member else {
            return Err("expected a replacement method".into());
        };
        let (owner, existing) = method(items, ty, &f.sig.ident)?;
        if owner.self_ty != block.self_ty
            || owner.generics != block.generics
            || signature(existing.sig.clone()) != signature(f.sig.clone())
        {
            return Err(format!("upstream signature changed for {}", f.sig.ident));
        }
    }
    Ok(())
}

fn adapt_struct(item: &mut syn::ItemStruct, attrs: &[syn::Attribute]) -> Res<()> {
    for attr in attrs {
        if !attr.path().is_ident("flux_field") {
            item.attrs.push(attr.clone());
            continue;
        }
        let (name, original, replacement) = attr
            .parse_args_with(|args: ParseStream| {
                let field = args.parse::<Ident>()?;
                args.parse::<Token![,]>()?;
                let src = args.parse::<Type>()?;
                args.parse::<Token![=>]>()?;
                Ok((field, src, args.parse::<Type>()?))
            })
            .map_err(|e| e.to_string())?;
        let field = unique(
            item.fields
                .iter_mut()
                .filter(|f| f.ident.as_ref() == Some(&name)),
            &name,
        )?;
        if field.ty != original {
            return Err(format!(
                "upstream field type changed for {}.{name}",
                item.ident
            ));
        }
        field.ty = replacement;
    }
    Ok(())
}

// Rust 2024 match ergonomics can require removing a redundant binding
// modifier. Restrict a requested rewrite to one exact pattern per method.
struct Pattern {
    original: syn::Pat,
    replacement: syn::Pat,
    matches: usize,
}
impl VisitMut for Pattern {
    fn visit_pat_mut(&mut self, pat: &mut syn::Pat) {
        if *pat == self.original {
            self.matches += 1;
            *pat = self.replacement.clone();
        } else {
            visit_mut::visit_pat_mut(self, pat);
        }
    }
}

fn adapt_method(method: &mut syn::ImplItemFn, attrs: &[syn::Attribute]) -> Res<()> {
    for attr in attrs {
        // Flattened items may already be in scope. Only remove an exact,
        // explicitly listed import at the top level of this method.
        if attr.path().is_ident("flux_omit_import") {
            let path = attr
                .parse_args::<syn::UseTree>()
                .map_err(|e| e.to_string())?;
            let len = method.block.stmts.len();
            method.block.stmts.retain(|s|!matches!(s,syn::Stmt::Item(Item::Use(u)) if u.tree==path && u.attrs.is_empty() && u.leading_colon.is_none()));
            if method.block.stmts.len() + 1 != len {
                return Err(format!(
                    "expected exactly one matching import in {}",
                    method.sig.ident
                ));
            }
            continue;
        }
        if !attr.path().is_ident("flux_pattern") {
            return Err("unknown attribute on method selection".into());
        }
        let mut change = attr
            .parse_args_with(|args: ParseStream| {
                let original = syn::Pat::parse_single(args)?;
                args.parse::<Token![=>]>()?;
                Ok(Pattern {
                    original,
                    replacement: syn::Pat::parse_single(args)?,
                    matches: 0,
                })
            })
            .map_err(|e| e.to_string())?;
        change.visit_block_mut(&mut method.block);
        if change.matches != 1 {
            return Err(format!(
                "expected exactly one matching pattern in {}",
                method.sig.ident
            ));
        }
    }
    Ok(())
}

fn simple(path: &syn::Path) -> Res<&Ident> {
    path.get_ident()
        .ok_or_else(|| "expected an unqualified item name".into())
}

fn lower_stack(s: &mut syn::ItemStruct) -> bool {
    let mut inline_stack = false;
    for field in &mut s.fields {
        if matches!(field.vis, syn::Visibility::Inherited)
            && let Some(Type::Array(array)) = crate::storage::wrapped(&field.ty, "SmallVec")
            && matches!(&array.len,syn::Expr::Lit(l) if matches!(l.lit,syn::Lit::Int(_)))
        {
            let elem = &array.elem;
            field.ty = syn::parse_quote!(Vec<#elem>);
            inline_stack = true;
        }
    }
    inline_stack
}

// Flatten a reviewed file into the adapter's namespace. The adapter supplies
// child modules. Keep inherent implementations intact
// except for methods already selected for checked edits from this same file.
fn select_file(
    items: &[Item],
    directive: &syn::ItemMacro,
    selection: &Selection,
    edits: &[Selection],
) -> Res<Vec<Item>> {
    let mut out = Vec::new();
    let mut traits = vec![false; selection.names.len()];
    let mut records = 0;
    let import: Item = syn::parse_quote!(
        use smallvec::SmallVec;
    );
    let smallvec = items.contains(&import);
    let fmt = items.contains(&syn::parse_quote!(
        use std::fmt;
    ));
    let debug: syn::Path = syn::parse_quote!(std::fmt::Debug);
    let short_debug: syn::Path = syn::parse_quote!(fmt::Debug);
    let mut inline_stack = false;
    for item in items {
        let mut copy = item.clone();
        match &mut copy {
            Item::Use(u)
                if u.attrs.is_empty()
                    && matches!(u.vis, syn::Visibility::Inherited)
                    && matches!(&u.tree,syn::UseTree::Path(p) if p.ident=="std" || p.ident=="core") =>
                {}
            Item::Mod(_) | Item::Use(_) | Item::ExternCrate(_) => continue,
            Item::Struct(s) => {
                records += 1;
                adapt_struct(s, &directive.attrs)?;
                if smallvec {
                    inline_stack |= lower_stack(s);
                }
            }
            Item::Enum(e) => e.attrs.extend(
                directive
                    .attrs
                    .iter()
                    .filter(|a| !a.path().is_ident("flux_field"))
                    .cloned(),
            ),
            Item::Impl(block) => {
                if let Some((_, path, _)) = &block.trait_ {
                    if let Some(i) = selection.names.iter().position(|p| p == path) {
                        traits[i] = true;
                    } else if !path.segments.last().is_some_and(|s| s.ident == "Drop")
                        && *path != debug
                        && !(fmt && *path == short_debug)
                    {
                        continue;
                    }
                } else if let Type::Path(ty) = &*block.self_ty
                    && ty.path.segments.len() == 1
                {
                    let name = &ty.path.segments[0].ident;
                    for edit in edits.iter().filter(|e| {
                        e.path == selection.path
                            && e.names.first().is_some_and(|p| p.is_ident(name))
                    }) {
                        block.items.retain(|i| !matches!(i, ImplItem::Fn(f) if edit.names[1..].iter().any(|p|p.is_ident(&f.sig.ident))));
                    }
                }
            }
            Item::Fn(_) | Item::Type(_) | Item::Const(_) | Item::Static(_) => {}
            _ => return Err("unsupported top-level item in flux_file".into()),
        }
        out.push(copy);
    }
    if inline_stack {
        // Use the same resizable sequence for direct constructors. A
        // SmallVec-only operation must still fail during type checking.
        out.push(syn::parse_quote!(
            use std::vec::Vec as SmallVec;
        ));
    }
    if records != 1
        && directive
            .attrs
            .iter()
            .any(|a| a.path().is_ident("flux_field"))
    {
        return Err("flux_field requires exactly one struct".into());
    }
    if let Some(i) = traits.iter().position(|found| !*found) {
        return Err(format!(
            "missing requested trait {}",
            selection.names[i].segments.last().unwrap().ident
        ));
    }
    Ok(out)
}

fn select(items: &[Item], directive: &syn::ItemMacro, selection: &Selection) -> Res<Vec<Item>> {
    if selection.names.is_empty() {
        return Err("expected at least one selected item".into());
    }
    let mut out = Vec::new();
    if directive.mac.path.is_ident("flux_items") {
        for path in &selection.names {
            let name = simple(path)?;
            let mut item = unique(
                items.iter().filter(|i| match i {
                    Item::Fn(x) => x.sig.ident == *name,
                    Item::Struct(x) => x.ident == *name,
                    Item::Enum(x) => x.ident == *name,
                    Item::Type(x) => x.ident == *name,
                    Item::Const(x) => x.ident == *name,
                    _ => false,
                }),
                name,
            )?
            .clone();
            if !matches!(item, Item::Struct(_))
                && directive
                    .attrs
                    .iter()
                    .any(|a| a.path().is_ident("flux_field"))
            {
                return Err(format!("expected a struct for flux_field on {name}"));
            }
            match &mut item {
                Item::Struct(t) => adapt_struct(t, &directive.attrs)?,
                Item::Enum(t) => t.attrs.extend_from_slice(&directive.attrs),
                _ if !directive.attrs.is_empty() => {
                    return Err(format!("unexpected attributes on {name}"));
                }
                _ => {}
            }
            out.push(item);
        }
        return Ok(out);
    }
    let Some((name, members)) = selection.names.split_first() else {
        return Err("expected a type".into());
    };
    let name = simple(name)?;
    if directive.mac.path.is_ident("flux_impl") {
        if !directive.attrs.is_empty() {
            return Err("unexpected attribute on implementation selection".into());
        }
        // Every exception must still exist and be unambiguous in the
        // locked source. Preserve all other members and impl attributes.
        for member in members {
            method(items, name, simple(member)?)?;
        }
        for block in implementations(items, name).filter(|b| b.trait_.is_none()) {
            let mut selected = block.clone();
            selected.items.retain(|item| {
                !matches!(item, ImplItem::Fn(f)
                if members.iter().any(|path| path.is_ident(&f.sig.ident)))
            });
            if !selected.items.is_empty() {
                out.push(Item::Impl(selected));
            }
        }
        if out.is_empty() {
            return Err(format!("empty implementation for {name}"));
        }
        return Ok(out);
    }
    if members.is_empty() {
        return Err(format!("empty selection for {name}"));
    }
    if directive.mac.path.is_ident("flux_methods") {
        // Retain the impl's own generic parameters and where clause.
        let mut groups: Vec<(&ItemImpl, ItemImpl)> = Vec::new();
        for path in members {
            let member = simple(path)?;
            let (owner, f) = method(items, name, member)?;
            let idx = if let Some(i) = groups.iter().position(|(b, _)| std::ptr::eq(*b, owner)) {
                i
            } else {
                let mut selected = owner.clone();
                selected.items.clear();
                groups.push((owner, selected));
                groups.len() - 1
            };
            let mut selected = f.clone();
            adapt_method(&mut selected, &directive.attrs)?;
            groups[idx].1.items.push(ImplItem::Fn(selected));
        }
        out.extend(groups.into_iter().map(|(_, block)| Item::Impl(block)));
    } else if directive.mac.path.is_ident("flux_traits") {
        if !directive.attrs.is_empty() {
            return Err("unexpected attribute on trait selection".into());
        }
        for member in members {
            let item = unique(
                implementations(items, name)
                    .filter(|b| b.trait_.as_ref().is_some_and(|(_, p, _)| p == member)),
                &member.segments.last().unwrap().ident,
            )?;
            out.push(Item::Impl(item.clone()));
        }
    } else {
        return Err("unknown sidecar directive".into());
    }
    Ok(out)
}

// A selected wrapper may name its private representation directly in a
// field. Look in the defining file, even if two files use the same module
// name. Delay inference until all parent types and constants are available.
fn private_storage(
    sources: &Sources,
    selected: &[(PathBuf, usize)],
    output: &mut Vec<Item>,
) -> Res<()> {
    let mut aliases = BTreeMap::<Ident, Vec<Ident>>::new();
    let mut owners = BTreeMap::new();
    for (path, index) in selected {
        let items = &sources.files[path].items;
        let Item::Struct(record) = &output[*index] else {
            unreachable!()
        };
        let fields = record.fields.clone();
        for field in &fields {
            let Type::Path(ty) = &field.ty else { continue };
            if ty.qself.is_some()
                || ty.path.leading_colon.is_some()
                || ty.path.segments.len() != 2
                || ty.path.segments.iter().any(|s| !s.arguments.is_empty())
            {
                continue;
            }
            let module = &ty.path.segments[0].ident;
            let storage = &ty.path.segments[1].ident;
            if !items
                .iter()
                .any(|item| matches!(item,Item::Mod(m) if m.ident==*module && m.content.is_some()))
                || output
                    .iter()
                    .any(|item| matches!(item,Item::Mod(m) if m.ident==*module))
            {
                continue;
            }
            let body = nested(items, &[syn::parse_quote!(#module)])?;
            if !body
                .iter()
                .any(|item| matches!(item,Item::Struct(s) if s.ident==*storage))
            {
                continue;
            }
            if items.iter().any(|i| matches!(i, Item::Macro(_))) {
                return Err(format!(
                    "cannot infer storage across macros in {}",
                    path.display()
                ));
            }
            let names = aliases.entry(module.clone()).or_default();
            if let Some(prev) = owners.insert(storage.clone(), (path, module.clone())) {
                if prev != (path, module.clone()) {
                    return Err(format!("ambiguous inferred storage type {storage}"));
                }
                continue;
            }
            let lowered = crate::storage::lower(body, storage, output)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            output.extend(lowered);
            names.push(storage.clone());
        }
    }
    for (module, names) in aliases {
        output.push(syn::parse_quote!(mod #module {pub(super) use super::{#(#names),*};}));
    }
    Ok(())
}

// Method-local uses of the original crate root must refer to the linked
// library, even when another package has a module with the same name.
// Keep local bindings intact. Only collapse a path for a selected type.
fn rebase_imports(items: &mut [Item], files: &[(String, std::ops::Range<usize>)]) {
    let modules: Vec<_> = items
        .iter()
        .filter_map(|item| match item {
            Item::Mod(m) => Some(m.ident.clone()),
            _ => None,
        })
        .collect();
    let mut names = Vec::new();
    for (path, range) in files {
        let path = Path::new(path);
        if path.components().count() != 1 {
            continue;
        }
        let Some(module) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        for item in &items[range.clone()] {
            let name = match item {
                Item::Struct(s) => &s.ident,
                Item::Enum(e) => &e.ident,
                _ => continue,
            };
            names.push((module, name.clone()));
        }
    }
    for (_, range) in files {
        for item in &mut items[range.clone()] {
            let Item::Impl(block) = item else { continue };
            for method in &mut block.items {
                let ImplItem::Fn(f) = method else { continue };
                for stmt in &mut f.block.stmts {
                    let syn::Stmt::Item(Item::Use(u)) = stmt else {
                        continue;
                    };
                    if !u.attrs.is_empty() || u.leading_colon.is_some() {
                        continue;
                    }
                    let UseTree::Path(root) = &mut u.tree else {
                        continue;
                    };
                    if root.ident != "crate" {
                        continue;
                    }
                    let UseTree::Path(module) = &*root.tree else {
                        continue;
                    };
                    if !modules.contains(&module.ident) {
                        let UseTree::Name(n) = &*module.tree else {
                            continue;
                        };
                        if !names
                            .iter()
                            .any(|(m, id)| module.ident == *m && *id == n.ident)
                        {
                            continue;
                        }
                        root.tree = module.tree.clone();
                    }
                    root.ident = Ident::new("self", root.ident.span());
                }
            }
        }
    }
}

fn configuration<'a>(lib: &Path, graph: &'a crate::link::Graph) -> Res<(&'a [String], bool)> {
    let key = lib.to_str().ok_or("invalid package path")?;
    let features = graph
        .features
        .get(key)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let union = graph
        .edges
        .get(key)
        .and_then(|edges| edges.get("smallvec"))
        .and_then(|dep| graph.features.get(dep))
        .is_some_and(|flags| flags.iter().any(|f| f == "union"));
    Ok((features, union))
}

pub fn module_tree(lib: &Path, graph: &crate::link::Graph) -> Res {
    let (features, union) = configuration(lib, graph)?;
    if let Some(path) = graph.references.get(lib) {
        return automatic::reference(lib, path)
            .map_err(|e| format!("{} ({}): {e}", lib.display(), path.display()));
    }
    automatic::expand(lib, features, union).map_err(|e| format!("{}: {e}", lib.display()))
}

pub fn expand(lib: &Path, adapter: &Path, graph: &crate::link::Graph) -> Res {
    let (features, union) = configuration(lib, graph)?;
    let root = lib.parent().ok_or("missing package source directory")?;
    let mut output = read(adapter)?;
    let mut sources = Sources::default();
    let mut wrappers = Vec::new();
    let mut flattened = Vec::new();
    let mut edits = Vec::new();
    for item in &output.items {
        if let Item::Macro(m) = item
            && m.mac.path.is_ident("flux_methods")
        {
            edits.push(m.mac.parse_body::<Selection>().map_err(|e| e.to_string())?);
        }
    }
    for mut item in std::mem::take(&mut output.items) {
        if let Item::Macro(m) = &item
            && m.mac
                .path
                .get_ident()
                .is_some_and(|n| n.to_string().starts_with("flux_"))
        {
            let selection = m.mac.parse_body::<Selection>().map_err(|e| e.to_string())?;
            let items = sources.items(root, &selection)?;
            if m.mac.path.is_ident("flux_storage") {
                if !m.attrs.is_empty() || items.iter().any(|i| matches!(i, Item::Macro(_))) {
                    return Err(
                        "storage analysis requires explicit items without macros or attributes"
                            .into(),
                    );
                }
                let Some((ty, modules)) = selection.names.split_last() else {
                    return Err("expected storage type".into());
                };
                let lowered =
                    crate::storage::lower(nested(items, modules)?, simple(ty)?, &output.items)
                        .map_err(|e| format!("{}: {e}", selection.path))?;
                output.items.extend(lowered);
                continue;
            }
            let mut selected = if m.mac.path.is_ident("flux_file") {
                select_file(items, m, &selection, &edits)
            } else {
                select(items, m, &selection)
            }
            .map_err(|e| format!("{}: {e}", selection.path))?;
            if m.mac.path.is_ident("flux_file") {
                selected
                    .retain(|item| !matches!(item, Item::Use(_)) || !output.items.contains(item));
                flattened.push((
                    selection.path.clone(),
                    output.items.len()..output.items.len() + selected.len(),
                ));
            }
            for item in selected {
                if matches!(item, Item::Struct(_)) {
                    wrappers.push((root.join(&selection.path), output.items.len()));
                }
                output.items.push(item);
            }
            continue;
        }
        if let Item::Impl(block) = &mut item
            && let Some(index) = block
                .attrs
                .iter()
                .position(|a| a.path().is_ident("flux_replace"))
        {
            let selection = block
                .attrs
                .remove(index)
                .parse_args::<Selection>()
                .map_err(|e| e.to_string())?;
            let items = sources.items(root, &selection)?;
            check_replacements(items, &selection.names, block)
                .map_err(|e| format!("{}: {e}", selection.path))?;
        }
        output.items.push(item);
    }
    rebase_imports(&mut output.items, &flattened);
    layout::infer(&sources, &mut output.items, features, union)?;
    private_storage(&sources, &wrappers, &mut output.items)?;
    Ok(prettyplease::unparse(&output))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flattened_files_preserve_imports_and_manual_debug() {
        let root = std::env::temp_dir().join(format!("flux-imports-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let lib = root.join("lib.rs");
        let adapter = root.join("adapter.rs");
        fs::write(&lib,r#"
            use std::ops::Bound;
            use std::fmt;
            struct Data;
            impl fmt::Debug for Data{fn fmt(&self,f:&mut fmt::Formatter)->fmt::Result{write!(f,"custom")}}
            impl other::Debug for Data{}
            impl Data {fn step(){
                use crate::kinds::State;
                use crate::values::{a,b};
                use crate::missing::State;
                use crate::kinds::Alias;
            }}
        "#).unwrap();
        fs::write(
            root.join("kinds.rs"),
            "use std::ops::Bound; enum State { Empty }",
        )
        .unwrap();
        fs::write(
            &adapter,
            r#"flux_file!("lib.rs"); mod values; flux_file!("kinds.rs");"#,
        )
        .unwrap();
        let text = expand(&lib, &adapter, &Default::default()).unwrap();
        assert_eq!(text.matches("use std::ops::Bound;").count(), 1);
        assert!(
            text.contains("impl fmt::Debug")
                && text.contains("custom")
                && !text.contains("other::Debug")
        );
        assert!(text.contains("use self::State;") && text.contains("use self::values::{a, b};"));
        assert!(
            text.contains("use crate::missing::State;")
                && text.contains("use crate::kinds::Alias;")
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn file_selection_keeps_checked_edits_and_required_traits() {
        let root = std::env::temp_dir().join(format!("flux-file-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let lib = root.join("lib.rs");
        let adapter = root.join("adapter.rs");
        let src = r#"
            use super::helpers;
            mod private;
            struct Buffer<T> { value:T }
            struct Cursor;
            impl<T:Copy> Buffer<T> {
                fn read(&self)->T {use crate::helpers::Value; self.value}
                fn second(&self)->T {self.read()}
            }
            impl Read for Cursor {}
            impl<T> Read for Buffer<T> {}
            impl<T> Drop for Buffer<T> {fn drop(&mut self) {}}
            impl<T> Ignore for Buffer<T> {}
            pub unsafe fn unused(){}
        "#;
        fs::write(&lib, src).unwrap();
        let desc = r#"
            flux_file!("lib.rs", Read);
            #[flux_omit_import(crate::helpers::Value)]
            flux_methods!("lib.rs",Buffer,read);
        "#;
        fs::write(&adapter, desc).unwrap();
        let text = expand(&lib, &adapter, &Default::default()).unwrap();
        assert_eq!(text.matches("fn read(").count(), 1);
        assert_eq!(text.matches("Read for").count(), 2);
        assert!(text.contains("Drop for") && text.contains("fn second("));
        assert!(text.contains("unsafe fn unused"));
        assert!(
            !text.contains("Ignore") && !text.contains("helpers") && !text.contains("mod private")
        );
        for (edited, reason) in [
            (
                src.replace("Read for", "Renamed for"),
                "missing requested trait",
            ),
            (
                src.replace("helpers::Value", "helpers::Item"),
                "matching import",
            ),
            (format!("{src} generate!();"), "unsupported top-level"),
        ] {
            fs::write(&lib, edited).unwrap();
            assert!(
                expand(&lib, &adapter, &Default::default())
                    .unwrap_err()
                    .contains(reason)
            );
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn selecting_inherent_methods_preserves_bounds_and_checks_each_exclusion() {
        let items = [
            syn::parse_quote!(
                impl<T: Copy> Data<T> {
                    fn head(&self) -> T {
                        self.0
                    }
                    fn skip() {}
                }
            ),
            syn::parse_quote!(
                impl<T> Clone for Data<T> {
                    fn clone(&self) -> Self {
                        unreachable!()
                    }
                }
            ),
        ];
        let directive = syn::parse_quote!(flux_impl!("input.rs", Data, skip););
        let mut selection = syn::parse_str::<Selection>(r#""input.rs", Data, skip"#).unwrap();
        let out = select(&items, &directive, &selection).unwrap();
        let expected: Item = syn::parse_quote!(
            impl<T: Copy> Data<T> {
                fn head(&self) -> T {
                    self.0
                }
            }
        );
        assert!(out == [expected]);
        selection.names[1] = syn::parse_quote!(missing);
        assert!(select(&items, &directive, &selection).is_err());
    }

    #[test]
    fn replacement_checks_the_type_arguments_and_impl_bounds() {
        let original: Item = syn::parse_quote! {
            impl<'a, T: Copy> Cursor<'a, T> { fn peek(&self) -> T { self.data[0] } }
        };
        let items = [original];
        let mut replacement: ItemImpl = syn::parse_quote! {
            impl<'a, T: Copy> Cursor<'a, T> { fn peek(&self) -> T { self.first } }
        };
        check_replacements(&items, &[], &replacement).unwrap();
        replacement.self_ty = syn::parse_quote!(Cursor<'static, T>);
        assert!(check_replacements(&items, &[], &replacement).is_err());
        replacement.self_ty = syn::parse_quote!(Cursor<'a, T>);
        replacement.generics = syn::parse_quote!(<'a, T>);
        assert!(check_replacements(&items, &[], &replacement).is_err());
    }

    #[test]
    fn sidecar_matches_only_the_reviewed_storage_and_methods() {
        let root = std::env::temp_dir().join(format!("flux-adapters-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let lib = root.join("lib.rs");
        let adapter = root.join("bindings.rs");
        let src = r#"
            struct Buffer { slots: [u32; 8] }
            impl Buffer {
                fn first(&self) -> u32 { unsafe { *self.slots.get_unchecked(0) } }
                fn push(&mut self, item:u32){use crate::helpers::Value;let mut pair=(0,item);let (x, ref mut y)=&mut pair;*y+=*x;self.slots[0]=*y;}
            }
        "#;
        fs::write(
            &adapter,
            r#"
            #[flux_field(slots, [u32; 8] => Vec<u32>)]
            flux_items!("lib.rs", Buffer);
            #[flux_replace("lib.rs")]
            impl Buffer {fn first(&self)->u32 {self.slots[0]}}
            #[flux_omit_import(crate::helpers::Value)]
            #[flux_pattern((x, ref mut y) => (x, y))]
            flux_methods!("lib.rs",Buffer,push);
        "#,
        )
        .unwrap();
        fs::write(&lib, src).unwrap();
        let generated = expand(&lib, &adapter, &Default::default()).unwrap();
        assert!(generated.contains("slots: Vec<u32>"));
        assert!(!generated.contains("unsafe"));
        assert!(generated.contains("let (x, y)"));
        for (old, new, reason) in [
            ("[u32; 8]", "[u32; 9]", "field type"),
            ("fn first", "unsafe fn first", "signature"),
            ("&self", "&mut self", "signature"),
            ("-> u32", "-> u64", "signature"),
            ("helpers", "internal", "matching import"),
            ("ref mut y", "ref y", "matching pattern"),
            ("fn push", "fn append", "missing upstream"),
            ("fn push", "fn push(){} fn push", "ambiguous"),
        ] {
            fs::write(&lib, src.replace(old, new)).unwrap();
            let error = expand(&lib, &adapter, &Default::default()).unwrap_err();
            assert!(error.contains(reason), "{error}");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
