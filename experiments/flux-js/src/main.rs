//! A small JavaScript target for Flux's typed, initialization-checked MIR.
mod bindings;
mod js;
mod stdlib;
mod types;

#[cfg(test)]
mod survey;
#[cfg(test)]
mod tests;

use std::{env, fmt::Write, fs, process::ExitCode};

use flux_hir::{Diagnostic, FunctionId, Hir, Visibility};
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
    check_syntax(&parsed)?;
    let (db, _, hir) = flux_hir::lower_text("input.rs", source);
    check(&db.syntax_errors())?;
    check(&hir.diagnostics)?;
    let typed = flux_mir::check_file(&hir);
    check(&typed.diagnostics)?;
    let mir = flux_mir::build_file(&hir, &typed);
    check(&mir.diagnostics)?;
    check_items(&hir)?;

    let program = types::Program::new(&hir, &typed.sigs, &mir);
    let top = |id: FunctionId| {
        let module = &hir.items.modules[hir.items.functions[id].loc.module];
        hir.items.functions[id].owner.is_none()
            && hir.items.functions[id].ctor.is_none()
            && module.parent.is_none()
            && module.block.is_none()
    };
    let public = |id: FunctionId| matches!(hir.items.functions[id].loc.vis, Visibility::Public);
    let functions: Vec<_> = hir
        .items
        .functions
        .iter()
        .map(|(id, _)| id)
        .filter(|&id| hir.is_program(id) && top(id))
        .collect();
    if !bindings.is_empty() {
        let exports = functions
            .iter()
            .filter(|&&id| public(id))
            .filter_map(|&id| {
                let body = mir.bodies.get(id)?;
                Some((hir.items.functions[id].name.as_str(), body))
            })
            .collect();
        bindings::check_view(bindings, &exports, hir.items.core.structs as usize)?;
        let model = exports[bindings[0][1].as_str()].locals[flux_mir::Body::RETURN].ty;
        if let types::Kind::Record(id) = program.kind(model) {
            for (i, field) in hir.items.structs[id].fields.iter().enumerate() {
                let ty = program.field(model, 0, i);
                // Other changes would leave a binding showing an old value.
                if !program.tracked(ty) {
                    return Err(format!("unsupported model field {}: {ty}", field.name));
                }
            }
        }
    }

    let mut js = String::new();
    // Generic functions are compiled where a call gives them types.
    for id in functions {
        let f = &hir.items.functions[id];
        let sig = &typed.sigs.fns[id];
        let generic =
            !f.generics.is_empty() || sig.params.iter().chain([&sig.ret]).any(|t| t.has_params());
        if !public(id) {
            if !generic {
                program.name(instance(id));
            }
            continue;
        }
        let name = f.name.as_str();
        if generic {
            return Err(format!("generic export {name}"));
        }
        if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err(format!("unsupported export name {name}"));
        }
        for &ty in sig.params.iter().chain([&sig.ret]) {
            if !program.exportable(program.normalize(ty)) {
                return Err(format!("in {name}: unsupported type {ty} in an export"));
            }
        }
        writeln!(js, "export{{{} as {name}}};", program.name(instance(id))).unwrap();
    }
    while let Some((instance, symbol)) = program.next_queued() {
        let f = &hir.items.functions[instance.function];
        let exported =
            instance.args.is_empty() && top(instance.function) && public(instance.function);
        js::Emitter::new(&program, instance)
            .and_then(|emitter| emitter.function(&mut js, &symbol, exported))
            .map_err(|e| format!("in {}: {e}", hir.items.function_path(f)))?;
    }
    if js.is_empty() {
        return Err("no functions in input".into());
    }
    js.push_str(&stdlib::helpers(&program.helpers()));
    Ok(js)
}

fn instance(function: FunctionId) -> flux_ty::Instance {
    flux_ty::Instance {
        function,
        args: &[],
    }
}

/// Attributes that change no behavior the generated code relies on.
const ATTRIBUTES: &[&str] = &[
    "allow",
    "cold",
    "default",
    "deny",
    "derive",
    "doc",
    "expect",
    "forbid",
    "inline",
    "macro_export",
    "must_use",
    "non_exhaustive",
    "repr",
    "track_caller",
    "warn",
];

fn check_syntax(parsed: &flux_syntax::Parse) -> Result<(), String> {
    let root = parsed.root();
    if root.tokens().any(|t| t.kind() == SyntaxKind::UNSAFE_KW) {
        return Err("unsafe code".into());
    }
    for node in root.descendants() {
        if PtrType::cast(node).is_some() {
            return Err("raw pointer type".into());
        }
        if let Some(attr) = Attr::cast(node) {
            let text = attr
                .syntax()
                .text()
                .trim_start_matches(['#', '!', '[', ' ']);
            let name = text
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .next();
            if !name.is_some_and(|name| ATTRIBUTES.contains(&name)) {
                return Err(format!("unsupported attribute {}", attr.syntax().text()));
            }
        }
        if matches!(
            Item::cast(node),
            Some(Item::ExternBlock(_) | Item::ExternCrate(_) | Item::Module(_) | Item::Union(_))
        ) {
            let text = node.text().lines().next().unwrap_or_default();
            return Err(format!("unsupported item {text}"));
        }
    }
    Ok(())
}

fn check_items(hir: &Hir) -> Result<(), String> {
    for (_, imp) in hir.items.impls.iter().skip(hir.items.core.impls as usize) {
        // JavaScript has no point where a value is dropped.
        if imp.trait_.is_some_and(|t| {
            hir.items.traits[t]
                .lang
                .is_some_and(|lang| lang.as_str() == "drop")
        }) {
            return Err("custom destructor".into());
        }
    }
    for (id, f) in hir.items.functions.iter() {
        if hir.is_program(id) && (f.is_unsafe || f.is_extern || f.is_async) {
            return Err(format!("unsupported kind of function {}", f.name));
        }
    }
    Ok(())
}
