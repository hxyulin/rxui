//! Resolve imports from a selected Cargo package. Follow facade re-exports
//! to the defining file without pulling unrelated modules into Flux.
use crate::{source::enabled_item, types::Res};
use flux_syntax::ast::{AstNode, Item, Use, UseTree};
use std::{
    collections::BTreeMap,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

/// Cargo library root -> local extern name -> dependency library root.
#[derive(Clone, Default)]
pub struct Graph {
    pub edges: BTreeMap<String, BTreeMap<String, String>>,
    /// Cargo roots linked as one module tree, with the original impls.
    pub module_trees: std::collections::BTreeSet<PathBuf>,
    pub references: BTreeMap<PathBuf, PathBuf>,
    pub sidecars: BTreeMap<PathBuf, PathBuf>,
    /// An unsupported adapter is reported only if the program imports it.
    pub registry: BTreeMap<PathBuf, Option<String>>,
    pub editions: BTreeMap<String, String>,
    pub features: BTreeMap<String, Vec<String>>,
}

#[derive(Default)]
pub struct Linker {
    pub graph: Graph,
    pub files: Vec<PathBuf>,
    pub strict: bool,
}

struct Import {
    path: Vec<String>,
    alias: Option<String>,
}

fn imports(item: Use<'_>) -> Vec<Import> {
    fn flatten(tree: UseTree<'_>, mut path: Vec<String>, out: &mut Vec<Import>) {
        if let Some(p) = tree.path() {
            path.extend(p.syntax().text().split("::").map(|s| s.trim().to_owned()));
        }
        if let Some(list) = tree.use_tree_list() {
            for child in list.use_trees() {
                flatten(child, path.clone(), out);
            }
            return;
        }
        if tree.star_token().is_some() {
            path.push("*".into());
        }
        if path.last().is_some_and(|s| s == "self") {
            path.pop();
        }
        let alias = tree
            .rename()
            .map(|r| r.name().map_or("_", |n| n.text()).to_owned());
        out.push(Import { path, alias });
    }
    let mut out = Vec::new();
    if let Some(tree) = item.use_tree() {
        flatten(tree, Vec::new(), &mut out);
    }
    out
}

pub fn bindings(item: Use<'_>) -> impl Iterator<Item = String> {
    imports(item)
        .into_iter()
        .filter_map(|i| i.alias.or_else(|| i.path.last().cloned()))
}

pub fn child(dir: &Path, name: &str) -> Res<PathBuf> {
    let flat = dir.join(format!("{name}.rs"));
    let nested = dir.join(name).join("mod.rs");
    if flat.exists() && nested.exists() {
        return Err(format!("ambiguous module {name}"));
    }
    Ok(if nested.exists() { nested } else { flat })
}

impl Linker {
    pub fn module_dir(&self, path: &Path) -> PathBuf {
        if self.graph.edges.is_empty()
            || path.ends_with("mod.rs")
            || path
                .to_str()
                .is_some_and(|p| self.graph.edges.contains_key(p))
        {
            path.parent().unwrap_or(Path::new(".")).to_owned()
        } else {
            path.with_extension("")
        }
    }

    pub fn features(&self, file: &Path) -> Option<&[String]> {
        let (root, _) = self.owner(file)?;
        self.graph.features.get(root).map(Vec::as_slice)
    }

    pub fn dependency(&self, file: &Path) -> Option<String> {
        if self.graph.sidecars.contains_key(file) || self.graph.module_trees.contains(file) {
            return Some(file.to_str()?.to_owned());
        }
        let (root, _) = self.owner(file)?;
        self.graph
            .registry
            .contains_key(Path::new(root))
            .then(|| root.clone())
    }

    pub(crate) fn owner(&self, file: &Path) -> Option<(&String, &BTreeMap<String, String>)> {
        self.graph
            .edges
            .iter()
            .filter(|(p, _)| {
                Path::new(p)
                    .parent()
                    .is_some_and(|dir| file.starts_with(dir))
            })
            .max_by_key(|(p, _)| Path::new(p).components().count())
    }

    pub fn register(&mut self, path: PathBuf) -> usize {
        self.files
            .iter()
            .position(|p| p == &path)
            .unwrap_or_else(|| {
                self.files.push(path);
                self.files.len() - 1
            })
    }

    // Rust 2018 permits qualified extern paths without a use declaration.
    pub fn qualify(&self, file: &Path, name: &str) -> Option<PathBuf> {
        let (root, deps) = self.owner(file)?;
        let dep = if name == "crate"
            && file != Path::new(root)
            && !self.graph.sidecars.contains_key(Path::new(root))
            && !self.graph.module_trees.contains(Path::new(root))
        {
            PathBuf::from(root)
        } else {
            PathBuf::from(deps.get(name)?)
        };
        self.graph.registry.contains_key(&dep).then_some(dep)
    }

    pub fn qualified_module(&self, root: &Path, module: &str, local: bool) -> Res<Option<PathBuf>> {
        let (file, member) = self.resolve(root, root, &[module.to_owned()], local, 0)?;
        Ok(member.is_none().then_some(file))
    }

    pub fn rewrite(&mut self, file: &Path, item: Use<'_>) -> Res<Option<String>> {
        let Some((root, deps)) = self.owner(file) else {
            return Ok(None);
        };
        if item.visibility().is_some() && !self.graph.registry.contains_key(Path::new(root)) {
            return Ok(None);
        }
        let mut resolved = Vec::new();

        for import in imports(item) {
            let Some((first, tail)) = import.path.split_first() else {
                return Ok(None);
            };
            let (lib, local) = if first == "crate" && file != Path::new(root) {
                (root, true)
            } else if let Some(dep) = deps.get(first) {
                (dep, false)
            } else {
                return Ok(None);
            };
            let (path, member) = self.resolve(Path::new(lib), Path::new(lib), tail, local, 0)?;
            let name = import
                .alias
                .as_ref()
                .unwrap_or(import.path.last().unwrap())
                .clone();
            resolved.push((path, member, name));
        }
        let mut out = String::new();
        for (path, member, name) in resolved {
            let index = self.register(path);
            if let Some(v) = item.visibility() {
                write!(out, "{} ", v.syntax().text()).unwrap();
            }
            write!(out, "use crate::__flux_dep{index}").unwrap();
            if let Some(member) = &member {
                write!(out, "::{member}").unwrap();
            }
            if name != "*" {
                write!(out, " as {name}").unwrap();
            } else if member.is_none() {
                out.push_str("::*");
            }
            out.push(';');
        }
        Ok(Some(out))
    }

    fn resolve(
        &self,
        lib: &Path,
        file: &Path,
        parts: &[String],
        local: bool,
        depth: usize,
    ) -> Res<(PathBuf, Option<String>)> {
        if let Some(Some(reason)) = self.graph.registry.get(file) {
            return Err(reason.clone());
        }
        if depth > 32 {
            return Err("cyclic or deeply nested Cargo re-export".into());
        }
        let Some((name, rest)) = parts.split_first() else {
            return Ok((file.into(), None));
        };
        if self.graph.module_trees.contains(file) {
            // Keep one identity for the crate. Flux resolves re-exports,
            // visibility and nested paths inside the assembled module.
            return Ok((file.into(), Some(parts.join("::"))));
        }
        if self.graph.sidecars.contains_key(file) {
            if !rest.is_empty() {
                return Err(format!(
                    "sidecar requires a root item: {}",
                    parts.join("::")
                ));
            }
            return Ok((file.into(), Some(name.clone())));
        }
        let src = fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let parsed = flux_syntax::parse_source_file(&src);
        let mut globs = Vec::new();
        for item in parsed.source_file().items() {
            match item {
                Item::Module(m)
                    if m.name().is_some_and(|n| n.text() == name) && m.item_list().is_none() =>
                {
                    if !enabled_item(m.attrs(), self.strict, self.features(file))? {
                        continue;
                    }
                    let dir = self.module_dir(file);
                    let path = child(&dir, name)?;
                    if !local && m.visibility().is_none_or(|v| v.syntax().text() != "pub") {
                        return Err(format!("private module {name}"));
                    }
                    return self.resolve(lib, &path, rest, local, depth + 1);
                }
                Item::Use(u)
                    if u.visibility()
                        .is_some_and(|v| local || v.syntax().text() == "pub") =>
                {
                    for mut reexport in imports(u) {
                        let Some(last) = reexport.path.last() else {
                            continue;
                        };
                        let glob = last == "*";
                        if !glob && reexport.alias.as_ref().unwrap_or(last) != name {
                            continue;
                        }
                        if !enabled_item(u.attrs(), self.strict, self.features(file))? {
                            continue;
                        }
                        if glob {
                            reexport.path.pop();
                            reexport.path.push(name.clone());
                        }
                        reexport.path.extend_from_slice(rest);
                        let mut path = reexport.path.as_slice();
                        let mut target = file;
                        let mut owner = lib;
                        if let Some((first, tail)) = path.split_first() {
                            if let Some(dep) = self
                                .graph
                                .edges
                                .get(lib.to_str().unwrap())
                                .and_then(|d| d.get(first))
                            {
                                owner = Path::new(dep);
                                target = owner;
                                path = tail;
                            } else if first == "crate" || first == "self" {
                                if first == "crate" {
                                    target = lib;
                                }
                                path = tail;
                            }
                        }
                        if glob {
                            globs.push((owner, target, path.to_vec()));
                        } else {
                            return self.resolve(owner, target, path, owner == lib, depth + 1);
                        }
                    }
                }
                _ => {}
            }
        }
        if let [(owner, target, path)] = globs.as_slice() {
            return self.resolve(owner, target, path, *owner == lib, depth + 1);
        }
        if !globs.is_empty() || !rest.is_empty() {
            return Err(format!(
                "cannot resolve {} in {}",
                parts.join("::"),
                file.display()
            ));
        }
        // The type checker verifies the final item in the defining module.
        Ok((file.into(), Some(name.clone())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Sources;

    #[test]
    fn cargo_aliases_share_definitions_and_reject_ambiguous_or_conditional_imports() {
        let root = std::env::temp_dir().join(format!("flux-links-{}", std::process::id()));
        let app = root.join("app/lib.rs");
        let facade = root.join("facade/lib.rs");
        let model = root.join("model/lib.rs");
        let leaf = root.join("model/paint/mod.rs");
        fs::create_dir_all(leaf.parent().unwrap()).unwrap();
        fs::create_dir_all(facade.parent().unwrap()).unwrap();
        let key = |p: &Path| p.to_str().unwrap().to_owned();
        let graph = Graph {
            edges: BTreeMap::from([
                (key(&app), BTreeMap::from([("alias".into(), key(&facade))])),
                (
                    key(&facade),
                    BTreeMap::from([("model".into(), key(&model))]),
                ),
                (key(&model), BTreeMap::new()),
            ]),
            ..Graph::default()
        };
        fs::write(&facade, "pub use model::*;").unwrap();
        fs::write(
            &model,
            "mod paint; pub use paint::{color as rgb,alpha}; mod unrelated;",
        )
        .unwrap();
        fs::write(&leaf, "pub fn color()->u32{1} pub fn alpha()->u32{2}").unwrap();
        let load = || {
            Sources::linked(
                "use alias::{rgb as color,alpha}; pub fn sum()->u32{color()+alpha()}",
                &app,
                &graph,
                true,
            )
        };
        let sources = load().unwrap();
        assert_eq!(sources.linked_files(), std::slice::from_ref(&leaf));
        assert_eq!(sources.text.matches("fn color()").count(), 1);
        let at = sources.text.find("pub fn color").unwrap();
        assert_eq!(sources.location(at), format!("{}:1:1", leaf.display()));
        for src in [
            "pub use model::*; pub use other::*;",
            "pub use crate::rgb;",
            "#[cfg(feature=\"a\")] pub use model::*;",
            "#[cfg_attr(test,path=\"x.rs\")] pub use model::*;",
            "pub use model::paint::color as rgb;",
        ] {
            fs::write(&facade, src).unwrap();
            assert!(load().is_err(), "{src}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn registry_imports_follow_live_edges_and_share_qualified_references() {
        let root = std::env::temp_dir().join(format!("flux-externs-{}", std::process::id()));
        let app = root.join("app/lib.rs");
        let dep = root.join("dep/lib.rs");
        let leaf = root.join("leaf/lib.rs");
        let blocked = root.join("other/lib.rs");
        let key = |p: &Path| p.to_str().unwrap().to_owned();
        for path in [&dep, &leaf] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
        }
        fs::write(
            &dep,
            r#"
            #[cfg(feature="fast")] pub fn run()->u32{logic::answer()}
            #[cfg(not(feature="fast"))] mod missing;
        "#,
        )
        .unwrap();
        fs::write(&leaf, "pub fn answer()->u32{21}").unwrap();
        let graph = Graph {
            edges: BTreeMap::from([
                (
                    key(&app),
                    BTreeMap::from([("renamed".into(), key(&dep)), ("bad".into(), key(&blocked))]),
                ),
                (key(&dep), BTreeMap::from([("logic".into(), key(&leaf))])),
                (key(&leaf), BTreeMap::new()),
            ]),
            features: BTreeMap::from([(key(&dep), vec!["fast".into()])]),
            registry: BTreeMap::from([
                (dep.clone(), None),
                (leaf.clone(), None),
                (blocked.clone(), Some("bad features".into())),
            ]),
            ..Graph::default()
        };
        let link = |s: &str| Sources::linked(s, &app, &graph, false);
        let sources = link(
            r#"
            use renamed::run;
            #[cfg(test)] fn skipped(){bad::call();}
            pub fn check()->u32{run()+renamed::run()}
        "#,
        )
        .unwrap();
        assert_eq!(sources.linked_files(), [dep, leaf]);
        let js =
            crate::emit_program(&sources.text, Some(&sources), crate::Target::Module(&[])).unwrap();
        crate::tests::assert_module(&js, "assert.equal(m.check(),42)");
        for s in ["use bad::f;", "fn f(){bad::call();}"] {
            assert_eq!(link(s).err().unwrap(), "bad features");
        }
        let local = link("mod bad{pub fn f(){}} fn run(){bad::f()}").unwrap();
        assert!(local.linked_files().is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cargo_editions_preserve_legacy_bindings_only_in_their_own_package() {
        let root = std::env::temp_dir().join(format!("flux-editions-{}", std::process::id()));
        let app = root.join("app/lib.rs");
        let dep = root.join("legacy/lib.rs");
        fs::create_dir_all(dep.parent().unwrap()).unwrap();
        let code =
            "pub fn legacy()->u32{let mut pair=(1u32,2u32);let (x,ref mut y)=&mut pair;*y+=*x;*y}";
        fs::write(&dep, code).unwrap();
        let key = |p: &Path| p.to_str().unwrap().to_string();
        let mut graph = Graph {
            edges: BTreeMap::from([
                (key(&app), BTreeMap::from([("dep".into(), key(&dep))])),
                (key(&dep), BTreeMap::new()),
            ]),
            editions: BTreeMap::from([(key(&dep), "2015".into())]),
            ..Graph::default()
        };
        let run = |input: &str, graph: &Graph| {
            let sources = Sources::linked(input, &app, graph, false)?;
            crate::emit_program(&sources.text, Some(&sources), crate::Target::Module(&[]))
        };
        let input = "use dep::legacy as from_dep;pub fn check()->u32{from_dep()}";
        crate::tests::assert_module(&run(input, &graph).unwrap(), "assert.equal(m.check(),3)");
        assert!(
            run(&format!("{input}{code}"), &graph)
                .unwrap_err()
                .contains("implicitly-borrowing")
        );
        graph.editions.clear();
        assert!(
            run(input, &graph)
                .unwrap_err()
                .contains("implicitly-borrowing")
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn qualified_file_paths_do_not_import_unrelated_modules() {
        let root = std::env::temp_dir().join(format!("flux-sibling-{}", std::process::id()));
        let app = root.join("app/lib.rs");
        let dep = root.join("dep/lib.rs");
        let first = dep.with_file_name("x.rs");
        let second = dep.with_file_name("sibling.rs");
        fs::create_dir_all(dep.parent().unwrap()).unwrap();
        fs::write(&dep, "pub mod x; mod sibling; mod unrelated;").unwrap();
        fs::write(
            &first,
            "pub fn f()->u32{crate::sibling::value()} fn dead(){crate::unrelated::missing()}",
        )
        .unwrap();
        fs::write(&second, "pub fn value()->u32{21}").unwrap();
        let key = |p: &Path| p.to_str().unwrap().to_owned();
        let graph = Graph {
            edges: BTreeMap::from([
                (key(&app), BTreeMap::from([("a".into(), key(&dep))])),
                (key(&dep), BTreeMap::new()),
            ]),
            registry: BTreeMap::from([(dep, None)]),
            ..Graph::default()
        };
        let input = "pub fn check()->u32{a::x::f()+a::x::f()}";
        let sources = Sources::linked(input, &app, &graph, false).unwrap();
        assert_eq!(sources.linked_files(), [first, second]);
        assert_eq!(
            sources.location(sources.text.find('+').unwrap()),
            format!("{}:1:{}", app.display(), input.find('+').unwrap() + 1)
        );
        let js =
            crate::emit_program(&sources.text, Some(&sources), crate::Target::Module(&[])).unwrap();
        crate::tests::assert_module(&js, "assert.equal(m.check(),42)");
        assert!(
            Sources::linked("fn check(){a::sibling::value();}", &app, &graph, false)
                .err()
                .unwrap()
                .contains("private module")
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn dependency_closure_defers_transitive_imports_and_checks_live_code() {
        let root = std::env::temp_dir().join(format!("flux-reach-{}", std::process::id()));
        let app = root.join("app/lib.rs");
        let dep = root.join("dep/lib.rs");
        let leaf = root.join("leaf/lib.rs");
        let blocked = root.join("blocked/lib.rs");
        let key = |p: &Path| p.to_str().unwrap().to_owned();
        for path in [&dep, &leaf] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
        }
        fs::write(
            &dep,
            r#"pub fn run()->u32{logic::answer()}
pub fn unused(){blocked::call()}
pub unsafe fn invalid(){}
pub struct Number;
impl Number {
    pub fn value()->u32 {21}
    pub fn pointer(_: *const u8){}
}
pub fn fail()->u32 { missing() }
pub trait Extension {
    fn available(&self)->u32 {self.base()}
    fn base(&self)->u32;
    fn platform(&self);
}
impl Extension for Number {
    fn base(&self)->u32 {Number::value()}
    fn platform(&self){blocked::call()}
}
"#,
        )
        .unwrap();
        fs::write(
            &leaf,
            "use parent::Number; pub fn answer()->u32{Number::value()*2}",
        )
        .unwrap();
        let graph = Graph {
            edges: BTreeMap::from([
                (key(&app), BTreeMap::from([("renamed".into(), key(&dep))])),
                (
                    key(&dep),
                    BTreeMap::from([
                        ("logic".into(), key(&leaf)),
                        ("blocked".into(), key(&blocked)),
                    ]),
                ),
                (key(&leaf), BTreeMap::from([("parent".into(), key(&dep))])),
            ]),
            registry: BTreeMap::from([
                (dep.clone(), None),
                (leaf.clone(), None),
                (blocked, Some("incompatible dependency".into())),
            ]),
            ..Graph::default()
        };
        let link = |s: &str| Sources::linked(s, &app, &graph, false);
        let sources = link("use renamed::run as invoke; pub fn check()->u32{invoke()}").unwrap();
        assert_eq!(sources.linked_files(), [dep.clone(), leaf]);
        assert!(!sources.text.contains("blocked"));
        assert!(!sources.text.contains("invalid"));
        assert!(!sources.text.contains("platform"));
        let selected =
            link("pub fn check()->u32{use renamed::{Number,Extension};Number.available()}")
                .unwrap();
        let js = crate::emit_program(&selected.text, Some(&selected), crate::Target::Module(&[]))
            .unwrap();
        crate::tests::assert_module(&js, "assert.equal(m.check(),21)");
        assert_eq!(
            link("use renamed::{Number,Extension};fn check(){Number.platform()}")
                .err()
                .unwrap(),
            "incompatible dependency"
        );
        assert!(sources.text.contains("fn value"));
        let js =
            crate::emit_program(&sources.text, Some(&sources), crate::Target::Module(&[])).unwrap();
        crate::tests::assert_module(&js, "assert.equal(m.check(),42)");
        assert_eq!(
            link("fn check(){renamed::unused()}").err().unwrap(),
            "incompatible dependency"
        );
        for (src, expected) in [
            ("fn check(){renamed::invalid()}", "unsafe code"),
            ("fn check(){renamed::Number::pointer()}", "raw pointer type"),
            ("fn check(){renamed::fail()}", ":9:"),
            (
                "pub unsafe fn local(){} fn check(){renamed::run();}",
                "unsafe code",
            ),
        ] {
            let sources = link(src).unwrap();
            let error =
                crate::emit_program(&sources.text, Some(&sources), crate::Target::Module(&[]))
                    .unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
