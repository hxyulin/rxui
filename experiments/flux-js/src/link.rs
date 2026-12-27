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
    pub sidecars: BTreeMap<PathBuf, PathBuf>,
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
        self.graph
            .features
            .iter()
            .filter(|(p, _)| {
                Path::new(p)
                    .parent()
                    .is_some_and(|dir| file.starts_with(dir))
            })
            .max_by_key(|(p, _)| Path::new(p).components().count())
            .map(|(_, f)| f.as_slice())
    }

    pub fn rewrite(&mut self, file: &Path, item: Use<'_>) -> Res<Option<String>> {
        if item.visibility().is_some() || self.graph.edges.is_empty() {
            return Ok(None);
        }
        let Some((root, deps)) = self
            .graph
            .edges
            .iter()
            .filter(|(p, _)| {
                Path::new(p)
                    .parent()
                    .is_some_and(|dir| file.starts_with(dir))
            })
            .max_by_key(|(p, _)| Path::new(p).components().count())
        else {
            return Ok(None);
        };
        let mut out = String::new();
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
            let index = self
                .files
                .iter()
                .position(|p| p == &path)
                .unwrap_or_else(|| {
                    self.files.push(path);
                    self.files.len() - 1
                });
            let name = import.alias.as_ref().unwrap_or(import.path.last().unwrap());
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
        if depth > 32 {
            return Err("cyclic or deeply nested Cargo re-export".into());
        }
        let Some((name, rest)) = parts.split_first() else {
            return Ok((file.into(), None));
        };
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
}
