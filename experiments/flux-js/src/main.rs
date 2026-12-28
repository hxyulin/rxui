//! A small JavaScript target for Flux's typed, initialization-checked MIR.
mod align;
mod bindings;
mod classify;
mod flow;
mod fusion;
mod js;
mod link;
mod measure;
mod native;
mod reach;
mod sidecar;
mod source;
mod stdlib;
mod storage;
mod types;
mod words;

#[cfg(test)]
mod survey;
#[cfg(test)]
mod tests;

use std::{env, fmt::Write, fs, process::ExitCode};

use flux_hir::{Diagnostic, FunctionId, Hir, Visibility};
use flux_syntax::ast::{AstNode, Attr, Item, PtrType};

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
    let mut graph = link::Graph::default();
    let mut args = args.as_slice();
    if let [flag, json, rest @ ..] = args
        && flag == "--imports"
    {
        graph.edges = serde_json::from_str(json).map_err(|e| e.to_string())?;
        args = rest;
    }
    if let [flag, json, rest @ ..] = args
        && flag == "--sidecars"
    {
        graph.sidecars = serde_json::from_str(json).map_err(|e| e.to_string())?;
        args = rest;
    }
    if let [flag, json, rest @ ..] = args
        && flag == "--features"
    {
        graph.features = serde_json::from_str(json).map_err(|e| e.to_string())?;
        args = rest;
    }
    if let [flag, json, rest @ ..] = args
        && flag == "--registry"
    {
        graph.registry = serde_json::from_str(json).map_err(|e| e.to_string())?;
        args = rest;
    }
    if let [flag, json, rest @ ..] = args
        && flag == "--editions"
    {
        graph.editions = serde_json::from_str(json).map_err(|e| e.to_string())?;
        args = rest;
    }
    if let [flag, json, rest @ ..] = args
        && flag == "--module-trees"
    {
        graph.module_trees = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if graph
            .module_trees
            .iter()
            .any(|path| graph.sidecars.contains_key(path))
        {
            return Err("cannot combine a module tree and a sidecar for the same library".into());
        }
        args = rest;
    }
    if let [flag, json, rest @ ..] = args
        && flag == "--references"
    {
        graph.references = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if !graph
            .references
            .keys()
            .all(|lib| graph.module_trees.contains(lib))
        {
            return Err("reference sources require a module tree".into());
        }
        args = rest;
    }
    let read = |path: &str| fs::read_to_string(path).map_err(|e| format!("{path}: {e}"));
    let source = match args {
        [flag, lib] if flag == "--expand-crate" => {
            return sidecar::module_tree(lib.as_ref(), &graph);
        }
        [flag, lib, adapter] if flag == "--expand-sidecar" => {
            return sidecar::expand(lib.as_ref(), adapter.as_ref(), &graph);
        }
        [flag, paths @ ..] if flag == "--partition" => return native::partition(paths, &graph),
        [flag, path] if flag == "--native" => return native::compile(path.as_ref(), &graph),
        [flag, root] if flag == "--candidates" => return native::candidates(root.as_ref(), &graph),
        [flag, path] if flag == "--bin" => return binary(&read(path)?),
        [flag, path] if flag == "--module" => {
            let input = read(path)?;
            if graph.edges.is_empty() {
                return module(&input, path.as_ref());
            }
            let sources = source::Sources::linked(&input, path.as_ref(), &graph, false)?;
            return emit_program(&sources.text, Some(&sources), Target::Module(&[]));
        }
        [flag, path, view, constructor] if flag == "--app" || flag == "--app-root" => {
            let path = std::path::Path::new(path);
            let input = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
            return app_in(&input, path, view, constructor, flag == "--app-root");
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
                "expected FILE.rs, --bin FILE.rs, --expand-sidecar LIB.rs ADAPTER.rs, --module FILE.rs, --native FILE.rs, --candidates DIR, --partition LIB.rs..., --app VIEW.rs TYPE CONSTRUCTOR, --app-root ROOT.rs TYPE CONSTRUCTOR, --view MODEL.rs BINDINGS, --form VIEW.rs or --counter".into(),
            );
        }
    };
    compile(&source)
}

/// Compile the builder and callbacks together. Skip platform entry points,
/// RXUI imports and native tests. Flux checks the remaining items.
#[cfg(test)]
fn application(source: &str, view: &str, constructor: &str) -> Result<String, String> {
    app_in(
        source,
        std::path::Path::new("view.rs"),
        view,
        constructor,
        false,
    )
}

fn app_in(
    source: &str,
    path: &std::path::Path,
    view: &str,
    constructor: &str,
    direct: bool,
) -> Result<String, String> {
    let identifier = |s: &str| {
        s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    };
    if !identifier(view) || !identifier(constructor) {
        return Err("expected a view type and a zero-argument constructor name".into());
    }
    // A root written against the embedded UI API can let Flux resolve
    // local modules itself. Other apps still need RXUI import rewriting.
    let sources = (!direct)
        .then(|| source::Sources::prepare(source, path))
        .transpose()?;
    let mut program = sources
        .as_ref()
        .map_or(source, |s| s.text.as_str())
        .to_owned();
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
    let bindings = [["init".into(), "rx_init".into()]];
    let target = Target::App(&bindings);
    if let Some(sources) = &sources {
        emit_program(&program, Some(sources), target)
    } else {
        emit_files(&program, path, target)
    }
    .map_err(|error| {
        format!(
            "building {view}::{constructor}() from {}: {error}",
            path.display()
        )
    })
}

fn check(errors: &[Diagnostic], sources: Option<&source::Sources>) -> Result<(), String> {
    if let Some(d) = errors.first() {
        if let Some(sources) = sources {
            return Err(format!(
                "{}: {}",
                sources.location(d.range.start() as usize),
                d.message
            ));
        }
        return Err(format!("at {:?}: {}", d.range, d.message));
    }
    Ok(())
}

fn module(input: &str, path: &std::path::Path) -> Result<String, String> {
    let sources = source::Sources::module(input, path)?;
    emit_program(&sources.text, Some(&sources), Target::Module(&[]))
}

fn compile(source: &str) -> Result<String, String> {
    emit(source, &[])
}

fn emit(source: &str, bindings: &[[String; 2]]) -> Result<String, String> {
    emit_program(source, None, Target::Module(bindings))
}

fn binary(source: &str) -> Result<String, String> {
    emit_program(source, None, Target::Binary)
}

enum Target<'a> {
    Binary,
    Module(&'a [[String; 2]]),
    App(&'a [[String; 2]]),
    Native,
}

// Flux owns standalone code generation. Keep linking and RXUI view bindings here.
fn flux_module(
    compiler: &std::ffi::OsStr,
    source: &str,
    sources: Option<&source::Sources>,
) -> Result<String, String> {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let mut cmd = Command::new(compiler);
    cmd.args([
        "build",
        "--emit",
        "js",
        "--crate-type",
        "lib",
        "-o",
        "-",
        "-",
    ]);
    if let Some(sources) = sources {
        let editions = sources.edition_changes();
        if !editions.is_empty() {
            cmd.arg("--pattern-editions").arg(editions.join(","));
        }
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start {compiler:?}: {e}"))?;
    let written = child.stdin.take().unwrap().write_all(source.as_bytes());
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "fluxc failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    written.map_err(|e| e.to_string())?;
    String::from_utf8(output.stdout).map_err(|e| e.to_string())
}

fn emit_program(
    source: &str,
    sources: Option<&source::Sources>,
    target: Target<'_>,
) -> Result<String, String> {
    if matches!(target, Target::Module([]))
        && let Some(compiler) = env::var_os("RXUI_FLUXC")
    {
        return flux_module(&compiler, source, sources);
    }
    let parsed = flux_syntax::parse_source_file(source);
    if let Some(error) = parsed.errors().first() {
        return Err(format!("{error:?}"));
    }
    let lowered = align::web_layout(source, &parsed);
    let source = lowered.as_deref().unwrap_or(source);
    let parsed = if lowered.is_some() {
        flux_syntax::parse_source_file(source)
    } else {
        parsed
    };
    let aligned = align::check(&parsed)?;
    check_syntax(&parsed, sources.is_some())?;
    let (db, _, hir) = flux_hir::lower_text("input.rs", source);
    check(&db.syntax_errors(), sources)?;
    emit_hir(hir, sources, target, aligned, |errors| {
        check(errors, sources)
    })
}

fn emit_files(source: &str, path: &std::path::Path, target: Target<'_>) -> Result<String, String> {
    let (db, root, hir) = flux_hir::lower_text(path, source);
    let diagnose = |errors: &[Diagnostic]| {
        if let Some(d) = errors.first() {
            if let Some((_, file)) = db.files().find(|(id, _)| *id == d.file) {
                let (line, column) = file.text_position(d.range.start());
                return Err(format!(
                    "{}:{line}:{column}: {}",
                    file.path.display(),
                    d.message
                ));
            }
            return Err(format!("at {:?}: {}", d.range, d.message));
        }
        Ok(())
    };
    diagnose(&db.syntax_errors())?;
    let mut aligned = false;
    // The database starts with Flux's embedded libraries. Check each
    // physical application file once, starting at the supplied root.
    for (_, file) in db
        .files()
        .skip_while(|(id, _)| *id != root)
        .filter(|(_, f)| f.expansion_of.is_none())
    {
        check_syntax(&file.parse, true)?;
        aligned |= align::check(&file.parse)?;
    }
    emit_hir(hir, None, target, aligned, diagnose)
}

fn emit_hir(
    mut hir: Hir,
    sources: Option<&source::Sources>,
    target: Target<'_>,
    aligned: bool,
    diagnose: impl Fn(&[Diagnostic]) -> Result<(), String>,
) -> Result<String, String> {
    diagnose(&hir.diagnostics)?;
    if let Some(sources) = sources {
        sources.pattern_editions(&mut hir)?;
    }
    let typed = flux_mir::check_file(&hir);
    diagnose(&typed.diagnostics)?;
    let mir = flux_mir::build_file(&hir, &typed);
    diagnose(&mir.diagnostics)?;
    check_items(&hir)?;

    let mut program = types::Program::new(&hir, &typed.sigs, &mir);
    align::pointer::check_unsafe(&program, &typed)?;
    program.align = aligned;
    emit_checked(program, target)
}

// Both standalone programs and the RXUI adapters start with the same
// checked Flux MIR. Select roots here without rewriting Rust visibility.
fn emit_checked(mut program: types::Program<'_>, target: Target<'_>) -> Result<String, String> {
    let hir = program.hir;
    let mir = program.mir;
    let mut bridge = matches!(target, Target::Native).then(native::Bindings::default);
    let app = matches!(target, Target::App(_));
    let binary = matches!(target, Target::Binary);
    let bindings = match target {
        Target::Module(bindings) | Target::App(bindings) => bindings,
        _ => &[],
    };
    program.app = app;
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
    let mut entries = Vec::new();
    let mut entry = None;
    // Generic functions are compiled where a call gives them types.
    for id in functions {
        let f = &hir.items.functions[id];
        let sig = &program.sigs.fns[id];
        let generic =
            !f.generics.is_empty() || sig.params.iter().chain([&sig.ret]).any(|t| t.has_params());
        if binary {
            if f.name.as_str() == "main" {
                if generic || !sig.params.is_empty() || sig.ret != flux_ty::Ty::UNIT {
                    return Err("expected a non-generic fn main() returning ()".into());
                }
                entry = Some(program.name(instance(id)));
            }
            continue;
        }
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
        let mut symbol = program.name(instance(id));
        if let Some(bridge) = &mut bridge {
            symbol = bridge
                .function(&program, name, &sig.params, sig.ret, symbol)
                .map_err(|e| format!("in {name}: {e}"))?;
        }
        if app {
            entries.push(format!("{name}:{symbol}"));
        } else {
            writeln!(js, "export{{{symbol} as {name}}};").unwrap();
        }
    }
    if binary && entry.is_none() {
        return Err("missing fn main()".into());
    }
    let render =
        |instance: flux_ty::Instance, symbol: &str, out: &mut String| -> Result<(), String> {
            let f = &hir.items.functions[instance.function];
            if app && top(instance.function) {
                let body = match f.name.as_str() {
                    "rx_share" => Some("(slot){return observe(slot)}"),
                    "rx_download" => Some("(name,text){download(name,text)}"),
                    "rx_control" => Some("(ui,value){return ui.child(observe(value))}"),
                    "rx_send" => Some("(slot,action,args){send(slot,action,args)}"),
                    "rx_same" => Some("(a,b){return a===b}"),
                    _ => None,
                };
                if let Some(body) = body {
                    writeln!(out, "function {symbol}{body}").unwrap();
                    return Ok(());
                }
            }
            let exported = !binary
                && instance.args.is_empty()
                && top(instance.function)
                && public(instance.function);
            if let Some(count) = classify::emit(&program, instance) {
                writeln!(out, "function {symbol}(v1){{return {count}}}").unwrap();
                return Ok(());
            }
            js::Emitter::new(&program, instance)
                .and_then(|emitter| emitter.function(out, symbol, exported))
                .map_err(|e| format!("in {}: {e}", hir.items.function_path(f)))
        };
    // Generic builders often specialize to identical JavaScript for many
    // different closures. Compare exact bodies and re-emit against canonical
    // symbols so literals and user properties are never rewritten.
    let mut bodies = std::collections::HashMap::<String, String>::new();
    let mut unique = Vec::new();
    let mut shared = false;
    let mut features = std::collections::BTreeSet::new();
    while let Some((instance, symbol)) = program.next_queued() {
        let start = js.len();
        render(instance, &symbol, &mut js)?;
        if app {
            // The bundler can prune a control if its builder is unreachable.
            // A same-named user function only retains an extra feature.
            features.insert(hir.items.functions[instance.function].name.as_str());
            if !top(instance.function) {
                let body = &js[start + "function ".len() + symbol.len()..];
                if let Some(other) = bodies.get(body) {
                    program.share(instance, other);
                    shared = true;
                    continue;
                }
                bodies.insert(body.to_owned(), symbol.clone());
            }
            unique.push((instance, symbol));
        }
    }
    if js.is_empty() {
        return Err("no functions in input".into());
    }
    if shared {
        js.clear();
        for (instance, symbol) in unique {
            render(instance, &symbol, &mut js)?;
        }
    }
    program.emit_tables(&mut js);
    js.push_str(&stdlib::helpers(&program.helpers()));
    if let Some(symbol) = entry {
        writeln!(js, "{symbol}();").unwrap();
    }
    if app || !bindings.is_empty() {
        if program.maps.get() {
            features.insert("rx_maps");
        }
        let flags = serde_json::to_string(&features).map_err(|e| e.to_string())?;
        if !app {
            return Ok(format!("// rxui {flags}\n{js}"));
        }
        return Ok(format!(
            "// rxui {flags}\nexport function rx_create(observe=x=>x,download,send){{\n{js}return {{{}}}}}\nexport const {{rx_init,rx_build}}=rx_create();\n",
            entries.join(",")
        ));
    }
    if let Some(bridge) = bridge {
        return bridge.finish(&js);
    }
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

fn check_syntax(parsed: &flux_syntax::Parse, modules: bool) -> Result<(), String> {
    let root = parsed.root();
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
            if !name
                .is_some_and(|name| ATTRIBUTES.contains(&name) || modules && name == "macro_use")
            {
                return Err(format!("unsupported attribute {}", attr.syntax().text()));
            }
        }
        if matches!(
            Item::cast(node),
            Some(Item::ExternBlock(_) | Item::ExternCrate(_) | Item::Union(_))
        ) || (!modules && matches!(Item::cast(node), Some(Item::Module(_))))
        {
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
