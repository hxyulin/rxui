//! Discover self-contained reference functions with a documented public contract.
use super::super::{Res, read, signature, unique};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use syn::{
    Expr, FnArg, Ident, Item, ItemFn, ItemMod, Lit, Meta, Pat, ReturnType, UseTree, Visibility,
    parse_quote,
};

// Only search declared unit-test helpers for the module that owns the public
// exports. Missing evidence is an error for packages that opt into this mode.
pub(in crate::sidecar) fn discover(lib: &Path, package: &Path) -> Res {
    let package = package
        .canonicalize()
        .map_err(|e| format!("{}: {e}", package.display()))?;
    let lib = checked_path(lib, &package)?;
    let dir = lib.parent().ok_or("missing package source directory")?;
    let root = read(&lib)?;
    let test: syn::Attribute = parse_quote!(#[cfg(test)]);
    let mut test_roots = root.items.iter().filter_map(|item| match item {
        Item::Mod(m) if m.attrs.contains(&test) => Some(m),
        _ => None,
    });
    let tests = test_roots.next().ok_or("missing unit-test module")?;
    if test_roots.next().is_some() {
        return Err("ambiguous unit-test modules".into());
    }
    let test_items = module_items(tests, dir, &package, Some(&test))?;
    let test_dir = dir.join(tests.ident.to_string());
    let mut reference: Option<(PathBuf, syn::File)> = None;
    for (owner, names) in exports(&root.items)? {
        if !test_items
            .iter()
            .any(|item| matches!(item, Item::Mod(m) if m.ident == owner))
        {
            continue;
        }
        let api = module_items(named_module(&root.items, &owner)?, dir, &package, None)?;
        let contracts = contracts(&api, &names)?;
        if contracts.is_empty() {
            continue;
        }
        let suite = module_items(
            named_module(&test_items, &owner)?,
            &test_dir,
            &package,
            None,
        )?;
        let suite_dir = test_dir.join(owner.to_string());
        for item in suite {
            let Item::Mod(helper) = item else { continue };
            if helper.content.is_some()
                || !helper
                    .attrs
                    .iter()
                    .all(|a| a.path().is_ident("macro_use") || a.path().is_ident("doc"))
            {
                continue;
            }
            let path = crate::link::child(&suite_dir, &helper.ident.to_string())?;
            if let Some(file) = candidate(read(&checked_path(&path, &package)?)?, &contracts) {
                if let Some((prev, _)) = &reference {
                    return Err(format!(
                        "ambiguous portable references: {} and {}",
                        prev.display(),
                        path.display()
                    ));
                }
                reference = Some((path, file));
            }
        }
    }
    let (_, file) = reference.ok_or("no portable reference matches the documented public API")?;
    Ok(prettyplease::unparse(&file))
}

fn checked_path(path: &Path, package: &Path) -> Res<PathBuf> {
    let path = path
        .canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if !path.starts_with(package) {
        return Err(format!(
            "reference discovery escaped package: {}",
            path.display()
        ));
    }
    Ok(path)
}

fn named_module<'a>(items: &'a [Item], name: &Ident) -> Res<&'a ItemMod> {
    unique(
        items.iter().filter_map(|item| match item {
            Item::Mod(m) if m.ident == *name => Some(m),
            _ => None,
        }),
        name,
    )
}

fn module_items(
    m: &ItemMod,
    dir: &Path,
    package: &Path,
    gate: Option<&syn::Attribute>,
) -> Res<Vec<Item>> {
    if m.attrs
        .iter()
        .any(|a| Some(a) != gate && !a.path().is_ident("doc") && !a.path().is_ident("macro_use"))
    {
        return Err(format!("unsupported attributes on module {}", m.ident));
    }
    if let Some((_, items)) = &m.content {
        return Ok(items.clone());
    }
    let path = crate::link::child(dir, &m.ident.to_string())?;
    let file = read(&checked_path(&path, package)?)?;
    if !file.attrs.is_empty() {
        return Err(format!(
            "unsupported inner attributes in {}",
            path.display()
        ));
    }
    Ok(file.items)
}

fn exports(items: &[Item]) -> Res<BTreeMap<Ident, Vec<Ident>>> {
    let mut modules = BTreeMap::<_, Vec<_>>::new();
    let mut exported = std::collections::BTreeSet::new();
    for item in items {
        let Item::Use(u) = item else { continue };
        if !matches!(u.vis, Visibility::Public(_))
            || !u.attrs.is_empty()
            || u.leading_colon.is_some()
        {
            continue;
        }
        let UseTree::Path(base) = &u.tree else {
            continue;
        };
        let UseTree::Path(owner) = &*base.tree else {
            continue;
        };
        if base.ident != "crate" {
            continue;
        }
        let entries = match &*owner.tree {
            UseTree::Group(group) => group.items.iter().collect::<Vec<_>>(),
            name => vec![name],
        };
        for entry in entries {
            let UseTree::Name(name) = entry else { continue };
            if !exported.insert(name.ident.clone()) {
                return Err(format!("ambiguous public export {}", name.ident));
            }
            modules
                .entry(owner.ident.clone())
                .or_default()
                .push(name.ident.clone());
        }
    }
    Ok(modules)
}

fn contracts<'a>(api: &'a [Item], names: &[Ident]) -> Res<BTreeMap<Ident, (&'a ItemFn, Expr)>> {
    let mut contracts = BTreeMap::new();
    for name in names {
        let mut functions = api.iter().filter_map(|item| match item {
            Item::Fn(f) if f.sig.ident == *name => Some(f),
            _ => None,
        });
        let Some(f) = functions.next() else { continue };
        if functions.next().is_some() {
            return Err(format!("ambiguous production function {name}"));
        }
        let docs = f.attrs.iter().filter_map(|attr| match &attr.meta {
            Meta::NameValue(meta) if meta.path.is_ident("doc") => match &meta.value {
                Expr::Lit(lit) => match &lit.lit {
                    Lit::Str(text) => Some(text.value()),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        });
        let prose = docs
            .take_while(|line| {
                let line = line.trim_start();
                !line.starts_with('#') && !line.starts_with("```")
            })
            .map(|line| line.trim().to_owned())
            .collect::<Vec<_>>()
            .join(" ");
        let Some((_, claim)) = prose.split_once("While this is semantically the same as ") else {
            continue;
        };
        if !matches!(f.vis, Visibility::Public(_))
            || !f
                .attrs
                .iter()
                .all(|a| a.path().is_ident("doc") || a.path().is_ident("inline"))
        {
            return Err(format!("expected an unconditional public function {name}"));
        }
        let expression = claim
            .trim_start()
            .trim_start_matches("something like ")
            .strip_prefix('\x60')
            .and_then(|code| code.split_once('\x60'))
            .and_then(|(code, _)| syn::parse_str::<Expr>(code).ok());
        let expected = expression
            .and_then(|expr| slice_predicate(f, &expr))
            .ok_or_else(|| format!("unsupported documented reference for {name}"))?;
        contracts.insert(name.clone(), (f, expected));
    }
    Ok(contracts)
}

// Compare the documented expression with the candidate after replacing
// parameter names by their positions. Both scopes must be closed. In
// particular, a helper cannot call a different function or capture a name.
fn slice_predicate(f: &ItemFn, expr: &Expr) -> Option<Expr> {
    let sig = &f.sig;
    if sig.unsafety.is_some()
        || sig.asyncness.is_some()
        || sig.constness.is_some()
        || sig.abi.is_some()
        || sig.variadic.is_some()
        || sig.generics != syn::Generics::default()
    {
        return None;
    }
    let args = sig
        .inputs
        .iter()
        .map(|arg| {
            let FnArg::Typed(arg) = arg else { return None };
            let Pat::Ident(binding) = arg.pat.as_ref() else {
                return None;
            };
            (arg.attrs.is_empty()
                && binding.attrs.is_empty()
                && binding.by_ref.is_none()
                && binding.mutability.is_none()
                && binding.subpat.is_none())
            .then_some((&binding.ident, arg.ty.as_ref()))
        })
        .collect::<Option<Vec<_>>>()?;
    let ((slice, ty), params) = args.split_last()?;
    let syn::Type::Reference(reference) = ty else {
        return None;
    };
    let syn::Type::Slice(elements) = reference.elem.as_ref() else {
        return None;
    };
    let syn::Type::Path(element) = elements.elem.as_ref() else {
        return None;
    };
    if slice.to_string().starts_with("r#")
        || reference.mutability.is_some()
        || element.qself.is_some()
        || !matches!(
            element.path.get_ident()?.to_string().as_str(),
            "u8" | "u16" | "u32" | "i8" | "i16" | "i32" | "char" | "bool"
        )
        || params.iter().any(|(_, t)| *t != elements.elem.as_ref())
    {
        return None;
    }
    let Expr::MethodCall(call) = expr else {
        return None;
    };
    let method = &call.method;
    let result: ReturnType = match method.to_string().as_str() {
        "position" | "rposition" => parse_quote!(-> Option<usize>),
        "all" | "any" => parse_quote!(-> bool),
        _ => return None,
    };
    let Expr::Closure(closure) = call.args.first()? else {
        return None;
    };
    let Pat::Reference(pat) = closure.inputs.first()? else {
        return None;
    };
    let Pat::Ident(binding) = pat.pat.as_ref() else {
        return None;
    };
    let item = &binding.ident;
    let predicate = &closure.body;
    let expected: Expr = parse_quote!(#slice.iter().#method(|&#item| #predicate));
    if sig.output != result || *expr != expected {
        return None;
    }
    let mut names = BTreeMap::new();
    for (i, name) in params
        .iter()
        .map(|(name, _)| *name)
        .chain([item])
        .enumerate()
    {
        if name.to_string().starts_with("r#") || name == *slice || names.insert(name, i).is_some() {
            return None;
        }
    }
    let mut normalized = predicate.clone();
    normalize(&mut normalized, &names)?;
    Some(parse_quote!(#method(#normalized)))
}

fn normalize(expr: &mut Expr, names: &BTreeMap<&Ident, usize>) -> Option<()> {
    use syn::BinOp::*;
    match expr {
        Expr::Binary(e)
            if e.attrs.is_empty()
                && matches!(
                    e.op,
                    And(_) | Or(_) | Eq(_) | Ne(_) | Lt(_) | Gt(_) | Le(_) | Ge(_)
                ) =>
        {
            normalize(&mut e.left, names)?;
            normalize(&mut e.right, names)
        }
        Expr::Path(p) if p.attrs.is_empty() && p.qself.is_none() => {
            let index = *names.get(p.path.get_ident()?)?;
            *expr = parse_quote!(#index);
            Some(())
        }
        _ => None,
    }
}

fn candidate(
    mut file: syn::File,
    contracts: &BTreeMap<Ident, (&ItemFn, Expr)>,
) -> Option<syn::File> {
    if !file.attrs.is_empty() || file.items.len() != contracts.len() {
        return None;
    }
    let mut seen = std::collections::BTreeSet::new();
    for item in &mut file.items {
        let Item::Fn(f) = item else { return None };
        let (original, expected) = contracts.get(&f.sig.ident)?;
        let [syn::Stmt::Expr(expr, None)] = f.block.stmts.as_slice() else {
            return None;
        };
        if !seen.insert(f.sig.ident.clone())
            || !f.attrs.is_empty()
            || signature(f.sig.clone()) != signature(original.sig.clone())
            || slice_predicate(f, expr).as_ref() != Some(expected)
        {
            return None;
        }
        f.vis = original.vis.clone();
    }
    Some(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn multiple_needles() {
        let f: ItemFn = parse_quote!(
            fn read(a: u8, b: u8, c: u8, s: &[u8]) -> Option<usize> {
                s.iter().rposition(|&x| x == a || x == b || x == c)
            }
        );
        let [syn::Stmt::Expr(expr, None)] = f.block.stmts.as_slice() else {
            panic!("expected the search expression");
        };
        let reference = slice_predicate(&f, expr).unwrap();
        let swapped = parse_quote!(s.iter().rposition(|&x| x == b || x == a || x == c));
        assert_ne!(slice_predicate(&f, &swapped).unwrap(), reference);
        let other = parse_quote!(s.iter().rposition(|&x| external(x)));
        assert!(slice_predicate(&f, &other).is_none());
    }

    #[test]
    fn compares_typed_slice_predicates_by_binding_position() {
        let api = parse_quote!(
            fn inside(lo: u16, hi: u16, data: &[u16]) -> bool {
                todo!()
            }
        );
        let helper = parse_quote!(
            fn inside(a: u16, b: u16, words: &[u16]) -> bool {
                todo!()
            }
        );
        let claimed = parse_quote!(data.iter().all(|&v| v >= lo && v < hi));
        let matched = parse_quote!(words.iter().all(|&w| w >= a && w < b));
        let different = parse_quote!(words.iter().any(|&w| w >= a && w < b));
        let contract = slice_predicate(&api, &claimed).unwrap();
        assert_eq!(slice_predicate(&helper, &matched).unwrap(), contract);
        assert_ne!(slice_predicate(&helper, &different).unwrap(), contract);
    }

    #[test]
    fn discovers_only_a_unique_helper_with_the_documented_signature_and_body() {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                fs::remove_dir_all(&self.0).expect("remove reference discovery fixture");
            }
        }
        let root = std::env::temp_dir().join(format!("flux-reference-{}", std::process::id()));
        fs::create_dir(&root).expect("create reference discovery fixture");
        let root = Scratch(root);
        let pkg = &root.0;
        let lib = pkg.join("lib.rs");
        let api = pkg.join("api.rs");
        let suite = pkg.join("checks/api.rs");
        let helper = pkg.join("checks/api/renamed.rs");
        fs::create_dir_all(helper.parent().unwrap()).unwrap();
        let library = "pub use crate::api::find; mod api; #[cfg(test)] mod checks { mod api; }";
        let production = r#"
            /// While this is semantically the same as something like
            /// `data.iter().position(|&b| b == needle)`, this uses native code.
            pub fn find(needle: u8, data: &[u8]) -> Option<usize> { todo!() }
        "#;
        let scalar = "pub(crate) fn find(n: u8, bytes: &[u8]) -> Option<usize> {
            bytes.iter().position(|&x| x == n)
        }";
        fs::write(&lib, library).unwrap();
        fs::write(&api, production).unwrap();
        fs::write(&suite, "mod renamed;").unwrap();
        fs::write(&helper, scalar).unwrap();
        fs::write(pkg.join("checks/api/unreachable.rs"), scalar).unwrap();
        let output = discover(&lib, pkg).unwrap();
        assert!(output.contains("pub fn find(n: u8, bytes: &[u8])"));
        assert!(output.contains("bytes.iter().position"));

        for invalid in [
            scalar.replace("n: u8", "n: u16"),
            scalar.replace("fn find", "unsafe fn find"),
            scalar.replace("position", "rposition"),
            scalar.replace("|&x| x == n", "|&n| n == n"),
            scalar.replace("|&x| x == n", "|&r#n| r#n == n"),
            format!("#[cfg(test)] {scalar}"),
            format!("{scalar}\npub fn unrelated() {{}}"),
        ] {
            fs::write(&helper, &invalid).unwrap();
            assert!(discover(&lib, pkg).is_err(), "{invalid}");
        }
        fs::write(&helper, scalar).unwrap();
        fs::write(
            &api,
            production.replace("semantically the same as", "for example"),
        )
        .unwrap();
        assert!(
            discover(&lib, pkg).is_err(),
            "signature alone is insufficient"
        );
        fs::write(&api, production).unwrap();
        fs::write(&lib, library.replace("pub use", "use")).unwrap();
        assert!(
            discover(&lib, pkg).is_err(),
            "the API must be publicly exported"
        );
        fs::write(&lib, library).unwrap();
        fs::write(&suite, "mod renamed; mod unreachable;").unwrap();
        assert!(
            discover(&lib, pkg)
                .unwrap_err()
                .contains("ambiguous portable references")
        );
    }
}
