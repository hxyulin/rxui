//! A small JavaScript target for Flux's typed, initialization-checked MIR.
mod bindings;
mod js;
mod text;

#[cfg(test)]
mod tests;

use std::{env, fmt::Write, fs, process::ExitCode};

use flux_hir::{Diagnostic, Visibility};
use flux_syntax::ast::Item;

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
        [flag] if flag == "--counter" => {
            bindings::counter(include_str!("../../../crates/rxui/examples/counter.rs"))?
        }
        [flag, path] if flag == "--form" => bindings::form(&read(path)?)?,
        [path] => read(path)?,
        _ => return Err("expected FILE.rs, --form VIEW.rs or --counter".into()),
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
    let parsed = flux_syntax::parse_source_file(source);
    if let Some(error) = parsed.errors().first() {
        return Err(format!("{error:?}"));
    }
    let file = parsed.source_file();
    if file.attrs().next().is_some()
        || !file.items().all(|item| {
            matches!(item,
                Item::Fn(f) if f.attrs().next().is_none() && f.body().is_some()
                    && f.generic_param_list().is_none() && f.abi().is_none()
                    && f.unsafe_token().is_none() && f.async_token().is_none()
            )
        })
    {
        return Err("expected only plain, non-generic Rust functions".into());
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
    if functions.len() != file.items().count() {
        return Err("expected only top-level functions".into());
    }
    let mut js = String::new();
    let mut helpers = text::Helpers::default();
    for (id, f) in functions {
        let name = f.name.to_string();
        let body = mir
            .bodies
            .get(id)
            .ok_or_else(|| format!("missing body for {name}"))?;
        let symbol = format!("f{}", id.index());
        js::function(&mut js, &symbol, body, &typed.sigs, &hir, &mut helpers)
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
