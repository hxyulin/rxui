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
        [flag, path, view, constructor] if flag == "--app" => {
            return application(&read(path)?, view, constructor);
        }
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
                "expected FILE.rs, --app VIEW.rs TYPE CONSTRUCTOR, --view MODEL.rs BINDINGS, --form VIEW.rs or --counter".into(),
            );
        }
    };
    compile(&source)
}

/// Compile the builder and callbacks together. Skip platform entry points,
/// RXUI imports and native tests. Flux checks the remaining items.
fn application(source: &str, view: &str, constructor: &str) -> Result<String, String> {
    let identifier = |s: &str| {
        s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    };
    if !identifier(view) || !identifier(constructor) {
        return Err("expected a view type and a zero-argument constructor name".into());
    }
    let syntax = flux_syntax::parse_source_file(source);
    if let Some(error) = syntax.errors().first() {
        return Err(format!("{error:?}"));
    }
    // Keep the input's byte offsets intact for diagnostics. Append the UI
    // definitions after the user's code, so errors in it point into the file.
    let mut program = source.to_owned();
    for item in syntax.source_file().items() {
        let text = item.syntax().text();
        match item {
            Item::Fn(f)
                if f.name().is_some_and(|name| name.text() == "main")
                    || f.syntax()
                        .children()
                        .filter_map(Attr::cast)
                        .any(|a| a.syntax().text() == "#[test]") => {}
            Item::Use(_) if text.trim_start().starts_with("use rxui::") => {}
            _ => continue,
        }
        let range = item.syntax().raw_range();
        program.replace_range(
            range.start() as usize..range.end() as usize,
            &" ".repeat(text.len()),
        );
    }
    writeln!(program, "\n{}", include_str!("../ui.rs")).unwrap();
    writeln!(
        program,
        "pub fn rx_init() -> {view} {{ {view}::{constructor}() }}"
    )
    .unwrap();
    writeln!(
        program,
        "pub fn rx_build(v: &{view}, ui: &mut Ui<'_, {view}>) {{ v.build(ui) }}"
    )
    .unwrap();
    emit_program(&program, &[["init".into(), "rx_init".into()]], true)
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
    emit_program(source, bindings, false)
}

fn emit_program(source: &str, bindings: &[[String; 2]], app: bool) -> Result<String, String> {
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
        .filter(|&id| {
            !app || matches!(
                hir.items.functions[id].name.as_str(),
                "rx_init" | "rx_build"
            )
        })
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
        // Only the injected UI prelude has these host functions. Ordinary
        // model code with the same names must keep its own implementations.
        if app && top(instance.function) {
            let body = match f.name.as_str() {
                "rx_share" => Some("(slot){return slot}"),
                "rx_same" => Some("(a,b){return a===b}"),
                _ => None,
            };
            if let Some(body) = body {
                writeln!(js, "function {symbol}{body}").unwrap();
                continue;
            }
        }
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
