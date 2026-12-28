//! Conservative dependency slicing before Flux checks the linked module.
//! Follow names, not just calls: a function can be passed as a value or
//! referenced in a macro. Keep every visible overload of an unresolved name.
mod traits;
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

struct Candidate<'a> {
    name: &'a str,
    range: Range<usize>,
    // Each trait has a unique start offset in the linked source.
    member_of: Option<u32>,
}

// Inert metadata does not change the set of methods or their names.
// Conditional attributes and procedural macros can change either.
fn opaque_attr(attr: ast::Attr<'_>) -> bool {
    !attr.meta().and_then(|m| m.path()).is_some_and(|p| {
        matches!(
            p.syntax().text(),
            "inline"
                | "cold"
                | "must_use"
                | "doc"
                | "allow"
                | "warn"
                | "deny"
                | "forbid"
                | "expect"
                | "track_caller"
        )
    })
}

fn opaque(body: ast::AssocItemList<'_>) -> bool {
    body.items().any(|item| {
        matches!(item, Item::MacroCall(_))
            || item
                .syntax()
                .children()
                .filter_map(ast::Attr::cast)
                .any(opaque_attr)
    })
}

fn collect<'a>(
    items: impl Iterator<Item = Item<'a>>,
    paths: &traits::Traits<'a>,
    sliced: &impl Fn(ast::Trait<'a>) -> bool,
    functions: &mut Vec<Candidate<'a>>,
    paired: &mut HashMap<u32, u32>,
    pinned: &mut HashSet<u32>,
) {
    let add = |functions: &mut Vec<Candidate<'a>>, f: ast::Fn<'a>, member_of| {
        if let Some(name) = f.name() {
            let r = f.syntax().raw_range();
            functions.push(Candidate {
                name: ident(name.text()),
                range: r.start() as usize..r.end() as usize,
                member_of,
            });
        }
    };
    for item in items {
        let (body, member_of) = match item {
            Item::Fn(f) => {
                add(functions, f, None);
                continue;
            }
            Item::Module(m) => {
                if let Some(body) = m.item_list() {
                    collect(body.items(), paths, sliced, functions, paired, pinned);
                }
                continue;
            }
            Item::Trait(t) if sliced(t) => (t.assoc_item_list(), Some(t)),
            Item::Impl(i) if i.trait_ty().is_none() => (i.assoc_item_list(), None),
            Item::Impl(i) => {
                // Implicit dispatch, such as Drop and operators, may reach
                // external traits without naming any of their methods.
                let Some(t) = paths.implemented(i).filter(|&t| sliced(t)) else {
                    continue;
                };
                let body = i.assoc_item_list();
                if i.attrs().any(opaque_attr) || body.is_some_and(opaque) {
                    pinned.insert(t.syntax().raw_range().start());
                    continue;
                }
                paired.insert(
                    i.syntax().raw_range().start(),
                    t.syntax().raw_range().start(),
                );
                (body, Some(t))
            }
            _ => continue,
        };
        if let Some(body) = body {
            for member in body.items() {
                if let Item::Fn(f) = member
                    && member_of.is_none_or(|t| {
                        f.name()
                            .is_some_and(|n| traits::declares(t, ident(n.text())))
                    })
                {
                    add(
                        functions,
                        f,
                        member_of.map(|tr| tr.syntax().raw_range().start()),
                    );
                }
            }
        }
    }
}

#[derive(Default)]
pub struct Slice {
    dead: Vec<Range<usize>>,
    total: usize,
    trait_methods: usize,
    dead_methods: usize,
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
                "flux reach: pruned {}/{} dependency functions (including {}/{} local trait members)",
                self.dead.len(),
                self.total,
                self.dead_methods,
                self.trait_methods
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
    let file = parsed.source_file();
    let paths = traits::Traits::new(file, graph);
    let sliced = |t: ast::Trait<'_>| {
        let r = t.syntax().raw_range();
        scope(r.start() as usize).is_some_and(|i| r.end() as usize <= deps[i].range.end)
            && !t.attrs().any(opaque_attr)
            && t.assoc_item_list().is_some_and(|body| !opaque(body))
    };
    let mut functions = Vec::new();
    let mut paired = HashMap::new();
    let mut pinned = HashSet::new();
    collect(
        file.items(),
        &paths,
        &sliced,
        &mut functions,
        &mut paired,
        &mut pinned,
    );
    functions.retain(|f| scope(f.range.start).is_some_and(|i| f.range.end <= deps[i].range.end));
    let mut definitions = HashMap::new();
    let mut groups = HashMap::<_, Vec<_>>::new();
    let mut pending = Vec::new();
    let mut candidates = HashSet::new();
    for (id, f) in functions.iter().enumerate() {
        let package = &deps[scope(f.range.start).unwrap()].package;
        definitions
            .entry(f.name)
            .or_insert_with(Vec::new)
            .push((id, package.as_str()));
        candidates.insert(f.range.start);
        if let Some(tr) = f.member_of {
            groups.entry((tr, f.name)).or_default().push(id);
            if pinned.contains(&tr) {
                pending.push(id);
            }
        }
    }

    let mut declarations = HashSet::new();
    let mut explicit = HashMap::new();
    for node in parsed.root().descendants() {
        if let Some(f) = ast::Fn::cast(node) {
            let Some(name) = f.name() else { continue };
            declarations.insert(name.syntax().raw_range().start());
            if candidates.contains(&(node.raw_range().start() as usize)) {
                continue;
            }
            // An override outside the sliced functions still needs its signature.
            // An unknown trait impl can refer to any same-name local member.
            if let Some(imp) = node
                .parent()
                .and_then(ast::AssocItemList::cast)
                .and_then(|list| list.syntax().parent())
                .and_then(ast::Impl::cast)
                .filter(|i| i.trait_ty().is_some())
                && let Some(targets) = definitions.get(ident(name.text()))
            {
                pending.extend(targets.iter().filter_map(|&(id, _)| {
                    let tr = functions[id].member_of?;
                    paired
                        .get(&imp.syntax().raw_range().start())
                        .is_none_or(|&implementation| implementation == tr)
                        .then_some(id)
                }));
            }
        } else if let Some(expr) = ast::PathExpr::cast(node)
            && expr
                .path()
                .and_then(|p| p.segment())
                .and_then(|s| s.name_ref())
                .is_some_and(|name| definitions.contains_key(ident(name.text())))
            && let Some((member, tr)) = paths.referred(expr)
        {
            explicit.insert(
                member.syntax().raw_range().start(),
                tr.syntax().raw_range().start(),
            );
        }
    }

    let mut edges = vec![Vec::new(); functions.len()];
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
        while next < functions.len() && functions[next].range.end <= at {
            next += 1;
        }
        let references = if next < functions.len() && functions[next].range.contains(&at) {
            &mut edges[next]
        } else {
            &mut pending
        };
        let caller = scope(at);
        let selected = explicit.get(&token.raw_range().start());
        for &(id, package) in targets {
            let reachable = match functions[id].member_of {
                Some(tr) => selected.is_none_or(|&target| target == tr),
                None => caller.is_none_or(|i| scopes[i].contains(package)),
            };
            if reachable {
                references.push(id);
            }
        }
    }
    let mut live = vec![false; functions.len()];
    while let Some(id) = pending.pop() {
        if !live[id] {
            live[id] = true;
            pending.append(&mut edges[id]);
            let f = &functions[id];
            // The signature, default body and every override are one unit.
            if let Some(tr) = f.member_of
                && let Some(mut members) = groups.remove(&(tr, f.name))
            {
                pending.append(&mut members);
            }
        }
    }
    Slice {
        total: functions.len(),
        trait_methods: functions.iter().filter(|f| f.member_of.is_some()).count(),
        dead_methods: functions
            .iter()
            .zip(&live)
            .filter(|(f, used)| f.member_of.is_some() && !**used)
            .count(),
        dead: functions
            .into_iter()
            .zip(live)
            .filter_map(|(f, used)| (!used).then_some(f.range))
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
            "fn app(){let f = lib::callback; vec![lib::nested::entry()]; lib::A::draw();}",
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
    fn slices_local_trait_members_and_their_helpers_together() {
        let dep = r#"
            pub trait Read<T> {
                fn read(&self)->T;
                fn convert(&self)->T {self.read()}
                #[inline(always)] fn discard(&self){unavailable()}
            }
            pub struct A;
            impl Read<u8> for A {
                fn read(&self)->u8{42}
                #[inline(always)] fn discard(&self){unavailable()}
            }
            unsafe fn unavailable(){}
            fn dead(){A.discard()}
        "#;
        let out = slice("fn app(){lib::A.convert();}", dep);
        assert_eq!(out.matches("fn read").count(), 2);
        assert!(out.contains("fn convert"));
        assert!(!out.contains("discard") && !out.contains("unavailable"));
        assert!(!out.contains("inline(always)"));
        let out = slice("fn app(){let _=<lib::A as lib::Read<u8>>::discard;}", dep);
        assert_eq!(out.matches("fn discard").count(), 2);
        assert!(out.contains("unavailable"));
    }

    const OVERLAPPING_TRAITS: &str = r#"
        pub mod first { pub trait Read<T> { fn read(&self) -> T; } }
        pub mod second { pub trait Read { fn read(&self) -> u8; } }
        pub struct A;
        pub struct B;
        mod implementations {
            use super::first::{Read as LocalRead};
            impl LocalRead<u8> for super::A {
                fn read(&self) -> u8 { present() }
            }
            impl super::second::Read for super::B {
                fn read(&self) -> u8 { discarded() }
            }
            fn present() -> u8 { 42 }
            fn discarded() -> u8 { 1 }
        }
    "#;

    #[test]
    fn qualified_and_imported_traits_keep_only_the_selected_members() {
        for root in [
            "pub fn app() -> u8 { <lib::A as lib::first::Read<u8>>::read(&lib::A) }",
            "use lib::first as api; pub fn app() -> u8 { api::Read::read(&lib::A) }",
            "use crate::lib::first::Read as Selected; pub fn app() -> u8 { Selected::read(&lib::A) }",
            "pub fn app() -> u8 { self::lib::first::Read::read(&lib::A) }",
        ] {
            let out = slice(root, OVERLAPPING_TRAITS);
            assert_eq!(out.matches("fn read(").count(), 2, "{out}");
            assert!(
                out.contains("fn present") && !out.contains("discarded"),
                "{out}"
            );
        }
        let out = slice(
            "pub fn app() -> u8 { <lib::A as lib::first::Read<u8>>::read(&lib::A) }",
            OVERLAPPING_TRAITS,
        );
        let js = crate::module(&out, std::path::Path::new("lib.rs")).unwrap();
        crate::tests::assert_module(&js, "assert.equal(m.app(),42)");
    }

    #[test]
    fn qualified_slice_reader_ignores_an_unrelated_unsupported_override() {
        let program = slice(
            "use lib::portable::Reader as Selected;
             pub fn read(s:&[u8], i:usize)->u8 { Selected::at(&lib::Input, s, i) }",
            r#"
            pub struct Input;
            pub mod portable { pub trait Reader { fn at(&self,s:&[u8],i:usize)->u8; } }
            pub mod platform { pub trait Reader { fn at(&self,s:&[u8],i:usize)->u8; } }
            impl portable::Reader for Input {
                #[inline(always)]
                fn at(&self,s:&[u8],i:usize)->u8 { unsafe { *s.as_ptr().add(i) } }
            }
            impl platform::Reader for Input {
                fn at(&self,s:&[u8],i:usize)->u8 { unsupported_platform_read(s,i) }
            }
            "#,
        );
        assert!(!program.contains("unsupported_platform_read"));
        let js = crate::module(&program, std::path::Path::new("input.rs")).unwrap();
        crate::tests::assert_module(
            &js,
            "assert.equal(m.read([7,9],1),9);assert.throws(()=>m.read([7,9],2),/bounds/)",
        );
    }

    #[test]
    fn links_member_groups_across_dependency_modules() {
        let root = r#"
            use crate::__flux_dep0::Read;
            fn app() { <__flux_dep1::A as Read>::read(&__flux_dep1::A); }
        "#;
        let traits = r#"
            mod __flux_dep0 {
                pub trait Read { fn read(&self); }
                pub mod unused { pub trait Read { fn read(&self) { ignored(); } } }
                fn ignored() {}
            }
        "#;
        let impls = r#"
            mod __flux_dep1 {
                use crate::__flux_dep0::Read as Reader;
                pub struct A;
                pub struct B;
                impl Reader for A { fn read(&self) { first(); } }
                impl Reader for B { fn read(&self) { second(); } }
                fn first() {}
                fn second() {}
            }
        "#;
        let mut out = format!("{root}{traits}{impls}");
        let deps = [
            Dependency {
                package: "traits".into(),
                range: root.len()..root.len() + traits.len(),
            },
            Dependency {
                package: "impls".into(),
                range: root.len() + traits.len()..out.len(),
            },
        ];
        let mut graph = Graph::default();
        graph.registry.insert("traits".into(), None);
        graph
            .edges
            .entry("impls".into())
            .or_default()
            .insert("reader".into(), "traits".into());
        analyze(&out, &deps, &graph).prune(&mut out);
        assert_eq!(out.matches("fn read(").count(), 3, "{out}");
        assert!(
            out.contains("fn first") && out.contains("fn second"),
            "{out}"
        );
        assert!(!out.contains("ignored"), "{out}");
    }

    #[test]
    fn unresolved_dispatch_keeps_every_same_name_group() {
        for root in [
            "fn app(){lib::A.read();}",
            "fn app(){<lib::A>::read(&lib::A);}",
            "type Alias = lib::A; fn app(){Alias::read(&lib::A);}",
            "fn app(){vec![lib::first::Read::read(&lib::A)];}",
            "use lib::first::Read; fn app<Read: lib::second::Read>(x: &Read) {Read::read(x);}",
            "use lib::first::Read; fn app() {use lib::second::Read; Read::read(&lib::B);}",
            "use lib::first::*; use lib::second::*; fn app() {Read::read(&lib::A);}",
            "use lib::first::Read; use lib::second::Read; fn app() {Read::read(&lib::A);}",
        ] {
            let out = slice(root, OVERLAPPING_TRAITS);
            assert_eq!(out.matches("fn read(").count(), 4, "{out}");
            assert!(
                out.contains("fn present") && out.contains("fn discarded"),
                "{out}"
            );
        }
    }

    #[test]
    fn outside_implementations_pin_known_signatures_and_fall_back_for_unknown_traits() {
        for root in [
            "use lib::first::Read as Alias; struct C; impl Alias<u8> for C { fn read(&self) -> u8 { 7 } }",
            "struct C; impl lib::first::Read<u8> for C { fn read(&self) -> u8 { 7 } }",
        ] {
            let out = slice(root, OVERLAPPING_TRAITS);
            assert_eq!(out.matches("fn read(").count(), 3, "{out}");
            assert!(
                out.contains("fn present") && !out.contains("discarded"),
                "{out}"
            );
        }
        let out = slice(
            "struct C; impl external::Read for C { fn read(&self) -> u8 { 7 } }",
            OVERLAPPING_TRAITS,
        );
        assert_eq!(out.matches("fn read(").count(), 5, "{out}");
    }

    #[test]
    fn impls_of_external_traits_keep_implicit_dispatch_and_helpers() {
        let out = slice(
            "pub fn app() { let _ = lib::A; }",
            r#"
                use core::ops::{Drop as ImplicitDrop};
                pub struct A;
                impl ImplicitDrop for A { fn drop(&mut self) { cleanup(); } }
                fn cleanup() {}
            "#,
        );
        assert!(out.contains("fn drop") && out.contains("fn cleanup"));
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
