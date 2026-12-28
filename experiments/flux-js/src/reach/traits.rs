//! Resolve the subset of type paths whose binding is explicit in the linked source.
use super::{Graph, ident};
use flux_syntax::ast::{self, AstNode, Item};
use std::collections::{HashMap, HashSet};

enum Binding<'a> {
    Module(usize),
    Trait(ast::Trait<'a>),
    Import(Vec<&'a str>),
    Unknown,
}

#[derive(Default)]
struct Module<'a> {
    parent: Option<usize>,
    bindings: HashMap<&'a str, Binding<'a>>,
    opaque: bool,
}

impl<'a> Module<'a> {
    fn bind(&mut self, name: &'a str, binding: Binding<'a>) {
        self.bindings
            .entry(ident(name))
            .and_modify(|slot| *slot = Binding::Unknown)
            .or_insert(binding);
    }

    fn import(&mut self, tree: ast::UseTree<'a>, mut path: Vec<&'a str>) {
        if let Some(p) = tree.path() {
            let Some(mut parts) = segments(p) else { return };
            path.append(&mut parts);
        } else if path.is_empty() && tree.colon2_token().is_some() {
            path.push("");
        }
        if let Some(list) = tree.use_tree_list() {
            for child in list.use_trees() {
                self.import(child, path.clone());
            }
        } else if tree.star_token().is_none() {
            if path.len() > 1 && path.last() == Some(&"self") {
                path.pop();
            }
            let name = match tree.rename() {
                Some(rename) => rename.name().map(|name| name.text()),
                None => path.last().copied(),
            };
            if let Some(name) = name {
                self.bind(name, Binding::Import(path));
            }
        }
    }
}

// Keep the head of an absolute extern path distinct from a local name.
fn segments(path: ast::Path<'_>) -> Option<Vec<&str>> {
    let mut parts = Vec::new();
    let mut current = Some(path);
    while let Some(path) = current {
        let segment = path.segment()?;
        parts.push(ident(segment.name_ref()?.text()));
        current = path.qualifier();
        if current.is_none()
            && (segment.leading_colons().is_some() || path.colon2_token().is_some())
        {
            parts.push("");
        }
    }
    parts.reverse();
    Some(parts)
}

pub(super) struct Traits<'a> {
    modules: Vec<Module<'a>>,
    module_ids: HashMap<u32, usize>,
    externs: HashSet<&'a str>,
    deferred_crate_paths: bool,
}

impl<'a> Traits<'a> {
    pub(super) fn new(file: ast::SourceFile<'a>, graph: &'a Graph) -> Self {
        let mut this = Self {
            modules: vec![Module::default()],
            module_ids: HashMap::new(),
            externs: graph
                .edges
                .values()
                .flat_map(|deps| deps.keys().map(String::as_str))
                .collect(),
            deferred_crate_paths: !graph.registry.is_empty(),
        };
        this.collect(0, file.items());
        this
    }

    fn collect(&mut self, module: usize, items: impl Iterator<Item = Item<'a>>) {
        for item in items {
            let (name, binding) = match item {
                Item::Module(m) => {
                    let binding = if let Some(body) = m.item_list() {
                        let child = self.modules.len();
                        self.modules.push(Module {
                            parent: Some(module),
                            opaque: m.attrs().any(super::opaque_attr),
                            ..Module::default()
                        });
                        self.module_ids
                            .insert(m.syntax().raw_range().start(), child);
                        self.collect(child, body.items());
                        Binding::Module(child)
                    } else {
                        Binding::Unknown
                    };
                    (m.name(), binding)
                }
                Item::Trait(t) => (t.name(), Binding::Trait(t)),
                Item::Struct(s) => (s.name(), Binding::Unknown),
                Item::Enum(e) => (e.name(), Binding::Unknown),
                Item::Union(u) => (u.name(), Binding::Unknown),
                Item::TypeAlias(t) => (t.name(), Binding::Unknown),
                Item::Use(u) => {
                    if let Some(tree) = u.use_tree() {
                        self.modules[module].import(tree, Vec::new());
                    }
                    continue;
                }
                Item::ExternCrate(_) | Item::MacroCall(_) => {
                    self.modules[module].opaque = true;
                    continue;
                }
                _ => continue,
            };
            if let Some(name) = name {
                self.modules[module].bind(name.text(), binding);
            }
        }
    }

    fn binding(
        &self,
        mut module: usize,
        mut path: &[&str],
        imports: usize,
    ) -> Option<&Binding<'a>> {
        // Bound recursion through re-exports, including cyclic imports.
        if imports == 0 {
            return None;
        }
        match path.first()? {
            &"crate" => {
                // The linker can rewrite an original crate path after slicing.
                if self.deferred_crate_paths
                    && module != 0
                    && !path
                        .get(1)
                        .is_some_and(|name| name.starts_with("__flux_dep"))
                {
                    return None;
                }
                module = 0;
                path = &path[1..];
            }
            &"self" => path = &path[1..],
            &"super" => {
                while path.first() == Some(&"super") {
                    module = self.modules[module].parent?;
                    path = &path[1..];
                }
            }
            &"" | &"Self" => return None,
            name if self.externs.contains(name) => return None,
            _ => {}
        }
        let (head, tail) = path.split_first()?;
        self.lookup(module, head, tail, imports)
    }

    fn lookup(
        &self,
        module: usize,
        name: &str,
        tail: &[&str],
        imports: usize,
    ) -> Option<&Binding<'a>> {
        let scope = &self.modules[module];
        if scope.opaque {
            return None;
        }
        let binding = scope.bindings.get(name)?;
        let binding = match binding {
            Binding::Import(path) => self.binding(module, path, imports - 1)?,
            _ => binding,
        };
        match (binding, tail.split_first()) {
            (_, None) => Some(binding),
            (Binding::Module(module), Some((head, tail))) => {
                self.lookup(*module, head, tail, imports)
            }
            _ => None,
        }
    }

    fn resolve(&self, path: ast::Path<'a>) -> Option<ast::Trait<'a>> {
        let parts = segments(path)?;
        let head = *parts.first()?;
        let plain = !matches!(head, "crate" | "self" | "super");
        let mut module = 0;
        let mut parent = path.syntax().parent();
        while let Some(node) = parent {
            if let Some(m) = ast::Module::cast(node) {
                module = *self.module_ids.get(&m.syntax().raw_range().start())?;
                break;
            }
            if plain
                && (ast::BlockExpr::cast(node).is_some_and(|block| {
                    block.stmts().any(|stmt| match stmt {
                        ast::Stmt::Item(item) => !matches!(
                            item,
                            Item::Const(_) | Item::Static(_) | Item::Fn(_) | Item::Impl(_)
                        ),
                        _ => false,
                    })
                }) || node
                    .children()
                    .filter_map(ast::GenericParamList::cast)
                    .any(|params| {
                        params
                            .syntax()
                            .children()
                            .filter_map(ast::TypeParam::cast)
                            .any(|param| {
                                param.name().is_some_and(|name| ident(name.text()) == head)
                            })
                    }))
            {
                return None;
            }
            parent = node.parent();
        }
        match self.binding(module, &parts, 32)? {
            Binding::Trait(t) if !t.attrs().any(super::opaque_attr) => Some(*t),
            _ => None,
        }
    }

    pub(super) fn implemented(&self, imp: ast::Impl<'a>) -> Option<ast::Trait<'a>> {
        let ast::Type::PathType(path) = imp.trait_ty()? else {
            return None;
        };
        self.resolve(path.path()?)
    }

    pub(super) fn referred(
        &self,
        expr: ast::PathExpr<'a>,
    ) -> Option<(ast::NameRef<'a>, ast::Trait<'a>)> {
        let path = expr.path()?;
        let member = path.segment()?.name_ref()?;
        let qual = path.qualifier()?;
        let segment = qual.segment()?;
        let (tr, explicit) = if let Some(tr) = segment.trait_ty() {
            (self.resolve(tr.path()?)?, true)
        } else {
            (self.resolve(qual)?, false)
        };
        if !explicit && (tr.type_bound_list().is_some() || tr.where_clause().is_some()) {
            return None;
        }
        declares(tr, ident(member.text())).then_some((member, tr))
    }
}

pub(super) fn declares(tr: ast::Trait<'_>, name: &str) -> bool {
    tr.assoc_item_list().is_some_and(|body| {
        body.items().any(
            |item| matches!(item, Item::Fn(f) if f.name().is_some_and(|n| ident(n.text()) == name)),
        )
    })
}
