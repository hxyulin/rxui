//! Lift the two update closures from the counter's single `Value<i32>`
//! into a module that Flux can check independently.
use flux_syntax::ast::{AstNode, Expr, MethodCallExpr, Pat};

pub fn actions(source: &str) -> Result<String, String> {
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
            extract(call).ok_or("expected a counter button updating this.count")?;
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

fn extract(call: MethodCallExpr<'_>) -> Option<(&'static str, String)> {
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
    let Expr::ClosureExpr(callback) = only(update.arg_list()?.args())? else {
        return None;
    };
    let param = only(callback.param_list()?.params())?;
    let Pat::IdentPat(ident) = param.pat()? else {
        return None;
    };
    if param.ty().is_some() || callback.ret_type().is_some() {
        return None;
    }
    let binding = ident.syntax().text();
    let body = callback.body()?.syntax().text();
    Some((
        label,
        format!("pub fn {label}({binding}: &mut i32) {{ {body} }}\n"),
    ))
}
