//! Bind a typed Flux module into a wasm-bindgen component. Only the owning
//! record crosses the boundary as a handle. Its fields stay in JavaScript.
mod words;
use crate::types::{Kind, Program, Res};
use flux_ty::{IntTy, Mutability, Ty, TyKind};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};
use words::Words;

#[derive(Default)]
pub struct Bindings {
    records: BTreeSet<String>,
    adapters: String,
    imports: String,
    wrappers: String,
}

impl Bindings {
    fn record(&mut self, p: &Program, ty: Ty) -> Res<Option<String>> {
        let Kind::Record(id) = p.kind(ty) else {
            return Ok(None);
        };
        let data = &p.hir.items.structs[id];
        let module = &p.hir.items.modules[data.loc.module];
        if module.parent.is_some() || !matches!(ty.kind(), TyKind::Adt(_, [])) {
            return Err(format!(
                "expected a concrete module-level record, found {ty}"
            ));
        }
        let name = data.name.to_string();
        self.records.insert(name.clone());
        Ok(Some(name))
    }

    pub fn function(
        &mut self,
        p: &Program,
        name: &str,
        params: &[Ty],
        result: Ty,
        mut symbol: String,
    ) -> Res {
        let mut host = Vec::new();
        let mut args = Vec::new();
        let mut signature = Vec::new();
        let mut inputs = Vec::new();
        let mut adapt = false;
        for (i, &ty) in params.iter().enumerate() {
            let ty = p.normalize(ty);
            let arg = format!("a{i}");
            let kind = p.kind(ty);
            if let Kind::Ref(Mutability::Not, t) = kind
                && let TyKind::Slice(item) = t.kind()
                && matches!(item.as_int(), Some(IntTy::U8 | IntTy::U32))
            {
                let field = format!("{arg}: &[{item}]");
                signature.push(field.clone());
                inputs.push(format!("Array.from(w[{}])", host.len()));
                args.push(arg);
                host.push(field);
                adapt = true;
                continue;
            }
            if aggregate(&kind)
                || matches!(kind,Kind::Ref(Mutability::Not,t) if t != Ty::STR && !matches!(p.kind(t),Kind::Record(_)))
            {
                let mut layout = Words {
                    offset: host.len(),
                    input: true,
                    ..Words::default()
                };
                let value = layout.layout(p, ty, &arg, "v")?;
                signature.push(format!("{arg}: {}", value.ty));
                for field in layout.rust {
                    host.push(format!("w{}: u32", host.len()));
                    args.push(field);
                }
                inputs.push(value.js);
                adapt = true;
                continue;
            }
            inputs.push(format!("w[{}]", host.len()));
            let (rust, js, pass) = match kind {
                Kind::Ref(m, t) if matches!(p.kind(t), Kind::Record(_)) => {
                    let record = self.record(p, t)?.unwrap();
                    let reference = if m == Mutability::Mut { "&mut " } else { "&" };
                    (
                        format!("{reference}{record}"),
                        "&JsValue".into(),
                        format!("&{arg}.0"),
                    )
                }
                Kind::Ref(Mutability::Not, Ty::STR) => ("&str".into(), "&str".into(), arg.clone()),
                Kind::Record(_) => (
                    self.record(p, ty)?.unwrap(),
                    "JsValue".into(),
                    format!("{arg}.0"),
                ),
                _ => {
                    let scalar = plain(p, ty)?;
                    (scalar.clone(), scalar, arg.clone())
                }
            };
            host.push(format!("{arg}: {js}"));
            signature.push(format!("{arg}: {rust}"));
            args.push(pass);
        }
        if adapt {
            writeln!(
                self.adapters,
                "function {symbol}_args(...w){{return {symbol}({})}}",
                inputs.join(",")
            )
            .unwrap();
            symbol.push_str("_args");
        }
        let mut call = format!("__rx_{name}({})", args.join(","));
        let (rust, js) = self.result(p, result, &mut call, &mut symbol)?;
        let output = |ty: &str| {
            if ty == "()" {
                String::new()
            } else {
                format!(" -> {ty}")
            }
        };
        writeln!(
            self.imports,
            "#[wasm_bindgen(js_name = {name})] fn __rx_{name}({}){};",
            host.join(","),
            output(&js)
        )
        .unwrap();
        writeln!(
            self.wrappers,
            "pub fn {name}({}){} {{ {call} }}",
            signature.join(","),
            output(&rust)
        )
        .unwrap();
        Ok(symbol)
    }

    /// Adapt both sides of a return in lockstep. The generated Rust
    /// expression consumes the wire type produced by the JS adapter.
    fn result(
        &mut self,
        p: &Program,
        result: Ty,
        call: &mut String,
        symbol: &mut String,
    ) -> Res<(String, String)> {
        let result = p.normalize(result);
        let types = if let Some(record) = self.record(p, result)? {
            *call = format!("{record}({call})");
            (record, "JsValue".to_owned())
        } else if let Kind::Option(inner) = p.kind(result)
            && let TyKind::Array(item, len) = inner.kind()
            && item.as_int() == Some(IntTy::U8)
            && let Some(n @ 1..=3) = len.as_usize()
        {
            // A presence byte and up to three data bytes fit in one word.
            // Preserve Some([0; N]) without a vector allocation at either end.
            let packed = (0..n)
                .map(|i| format!("|(v[{i}]<<{})", 8 * i))
                .collect::<String>();
            let bytes = (0..n)
                .map(|i| format!("b[{i}]"))
                .collect::<Vec<_>>()
                .join(",");
            writeln!(self.adapters,"function {symbol}_pack(...args){{const v={symbol}(...args);return v===null?0:1<<24{packed}}}").unwrap();
            symbol.push_str("_pack");
            *call = format!("let b={call}.to_le_bytes(); (b[3]!=0).then_some([{bytes}])");
            (format!("Option<[u8;{n}]>"), "u32".into())
        } else if let Kind::List(t) = p.kind(result)
            && p.tag(result) == Some("Vec")
        {
            if matches!(t.as_int(), Some(IntTy::U32 | IntTy::U8)) {
                let out = format!("Vec<{t}>");
                (out.clone(), out)
            } else {
                let mut layout = Words::default();
                let elem = layout.layout(p, t, "x", "v")?;
                let width = layout.js.len();
                let write = layout
                    .js
                    .iter()
                    .map(|word| format!("out[i++]={word};"))
                    .collect::<String>();
                writeln!(self.adapters,"function {symbol}_vec(...args){{const values={symbol}(...args),out=new Uint32Array(values.length*{width});let i=0;for(const v of values){{{write}}}return out}}").unwrap();
                symbol.push_str("_vec");
                *call = format!(
                    "let words={call}; assert_eq!(words.len()%{width},0); words.chunks_exact({width}).map(|w|{}).collect()",
                    elem.rust
                );
                (format!("Vec<{}>", elem.ty), "Vec<u32>".into())
            }
        } else if let Kind::Option(t) = p.kind(result)
            && t.as_int().is_some()
            && !crate::types::wide(t)
        {
            let ty = format!("Option<{t}>");
            (ty.clone(), ty)
        } else if aggregate(&p.kind(result)) {
            let mut layout = Words::default();
            let value = layout.layout(p, result, "x", "v")?;
            let width = layout.js.len();
            let fields = layout.js.join(",");
            writeln!(self.adapters,"function {symbol}_words(...args){{const v={symbol}(...args);return new Uint32Array([{fields}])}}").unwrap();
            symbol.push_str("_words");
            *call = format!("let w={call}; assert_eq!(w.len(),{width}); {}", value.rust);
            (value.ty, "Vec<u32>".into())
        } else {
            let out = match p.kind(result) {
                Kind::Unit => "()".to_owned(),
                _ => plain(p, result)?,
            };
            (out.clone(), out)
        };
        Ok(types)
    }

    pub fn finish(self, js: &str) -> Res {
        if self.imports.is_empty() {
            return Err("no public functions at module scope".into());
        }
        let js = format!("{js}{}", self.adapters);
        let mut out = String::from("use ::wasm_bindgen::prelude::wasm_bindgen;\n");
        if !self.records.is_empty() {
            out.push_str("use ::wasm_bindgen::JsValue;\n");
        }
        for name in self.records {
            writeln!(out, "pub struct {name}(JsValue);").unwrap();
        }
        writeln!(
            out,
            "#[wasm_bindgen(inline_js = {js:?})]\nextern \"C\" {{\n{}}}\n{}",
            self.imports, self.wrappers
        )
        .unwrap();
        Ok(out)
    }
}

fn aggregate(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Tuple(_)
            | Kind::Range(..)
            | Kind::Option(_)
            | Kind::Result(..)
            | Kind::List(_)
            | Kind::Int(IntTy::I64 | IntTy::U64)
    )
}

fn plain(p: &Program, ty: Ty) -> Res {
    match p.kind(ty) {
        Kind::Bool | Kind::Float(_) | Kind::Int(_) if !crate::types::wide(ty) => Ok(ty.to_string()),
        Kind::Text if p.tag(ty) == Some("String") => Ok("String".into()),
        _ => Err(format!("unsupported native JS boundary type {ty}")),
    }
}

pub fn compile(path: &std::path::Path, graph: &crate::link::Graph) -> Res {
    let input = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let sources = crate::source::Sources::linked(&input, path, graph, false)?;
    crate::emit_program(&sources.text, Some(&sources), crate::Target::Native)
}

/// Probe each file as a module root. This tests the same bindings as a build
/// without generating files or assuming it is profitable to move the module.
pub fn candidates(root: &std::path::Path, graph: &crate::link::Graph) -> Res {
    fn visit(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let ty = entry.file_type()?;
            let path = entry.path();
            if ty.is_dir()
                && !matches!(
                    entry.file_name().to_str(),
                    Some("target" | ".git" | "node_modules")
                )
            {
                visit(&path, files)?;
            } else if ty.is_file() && path.extension().is_some_and(|ext| ext == "rs") {
                files.push(path);
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    visit(root, &mut files).map_err(|e| format!("{}: {e}", root.display()))?;
    files.sort();
    let mut candidates = Vec::new();
    let mut rejected = BTreeMap::new();
    for path in files {
        let name = path.strip_prefix(root).unwrap().display().to_string();
        match compile(&path, graph) {
            Ok(_) => candidates.push(name),
            Err(reason) => {
                rejected.insert(
                    name,
                    reason.lines().next().unwrap_or("unsupported").to_owned(),
                );
            }
        }
    }
    Ok(serde_json::json!({"candidates":candidates,"rejected":rejected}).to_string())
}

/// Automatic replacement cannot depend on a hand-written cfg shim. Only
/// consider files with an unconditional API and a private representation.
fn standalone(
    input: &str,
    path: &std::path::Path,
    graph: &crate::link::Graph,
) -> Res<(String, Vec<std::path::PathBuf>)> {
    use flux_syntax::ast::{AstNode, Item};
    let parsed = flux_syntax::parse_source_file(input);
    let mut exported = false;
    for item in parsed.source_file().items() {
        match item {
            Item::Use(u) if u.visibility().is_none() => {}
            Item::Module(m) if m.visibility().is_none() => {}
            Item::Fn(f) if f.const_token().is_none() => {
                if let Some(vis) = f.visibility() {
                    if vis.syntax().text() != "pub" {
                        return Err("restricted visibility".into());
                    }
                    exported = true;
                }
            }
            Item::Struct(s)
                if s.attrs().next().is_none()
                    && s.record_field_list().is_some_and(|fields| {
                        fields.fields().all(|f| f.visibility().is_none())
                    }) => {}
            _ => return Err("requires more than free functions and opaque records".into()),
        }
    }
    if !exported {
        return Err("no public functions".into());
    }
    let sources = crate::source::Sources::linked(input, path, graph, true)?;
    let bindings = crate::emit_program(&sources.text, Some(&sources), crate::Target::Native)?;
    Ok((bindings, sources.linked_files().to_vec()))
}

/// Probe a library and its unconditional file modules. Only the first level
/// is considered, so an accepted boundary can never overlap another one.
pub fn partition(paths: &[String], graph: &crate::link::Graph) -> Res {
    use flux_syntax::ast::Item;
    use std::{fs, path::Path};
    let mut report = BTreeMap::new();
    let mut record = |owner: &Path, path: &Path, result: Res<(String, Vec<std::path::PathBuf>)>| {
        let value = match result {
            Ok((code, files)) => serde_json::json!({"owner":owner,"bindings":code,"imports":files}),
            Err(reason) => serde_json::json!({"reason":reason.lines().next()}),
        };
        report.insert(path.display().to_string(), value);
    };
    for path in paths {
        let path = Path::new(path);
        let input = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let root = standalone(&input, path, graph);
        if root.is_err() {
            let dir = path.parent().unwrap();
            let parsed = flux_syntax::parse_source_file(&input);
            for item in parsed.source_file().items() {
                if let Item::Module(m) = item
                    && m.item_list().is_none()
                    && m.attrs().next().is_none()
                    && let Some(name) = m.name()
                {
                    let Ok(file) = crate::link::child(dir, name.text()) else {
                        continue;
                    };
                    if file.is_file() && !file.is_symlink() {
                        let result = fs::read_to_string(&file)
                            .map_err(|e| e.to_string())
                            .and_then(|source| standalone(&source, &file, graph));
                        record(path, &file, result);
                    }
                }
            }
        }
        record(path, path, root);
    }
    serde_json::to_string(&report).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn automatic_partitions_require_an_unconditional_opaque_api() {
        for src in [
            "pub fn f(s:&[u16])->usize{s.len()}",
            "pub struct R { pub field:u32 } pub fn new()->R{R{field:3}}",
            "#[cfg(feature=\"dom\")] pub fn n()->u32{1}",
            "pub const fn n()->u32{1}",
            "pub use super::*; pub fn n()->u32{1}",
            "pub(crate) fn helper(){} pub fn exposed(){}",
            "pub fn color()->Option<[u8;5]>{None}",
        ] {
            assert!(
                super::standalone(src, "lib.rs".as_ref(), &Default::default()).is_err(),
                "{src}"
            );
        }
        assert!(
            super::standalone(
                include_str!("../collections.rs"),
                "lib.rs".as_ref(),
                &Default::default()
            )
            .is_ok()
        );
    }
}
