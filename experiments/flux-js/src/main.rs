//! A small JavaScript target for Flux's typed, initialization-checked MIR.
mod bindings;
mod js;
mod stdlib;

#[cfg(test)]
mod survey;
#[cfg(test)]
mod tests;

use std::{env, fmt::Write, fs, process::ExitCode};

use flux_hir::{Diagnostic, Visibility};
use flux_syntax::{
    SyntaxKind,
    ast::{AstNode, Attr, Item, PtrType},
};

fn main() -> ExitCode {
    match run() {
        Ok(module) => {
            print!("{module}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("flux-js: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<String, String> {
    let args: Vec<_> = env::args().skip(1).collect();
    let read = |path: &str| fs::read_to_string(path).map_err(|e| format!("{path}: {e}"));
    let source = match args.as_slice() {
        [flag, path, spec] if flag == "--view" => {
            let bindings: Vec<[String; 2]> =
                serde_json::from_str(spec).map_err(|e| e.to_string())?;
            if bindings.is_empty() {
                return Err("missing model initializer".into());
            }
            return emit(&read(path)?, &bindings);
        }
        [flag] if flag == "--counter" => {
            bindings::counter(include_str!("../../../crates/rxui/examples/counter.rs"))?
        }
        [flag, path] if flag == "--form" => bindings::form(&read(path)?)?,
        [path] => read(path)?,
        _ => {
            return Err(
                "expected FILE.rs, --view MODEL.rs BINDINGS, --form VIEW.rs or --counter".into(),
            );
        }
    };
    compile(&source)
}

fn check(errors: &[Diagnostic]) -> Result<(), String> {
    if let Some(d) = errors.first() {
        return Err(format!("at {:?}: {}", d.range, d.message));
    }
    Ok(())
}

fn compile(source: &str) -> Result<String, String> {
    emit(source, &[])
}

fn emit(source: &str, bindings: &[[String; 2]]) -> Result<String, String> {
    let parsed = flux_syntax::parse_source_file(source);
    if let Some(error) = parsed.errors().first() {
        return Err(format!("{error:?}"));
    }
    let file = parsed.source_file();
    if parsed
        .root()
        .tokens()
        .any(|token| token.kind() == SyntaxKind::UNSAFE_KW)
        || parsed
            .root()
            .descendants()
            .any(|node| Attr::cast(node).is_some() || PtrType::cast(node).is_some())
        || !file.items().all(|item| match item {
            Item::Fn(f) => {
                f.body().is_some()
                    && f.generic_param_list().is_none()
                    && f.abi().is_none()
                    && f.async_token().is_none()
            }
            Item::Struct(s) => s.record_field_list().is_some() && s.generic_param_list().is_none(),
            _ => false,
        })
    {
        return Err("expected safe, non-generic functions and named data records".into());
    }
    let (db, _, hir) = flux_hir::lower_text("input.rs", source);
    check(&db.syntax_errors())?;
    check(&hir.diagnostics)?;
    let typed = flux_mir::check_file(&hir);
    check(&typed.diagnostics)?;
    let mir = flux_mir::build_file(&hir, &typed);
    check(&mir.diagnostics)?;

    let functions: Vec<_> = hir
        .items
        .functions
        .iter()
        .filter(|(id, _)| hir.is_program(*id))
        .collect();
    let records = hir
        .items
        .structs
        .iter()
        .skip(hir.items.core.structs as usize);
    if functions.len() + records.len() != file.items().count() {
        return Err("expected only top-level functions and records".into());
    }
    for (id, record) in records {
        let name = record.name.as_str();
        if matches!(
            name,
            "String"
                | "Vec"
                | "Chars"
                | "Iter"
                | "IntoIter"
                | "Option"
                | "Result"
                | "Global"
                | "ParseIntError"
        ) {
            return Err(format!("reserved library type {name}"));
        }
        for &field in typed.sigs.structs[id] {
            if !stdlib::owned(field) {
                return Err(format!("unsupported field type {field} in {name}"));
            }
        }
    }
    if !bindings.is_empty() {
        let exports = functions
            .iter()
            .filter(|(_, f)| matches!(f.loc.vis, Visibility::Public))
            .filter_map(|(id, f)| mir.bodies.get(*id).map(|body| (f.name.as_str(), body)))
            .collect();
        bindings::check_view(bindings, &exports, hir.items.core.structs as usize)?;
    }
    let mut js = String::new();
    let mut helpers = stdlib::Helpers::default();
    for (id, f) in functions {
        let name = f.name.to_string();
        let body = mir
            .bodies
            .get(id)
            .ok_or_else(|| format!("missing body for {name}"))?;
        let symbol = format!("f{}", id.index());
        js::Emitter {
            body,
            hir: &hir,
            sigs: &typed.sigs,
        }
        .function(&mut js, &symbol, &mut helpers)
        .map_err(|e| format!("in {name}: {e}"))?;
        if matches!(f.loc.vis, Visibility::Public) {
            if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                return Err(format!("unsupported export name {name}"));
            }
            writeln!(js, "export {{ {symbol} as {name} }};").unwrap();
        }
    }
    if js.is_empty() {
        return Err("no functions in input".into());
    }
    helpers.emit(&mut js);
    Ok(js)
}
