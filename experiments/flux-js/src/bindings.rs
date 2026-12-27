//! Type check model bindings and lift the two original callback patterns.
use crate::stdlib;
use flux_mir::Body;
use flux_syntax::ast::{AstNode, Expr, MethodCallExpr, Pat, RecordExprField};
use flux_ty::{Mutability, Ty, TyKind};
use std::{collections::BTreeMap, fmt::Write};

/// Every action and reader must agree with the initializer on the exact
/// record type. JavaScript arity alone cannot distinguish an edit from a read.
pub fn check_view(
    bindings: &[[String; 2]],
    exports: &BTreeMap<&str, &Body>,
    first_record: usize,
) -> Result<(), String> {
    let lookup = |name: &str| {
        exports
            .get(name)
            .copied()
            .ok_or_else(|| format!("missing exported function {name}"))
    };
    let [kind, name] = bindings.first().ok_or("missing model initializer")?;
    let init = lookup(name)?;
    let model = init.locals[Body::RETURN].ty;
    if kind != "init"
        || init.param_count != 0
        || !matches!(model.kind(), TyKind::Adt(id,[]) if id.strukt.index()>=first_record)
    {
        return Err("expected an initializer returning a data record".into());
    }
    let is_text = |t: Ty| stdlib::string(t) || stdlib::named(t, "String");
    for [kind, name] in &bindings[1..] {
        let f = lookup(name)?;
        let output = f.locals[Body::RETURN].ty;
        let mut params = f.params().map(|id| f.locals[id].ty);
        let first = params.next().map(|ty| ty.kind());
        let reads = matches!(first,Some(TyKind::Ref(Mutability::Not,t)) if t==model);
        let writes =
            matches!(first,Some(TyKind::Ref(Mutability::Mut,t)) if t==model) && output == Ty::UNIT;
        let valid = match kind.as_str() {
            "each" => {
                reads
                    && matches!(output.kind(), TyKind::Adt(id,[item,alloc])
                        if id.name.as_str() == "Vec" && stdlib::named(*item, "String")
                            && stdlib::named(*alloc, "Global"))
            }
            "row_label" => {
                matches!(first, Some(TyKind::Ref(Mutability::Not, Ty::STR))) && is_text(output)
            }
            "row_text" => reads && params.next().is_some_and(stdlib::string) && is_text(output),
            "row_click" => writes && params.next().is_some_and(stdlib::string),
            "text" => reads && is_text(output),
            "error" => {
                reads
                    && matches!(output.kind(),TyKind::Adt(id,[t]) if id.name.as_str()=="Option" && is_text(*t))
            }
            "disabled" | "when" | "checked" => reads && output == Ty::BOOL,
            "toggle" => writes && params.next() == Some(Ty::BOOL),
            "edit" => writes && params.next().is_some_and(|t| stdlib::named(t, "String")),
            "click" | "submit" => writes,
            _ => false,
        };
        if !valid || params.next().is_some() {
            return Err(format!(
                "{name} has the wrong signature for {kind} on {model}"
            ));
        }
    }
    Ok(())
}

pub fn counter(source: &str) -> Result<String, String> {
    let parsed = flux_syntax::parse_source_file(source);
    if let Some(error) = parsed.errors().first() {
        return Err(format!("{error:?}"));
    }
    let mut actions = String::new();
    let mut labels = Vec::new();
    for call in parsed.root().descendants().filter_map(MethodCallExpr::cast) {
        if call.name_ref().is_none_or(|n| n.text() != "on_click") {
            continue;
        }
        let (label, action) =
            button_action(call).ok_or("expected a counter button updating this.count")?;
        labels.push(label);
        actions.push_str(&action);
    }
    if labels != ["less", "more"] {
        return Err("expected the Less and More buttons".into());
    }
    Ok(actions)
}

fn only<T>(mut items: impl Iterator<Item = T>) -> Option<T> {
    let item = items.next()?;
    items.next().is_none().then_some(item)
}

fn button_action(call: MethodCallExpr<'_>) -> Option<(&'static str, String)> {
    let Expr::MethodCallExpr(button) = call.receiver()? else {
        return None;
    };
    if button.name_ref()?.text() != "button" || button.receiver()?.syntax().text() != "ui" {
        return None;
    }
    let label = match only(button.arg_list()?.args())?.syntax().text() {
        "\"Less\"" => "less",
        "\"More\"" => "more",
        _ => return None,
    };
    let Expr::ClosureExpr(handler) = only(call.arg_list()?.args())? else {
        return None;
    };
    let Expr::MethodCallExpr(update) = handler.body()? else {
        return None;
    };
    if update.name_ref()?.text() != "update" || update.receiver()?.syntax().text() != "this.count" {
        return None;
    }
    let action = lift(only(update.arg_list()?.args())?, label, "&mut i32", "()")?;
    Some((label, action))
}

fn lift(expr: Expr<'_>, name: &str, input: &str, output: &str) -> Option<String> {
    let Expr::ClosureExpr(callback) = expr else {
        return None;
    };
    let param = only(callback.param_list()?.params())?;
    let binding = param.pat()?;
    if !matches!(binding, Pat::IdentPat(_) | Pat::WildcardPat(_))
        || param.ty().is_some()
        || callback.ret_type().is_some()
        || callback.async_token().is_some()
    {
        return None;
    }
    let binding = binding.syntax().text();
    let body = callback.body()?.syntax().text();
    Some(format!(
        "pub fn {name}({binding}: {input}) -> {output} {{ {body} }}\n"
    ))
}

// Match constructor fields by Rust member, even if the view lays the controls
// out in a different order. Compile labels as literals so Flux decodes escapes.
pub fn form(source: &str) -> Result<String, String> {
    let parsed = flux_syntax::parse_source_file(source);
    if let Some(error) = parsed.errors().first() {
        return Err(format!("{error:?}"));
    }
    let mut checks = BTreeMap::new();
    for field in parsed
        .root()
        .descendants()
        .filter_map(RecordExprField::cast)
    {
        let Some(Expr::CallExpr(call)) = field.expr() else {
            continue;
        };
        if call
            .expr()
            .is_none_or(|c| c.syntax().text() != "Entry::new")
        {
            continue;
        }
        let key = field.name_ref().ok_or("missing entry name")?.text();
        let check = only(call.arg_list().ok_or("missing validator")?.args())
            .ok_or("expected one validator")?;
        if checks.insert(key, check).is_some() {
            return Err(format!("duplicate entry {key}"));
        }
    }
    let mut out = String::new();
    for (i, call) in parsed
        .root()
        .descendants()
        .filter_map(MethodCallExpr::cast)
        .filter(|c| c.name_ref().is_some_and(|n| n.text() == "field"))
        .enumerate()
    {
        let (label, key, accept) =
            field_args(call).ok_or("expected self.field(ui, label, &self.entry, predicate)")?;
        let check = checks
            .remove(key)
            .ok_or_else(|| format!("missing or repeated entry {key}"))?;
        writeln!(out, "pub fn label_{i}() -> &'static str {{ {label} }}").unwrap();
        out.push_str(
            &lift(check, &format!("check_{i}"), "&str", "Option<&'static str>")
                .ok_or_else(|| format!("unsupported validator for {key}"))?,
        );
        out.push_str(
            &lift(accept, &format!("accept_{i}"), "char", "bool")
                .ok_or_else(|| format!("unsupported input filter for {key}"))?,
        );
    }
    if out.is_empty() || !checks.is_empty() {
        return Err("expected one field per Entry::new validator".into());
    }
    Ok(out)
}

fn field_args(call: MethodCallExpr<'_>) -> Option<(&str, &str, Expr<'_>)> {
    let args: [Expr<'_>; 4] = call
        .arg_list()?
        .args()
        .collect::<Vec<_>>()
        .try_into()
        .ok()?;
    let [_, Expr::Literal(label), Expr::RefExpr(reference), accept] = args else {
        return None;
    };
    let Expr::FieldExpr(field) = reference.expr()? else {
        return None;
    };
    if field.expr()?.syntax().text() != "self" || call.receiver()?.syntax().text() != "self" {
        return None;
    }
    Some((label.syntax().text(), field.name_ref()?.text(), accept))
}

#[test]
fn repeated_controls_require_string_keys_and_scoped_actions() {
    let source = r#"
        pub struct List { names: Vec<String> }
        pub fn new() -> List { List { names: Vec::new() } }
        pub fn names(s: &List) -> Vec<String> { s.names.clone() }
        pub fn numbers(_s: &List) -> Vec<u32> { Vec::new() }
        pub fn label(key: &str) -> String { key.to_string() }
        pub fn text(_s: &List, key: &str) -> String { label(key) }
        pub fn add(s: &mut List, key: &str) { s.names.push(key.to_string()); }
        pub fn index(s: &mut List, i: usize) { s.names.remove(i); }
        pub fn clear(s: &mut List) { s.names.clear(); }
    "#;
    let check = |kind: &str, name: &str| {
        crate::emit(
            source,
            &[["init".into(), "new".into()], [kind.into(), name.into()]],
        )
    };
    for (kind, name) in [
        ("each", "names"),
        ("row_text", "text"),
        ("row_label", "label"),
        ("row_click", "add"),
    ] {
        check(kind, name).unwrap();
    }
    for (kind, name) in [
        ("each", "numbers"),
        ("each", "label"),
        ("row_text", "add"),
        ("row_label", "text"),
        ("row_click", "index"),
        ("row_click", "clear"),
        ("click", "add"),
    ] {
        let error = check(kind, name).unwrap_err();
        assert!(
            error.contains(&format!("wrong signature for {kind}")),
            "{error}"
        );
    }
}
