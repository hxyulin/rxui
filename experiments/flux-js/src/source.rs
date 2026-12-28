//! Prepare a browser application for Flux. Select the DOM items before
//! resolving modules, so native-only dependencies need not be available.
use crate::link::{self, Linker};
use flux_syntax::ast::{AstNode, Attr, Item, MacroExpr};
use std::{
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};
use syn::{Expr, Lit, Meta, Token, punctuated::Punctuated};

fn literal(value: &Meta) -> Result<String, String> {
    if let Meta::NameValue(pair) = value
        && let Expr::Lit(expr) = &pair.value
        && let Lit::Str(s) = &expr.lit
    {
        return Ok(s.value());
    }
    Err("expected a string literal in a browser attribute".into())
}
fn enabled(meta: &Meta, features: Option<&[String]>) -> Result<bool, String> {
    let name = meta
        .path()
        .get_ident()
        .ok_or("expected a cfg name")?
        .to_string();
    Ok(match meta {
        Meta::List(list) => {
            let entries = list
                .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                .map_err(|e| e.to_string())?;
            let terms = entries
                .iter()
                .map(|x| enabled(x, features))
                .collect::<Result<Vec<_>, _>>()?;
            match name.as_str() {
                "all" => terms.iter().all(|&v| v),
                "any" => terms.iter().any(|&v| v),
                "not" if terms.len() == 1 => !terms[0],
                _ => return Err(format!("unsupported cfg predicate {name}")),
            }
        }
        // Flux's default frontend enables debug_assert! in emitted MIR.
        Meta::Path(_) => matches!(name.as_str(), "rxui_flux" | "debug_assertions"),
        Meta::NameValue(_) => {
            let value = literal(meta)?;
            if name == "feature"
                && let Some(features) = features
            {
                return Ok(features.contains(&value));
            }
            matches!(
                (name.as_str(), value.as_str()),
                ("target_arch", "wasm32")
                    | ("feature", "dom")
                    | ("target_os" | "target_vendor", "unknown")
                    | ("target_family", "wasm")
                    | ("target_pointer_width", "32")
                    | ("target_endian", "little")
                    | ("panic", "abort")
                    | ("target_env" | "target_abi", "")
            )
        }
    })
}

fn attribute(a: Attr<'_>) -> Result<Option<Meta>, String> {
    let raw = a
        .syntax()
        .text()
        .trim_start_matches(['#', '[', ' '])
        .trim_end_matches(']')
        .trim();
    let name = raw.split(|c: char| !c.is_alphanumeric() && c != '_').next();
    if name == Some("cfg_attr") {
        return Err("conditional module attributes need explicit configuration".into());
    }
    if !matches!(name, Some("cfg" | "test" | "path")) {
        return Ok(None);
    }
    syn::parse_str(raw)
        .map(Some)
        .map_err(|e| format!("invalid attribute {raw}: {e}"))
}
fn cfg(meta: &Meta, strict: bool, features: Option<&[String]>) -> Result<bool, String> {
    let Meta::List(list) = meta else {
        return Err("expected cfg(predicate)".into());
    };
    let predicate: Meta = list.parse_args().map_err(|e| e.to_string())?;
    if strict && !matches!(&predicate,Meta::Path(name) if name.is_ident("test")) {
        return Err("conditional compilation needs explicit configuration".into());
    }
    enabled(&predicate, features)
}

pub(crate) fn enabled_item<'a>(
    attrs: impl Iterator<Item = Attr<'a>>,
    strict: bool,
    features: Option<&[String]>,
) -> Result<bool, String> {
    for attr in attrs {
        if let Some(meta) = attribute(attr)? {
            if meta.path().is_ident("path") {
                return Err("cannot follow a redirected Cargo import".into());
            }
            if meta.path().is_ident("test") || !cfg(&meta, strict, features)? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

struct File {
    sidecar: Option<PathBuf>,
    path: PathBuf,
    input: String,
}
impl File {
    fn location(&self, at: usize) -> String {
        let before = &self.input[..self.input.floor_char_boundary(at)];
        let line = before.bytes().filter(|b| *b == b'\n').count() + 1;
        let column = before.rsplit('\n').next().unwrap().chars().count() + 1;
        match &self.sidecar {
            Some(adapter) => format!(
                "{} (expanded with {}):{line}:{column}",
                self.path.display(),
                adapter.display()
            ),
            None => format!("{}:{line}:{column}", self.path.display()),
        }
    }
}

// Keep byte offsets within each file. An origin is needed only where a
// module or import changes length, even for very large generated views.
#[derive(Default)]
pub struct Sources {
    pub text: String,
    linker: Linker,
    pub view: bool,
    offsets: Vec<(usize, Rc<File>, usize)>,
}
impl Sources {
    pub fn prepare(input: &str, path: &Path) -> Result<Self, String> {
        Self::load(input, path, true, Linker::default())
    }

    pub fn module(input: &str, path: &Path) -> Result<Self, String> {
        Self::load(input, path, false, Linker::default())
    }

    pub fn linked(
        input: &str,
        path: &Path,
        graph: &link::Graph,
        strict: bool,
    ) -> Result<Self, String> {
        Self::load(
            input,
            path,
            false,
            Linker {
                graph: graph.clone(),
                strict,
                ..Linker::default()
            },
        )
    }

    pub fn linked_files(&self) -> &[PathBuf] {
        &self.linker.files
    }

    fn load(input: &str, path: &Path, view: bool, linker: Linker) -> Result<Self, String> {
        let mut out = Self {
            view,
            linker,
            ..Self::default()
        };
        let file = Rc::new(File {
            path: path.into(),
            sidecar: None,
            input: input.into(),
        });
        out.expand(&file, 0, input.len(), &out.linker.module_dir(path), 0)?;
        // Imported files can themselves refer to other workspace libraries.
        // One module per source path preserves type and function identity.
        let mut i = 0;
        while let Some(path) = out.linker.files.get(i).cloned() {
            if let Some(Some(reason)) = out.linker.graph.registry.get(&path) {
                return Err(reason.clone());
            }
            let sidecar = out.linker.graph.sidecars.get(&path).cloned();
            let input = if let Some(adapter) = &sidecar {
                crate::sidecar::expand(&path, adapter)?
            } else {
                fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?
            };
            let dir = out.linker.module_dir(&path);
            let file = Rc::new(File {
                path,
                input,
                sidecar,
            });
            out.text.push_str(&format!("\nmod __flux_dep{i}{{\n"));
            out.expand(&file, 0, file.input.len(), &dir, 1)?;
            out.text.push_str("\n}\n");
            i += 1;
        }
        Ok(out)
    }
    pub fn location(&self, at: usize) -> String {
        if at >= self.text.len() {
            return if self.view {
                "RXUI view entry or builder API"
            } else {
                "end of module"
            }
            .into();
        }
        let (pos, file, offset) =
            &self.offsets[self.offsets.partition_point(|(base, ..)| *base <= at) - 1];
        file.location(at - pos + offset)
    }

    fn expand(
        &mut self,
        file: &Rc<File>,
        offset: usize,
        len: usize,
        dir: &Path,
        depth: usize,
    ) -> Result<(), String> {
        if depth > 32 {
            return Err("nested or cyclic modules exceed 32 levels".into());
        }
        self.offsets.push((self.text.len(), file.clone(), offset));
        let source = &file.input[offset..offset + len];
        if depth > 0
            && !self.linker.strict
            && file.sidecar.is_none()
            && let Some(rewritten) = crate::storage::infer_module(source)
        {
            self.text.push_str(&rewritten);
            return Ok(());
        }
        let parsed = flux_syntax::parse_source_file(source);
        if let Some(error) = parsed.errors().first() {
            return Err(format!(
                "{}: {}",
                file.location(offset + error.range.start() as usize),
                error.message
            ));
        }
        let mut cursor = 0;
        let mut externs = std::collections::BTreeSet::new();
        let mut bound = std::collections::BTreeSet::new();
        for item in parsed.source_file().items() {
            let node = item.syntax();
            let r = node.raw_range();
            let start = r.start() as usize;
            let end = r.end() as usize;
            self.text.push_str(&source[cursor..start]);
            cursor = end;
            let mut keep = true;
            let mut path = None;
            let mut text = node.text().to_owned();
            for attr in node.children().filter_map(Attr::cast) {
                let Some(meta) = attribute(attr)? else {
                    continue;
                };
                if meta.path().is_ident("test") {
                    keep = false;
                } else if meta.path().is_ident("cfg") {
                    keep &= cfg(&meta, self.linker.strict, self.linker.features(&file.path))?;
                } else {
                    if self.linker.strict {
                        return Err("explicit path in automatic partition".into());
                    }
                    path = Some(literal(&meta)?);
                }
                let a = attr.syntax();
                let at = a.raw_range().start() as usize - start;
                text.replace_range(at..at + a.text().len(), &" ".repeat(a.text().len()));
            }
            if let Item::Fn(f) = item
                && self.view
                && depth == 0
                && f.name().is_some_and(|name| name.text() == "main")
            {
                keep = false;
            }
            if !keep {
                self.text.push_str(&" ".repeat(end - start));
                continue;
            }
            if !self.linker.graph.registry.is_empty() {
                match item {
                    Item::Module(m) => {
                        if let Some(name) = m.name() {
                            bound.insert(name.text().to_owned());
                        }
                    }
                    Item::Use(u) => bound.extend(link::bindings(u)),
                    _ => {}
                }
            }
            if let Item::Use(_) = item
                && self.view
                && text.trim_start().starts_with("use rxui::")
            {
                if depth > 0 {
                    self.text.push_str("use crate::*;");
                }
            } else if let Item::Use(u) = item
                && let Some(imports) = self.linker.rewrite(&file.path, u)?
            {
                self.text.push_str(&imports);
            } else if let Item::Module(module) = item {
                let name = module.name().ok_or("expected module name")?.text();
                if let Some(items) = module.item_list() {
                    let body = items.syntax();
                    let at = body.raw_range().start() as usize - start;
                    self.text.push_str(&text[..at + 1]);
                    self.expand(
                        file,
                        offset + start + at + 1,
                        body.text().len() - 2,
                        &dir.join(path.as_deref().unwrap_or(name)),
                        depth + 1,
                    )?;
                    self.text.push_str(&text[at + body.text().len() - 1..]);
                } else {
                    let explicit = path.is_some();
                    let path = if let Some(path) = path {
                        // In foo.rs, #[path] is relative to foo.rs itself. Only
                        // implicit children look under foo/. Inline modules add
                        // their own directory to both searches.
                        let base = if offset == 0 {
                            file.path.parent().unwrap_or(dir)
                        } else {
                            dir
                        };
                        base.join(path)
                    } else {
                        link::child(dir, name)?
                    };
                    let input = fs::read_to_string(&path)
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    let sub = if explicit || path.ends_with("mod.rs") {
                        path.parent().unwrap().to_owned()
                    } else {
                        path.with_extension("")
                    };
                    let child = Rc::new(File {
                        path,
                        input,
                        sidecar: None,
                    });
                    self.text
                        .push_str(text.strip_suffix(';').ok_or("missing module semicolon")?);
                    self.text.push_str("{\n");
                    self.expand(&child, 0, child.input.len(), &sub, depth + 1)?;
                    self.text.push_str("\n}");
                }
            } else {
                // Fields, initializers, methods and statements may also be conditional.
                for a in node.descendants().filter_map(Attr::cast) {
                    let Some(meta) = attribute(a)? else { continue };
                    if !meta.path().is_ident("cfg") {
                        continue;
                    }
                    let yes = cfg(&meta, self.linker.strict, self.linker.features(&file.path))?;
                    let a = a.syntax();
                    let range = if yes {
                        a.raw_range()
                    } else {
                        a.parent().ok_or("missing cfg target")?.raw_range()
                    };
                    let lo = range.start() as usize - start;
                    let mut hi = range.end() as usize - start;
                    if !yes && text[hi..].starts_with(',') {
                        hi += 1;
                    }
                    text.replace_range(lo..hi, &" ".repeat(hi - lo));
                }
                for call in node.descendants().filter_map(MacroExpr::cast) {
                    if call.path().is_none_or(|p| p.syntax().text() != "cfg") {
                        continue;
                    }
                    let at = call.syntax().raw_range().start() as usize - start;
                    let len = call.syntax().text().len();
                    if text[at..at + len].trim().is_empty() {
                        continue;
                    }
                    let args = call
                        .token_tree()
                        .ok_or("expected cfg!(predicate)")?
                        .syntax()
                        .text();
                    let meta =
                        syn::parse_str::<Meta>(&format!("cfg{args}")).map_err(|e| e.to_string())?;
                    let value = cfg(&meta, self.linker.strict, self.linker.features(&file.path))?;
                    text.replace_range(at..at + len, &format!("{value:len$}"));
                }
                if !self.linker.graph.registry.is_empty() && !matches!(item, Item::Use(_)) {
                    for path in node.descendants().filter_map(flux_syntax::ast::Path::cast) {
                        if let Some(head) = path.qualifier()
                            && head.qualifier().is_none()
                        {
                            let pos = head.syntax().raw_range().start() as usize - start;
                            if !text[pos..].starts_with(head.syntax().text()) {
                                continue;
                            }
                            externs.insert(head.syntax().text());
                        }
                    }
                }
                self.text.push_str(&text);
                continue;
            }
            self.offsets
                .push((self.text.len(), file.clone(), offset + end));
        }
        self.text.push_str(&source[cursor..]);
        for name in externs {
            if !bound.contains(name)
                && let Some(index) = self.linker.qualify(&file.path, name)
            {
                self.text
                    .push_str(&format!("\nuse crate::__flux_dep{index} as {name};\n"));
            }
        }
        Ok(())
    }
}
