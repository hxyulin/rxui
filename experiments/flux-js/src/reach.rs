//! Conservative dependency slicing before Flux checks the linked module.
//! Follow names, not just calls: a function can be passed as a value or
//! referenced in a macro. Keep every visible overload of a live name.
use crate::link::Graph;
use flux_syntax::{
    SyntaxKind,
    ast::{self, AstNode, Item},
};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

fn ident(s: &str) -> &str {
    s.strip_prefix("r#").unwrap_or(s)
}

// Only free functions and inherent methods are candidates. In particular,
// trait implementations (including implicit Drop and operator calls) are roots.
fn collect<'a>(
    items: impl Iterator<Item = Item<'a>>,
    functions: &mut Vec<(&'a str, Range<usize>)>,
) {
    for item in items {
        match item {
            Item::Fn(f) => {
                if let Some(name) = f.name() {
                    let r = f.syntax().raw_range();
                    functions.push((ident(name.text()), r.start() as usize..r.end() as usize));
                }
            }
            Item::Module(m) => {
                if let Some(body) = m.item_list() {
                    collect(body.items(), functions);
                }
            }
            Item::Impl(i) if i.trait_ty().is_none() => {
                if let Some(body) = i.assoc_item_list() {
                    collect(body.items(), functions);
                }
            }
            _ => {}
        }
    }
}

#[derive(Default)]
pub struct Slice {
    dead: Vec<Range<usize>>,
    total: usize,
}

impl Slice {
    pub fn live(&self, at: usize) -> bool {
        self.dead
            .get(self.dead.partition_point(|r| r.end <= at))
            .is_none_or(|r| r.start > at)
    }

    pub fn prune(self, source: &mut String) {
        if self.total != 0 && std::env::var_os("RXUI_FLUX_REACH").is_some() {
            eprintln!(
                "flux reach: pruned {}/{} dependency functions",
                self.dead.len(),
                self.total
            );
        }
        for range in self.dead {
            // Preserve the byte offsets used by Sources::location.
            source.replace_range(range.clone(), &" ".repeat(range.len()));
        }
    }
}

pub struct Dependency {
    pub package: String,
    pub range: Range<usize>,
}

// Include transitive dependencies: a re-export or an inferred receiver type
// can refer to a crate whose extern name is absent from the caller's manifest.
fn visible<'a>(root: &'a str, graph: &'a Graph) -> HashSet<&'a str> {
    let mut seen = HashSet::new();
    let mut pending = vec![root];
    while let Some(package) = pending.pop() {
        if seen.insert(package)
            && let Some(edges) = graph.edges.get(package)
        {
            pending.extend(edges.values().map(String::as_str));
        }
    }
    seen
}

pub fn analyze(source: &str, deps: &[Dependency], graph: &Graph) -> Slice {
    if deps.is_empty() {
        return Slice::default();
    }
    let parsed = flux_syntax::parse_source_file(source);
    if !parsed.errors().is_empty() {
        return Slice::default();
    }
    let scope = |at: usize| {
        let i = deps.partition_point(|d| d.range.end <= at);
        deps.get(i).filter(|d| d.range.contains(&at)).map(|_| i)
    };
    let scopes: Vec<_> = deps.iter().map(|d| visible(&d.package, graph)).collect();
    let mut functions = Vec::new();
    collect(parsed.source_file().items(), &mut functions);
    functions.retain(|(_, r)| scope(r.start).is_some_and(|i| r.end <= deps[i].range.end));
    let mut definitions = HashMap::new();
    for (id, (name, r)) in functions.iter().enumerate() {
        let package = &deps[scope(r.start).unwrap()].package;
        definitions
            .entry(*name)
            .or_insert_with(Vec::new)
            .push((id, package.as_str()));
    }
    let mut edges = vec![Vec::new(); functions.len()];
    // Declaring an app function called 'run' is not a reference to every
    // dependency's 'run'. Macro token trees still contribute all identifiers.
    let declarations: HashSet<_> = parsed
        .root()
        .descendants()
        .filter_map(ast::Fn::cast)
        .filter_map(|f| f.name())
        .map(|name| name.syntax().raw_range().start())
        .collect();
    let mut pending = Vec::new();
    let mut next = 0;
    for token in parsed
        .root()
        .tokens()
        .filter(|t| t.lexical_kind() == SyntaxKind::IDENT)
    {
        let Some(targets) = definitions.get(ident(token.text())) else {
            continue;
        };
        if declarations.contains(&token.raw_range().start()) {
            continue;
        }
        let at = token.raw_range().start() as usize;
        while next < functions.len() && functions[next].1.end <= at {
            next += 1;
        }
        let references = if next < functions.len() && functions[next].1.contains(&at) {
            &mut edges[next]
        } else {
            &mut pending
        };
        let caller = scope(at);
        for &(id, package) in targets {
            if caller.is_none_or(|i| scopes[i].contains(package)) {
                references.push(id);
            }
        }
    }
    let mut live = vec![false; functions.len()];
    while let Some(id) = pending.pop() {
        if !live[id] {
            live[id] = true;
            pending.append(&mut edges[id]);
        }
    }
    Slice {
        total: functions.len(),
        dead: functions
            .into_iter()
            .zip(live)
            .filter_map(|((_, r), used)| (!used).then_some(r))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn slice(root: &str, dependency: &str) -> String {
        let mut text = format!("{root}\nmod lib {{ {dependency} }}");
        let dep = Dependency {
            package: "lib".into(),
            range: root.len()..text.len(),
        };
        analyze(&text, &[dep], &Graph::default()).prune(&mut text);
        text
    }

    #[test]
    fn only_visible_packages_contribute_candidates() {
        let mut source = "fn app(){left::run();right::read()}".to_owned();
        let mut deps = Vec::new();
        for (package, body) in [
            ("left", "pub fn run(){helper();get().bump()} fn helper(){}"),
            ("right", "pub fn read(){} unsafe fn helper(){}"),
            ("leaf", "struct Value; impl Value {fn bump(self){}}"),
        ] {
            let start = source.len();
            source.push_str(&format!("mod {package} {{ {body} }}"));
            deps.push(Dependency {
                package: package.into(),
                range: start..source.len(),
            });
        }
        let mut graph = Graph::default();
        for (from, to) in [("left", "middle"), ("middle", "leaf")] {
            graph
                .edges
                .entry(from.into())
                .or_default()
                .insert(to.into(), to.into());
        }
        analyze(&source, &deps, &graph).prune(&mut source);
        assert!(source.contains("fn bump") && source.contains("fn helper"));
        assert!(!source.contains("unsafe"));
    }

    #[test]
    fn preserves_implicit_calls_values_and_ambiguous_names() {
        let out = slice(
            "fn app(){let f = lib::callback; vec![lib::nested::entry()];}",
            r#"
            pub fn callback(){}
            pub mod nested {pub fn entry(){super::A.step();}}
            struct A; struct B;
            impl A { fn step(self){first()} }
            impl B { fn step(self){second()} }
            fn first(){} fn second(){}
            impl Drop for B { fn drop(&mut self){cleanup();} }
            fn cleanup(){}
            trait Draw { fn draw(){paint()} }
            fn paint(){}
            fn app() {abandoned()}
            fn abandoned(){unused()} fn unused(){abandoned()}
            "#,
        );
        for name in ["callback", "entry", "first", "second", "cleanup", "paint"] {
            assert!(out.contains(&format!("fn {name}(")), "{name}: {out}");
        }
        assert_eq!(out.matches("fn step").count(), 2);
        assert!(!out.contains("abandoned") && !out.contains("unused"));
    }

    #[test]
    fn recursive_functions_and_raw_names_preserve_byte_offsets() {
        let source = "fn unused(){let _ = \"🐈\";} fn r#type(){again()} fn again(){r#type()}";
        let out = slice("fn app(){lib::r#type()}", source);
        assert!(out.contains("fn r#type()") && out.contains("fn again()"));
        assert!(!out.contains("unused"));
        assert_eq!(
            out.find("fn r#type"),
            format!("fn app(){{lib::r#type()}}\nmod lib {{ {source} }}").find("fn r#type")
        );
    }
}
