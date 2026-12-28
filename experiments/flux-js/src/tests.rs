use std::fmt::Write;
use std::process::Command;

use super::{bindings, compile};

#[path = "../navigation.rs"]
mod navigation;

#[path = "../language.rs"]
#[allow(clippy::all, dead_code)]
mod language;

pub(crate) fn assert_js(source: &str, assertions: &str) {
    assert_module(&compile(source).unwrap(), assertions);
}

pub(crate) fn assert_module(module: &str, assertions: &str) {
    let script = format!(
        r#"import assert from "node:assert/strict";
        const m = await import("data:text/javascript," + encodeURIComponent(process.argv[1]));
        {assertions}"#
    );
    let result = Command::new("node")
        .args(["--input-type=module", "-e", &script, module])
        .output()
        .expect("Node is required to exercise the generated module");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn navigation_agrees_with_native_rust() {
    let mut checks = String::from("assert.deepEqual(Object.keys(m), ['advance']);\n");
    for length in (0..16).chain([u32::MAX]) {
        for position in (0..20).chain([u32::MAX - 1, u32::MAX]) {
            for forward in [false, true] {
                let expected = navigation::advance(position, length, forward);
                writeln!(
                    checks,
                    "assert.equal(m.advance({position},{length},{forward}),{expected});"
                )
                .unwrap();
            }
        }
    }
    assert_js(include_str!("../navigation.rs"), &checks);
}

#[test]
fn large_tables_share_borrows_and_preserve_owned_values_and_range_gaps() {
    let rows = (0..128)
        .map(|i| format!("({},{},{i}),", i * 4, i * 4 + 1))
        .collect::<String>();
    let js = compile(&format!(
        r#"
        const DATA:[u8;128]=[42;128];
        const ROWS:&[(u32,u32,u32)]=&[{rows}];
        pub fn at_row(i:usize)->(u32,u32,u32){{ROWS[i]}}
        pub fn last()->u32{{ROWS[127].1}}
        pub fn owned()->u8{{let mut a=DATA;let x=a[0];a[0]=1;x}}
    "#
    ))
    .unwrap();
    assert_eq!(js.matches("=rangeTable(").count(), 1);
    assert!(js.contains("byteTable("));
    assert_module(
        &js,
        r#"
        for(let i=0;i<128;i++)assert.deepEqual(m.at_row(i),[4*i,4*i+1,i]);
        assert.equal(m.last(),509);
        assert.equal(m.owned(),42);
        assert.equal(m.owned(),42);
    "#,
    );
}

#[test]
fn integers_wrap_and_compare_like_rust() {
    let source = r#"
        pub fn mix(a: u32, b: u32) -> u32 { (a*b) ^ ((a>>b) + (b<<a)) }
        pub fn signed(x: i32, n: u32) -> i32 { (x>>n) + !x - 17 }
        pub fn cast(x: i32) -> u32 { x as u32 }
        pub fn popcount(mut mask: u32) -> u32 {
            let mut n = 0;
            while mask != 0 { n += mask & 1; mask >>= 1; }
            n
        }
        pub fn choose(x: i32) -> i32 { match x { -1 => 17, 2 => 8, _ => 0 } }
        pub fn valid(x: i32) -> bool { x >= 18 && x <= 120 }
    "#;
    let mut checks = String::new();
    let values = [
        0_u32,
        1,
        2,
        17,
        18,
        31,
        32,
        33,
        120,
        121,
        i32::MAX as u32,
        1 << 31,
        u32::MAX,
    ];
    for a in values {
        let x = a as i32;
        let choice = match x {
            -1 => 17,
            2 => 8,
            _ => 0,
        };
        writeln!(checks, "assert.equal(m.choose({x}),{choice});").unwrap();
        writeln!(
            checks,
            "assert.equal(m.valid({x}),{});",
            (18..=120).contains(&x)
        )
        .unwrap();
        writeln!(checks, "assert.equal(m.cast({x}),{a});").unwrap();
        writeln!(checks, "assert.equal(m.popcount({a}),{});", a.count_ones()).unwrap();
        for b in values {
            let mix = a.wrapping_mul(b) ^ a.wrapping_shr(b).wrapping_add(b.wrapping_shl(a));
            let signed = x.wrapping_shr(b).wrapping_add(!x).wrapping_sub(17);
            writeln!(checks, "assert.equal(m.mix({a},{b}),{mix});").unwrap();
            writeln!(checks, "assert.equal(m.signed({x},{b}),{signed});").unwrap();
        }
    }
    assert_js(source, &checks);
}

#[test]
fn updates_mutate_the_same_cell() {
    let source = include_str!("../../../crates/rxui/examples/counter.rs");
    assert_js(
        &bindings::counter(source).unwrap(),
        r#"
        const cell = { value: 2147483647 };
        m.more(cell);
        assert.equal(cell.value, -2147483648);
        m.less(cell);
        assert.equal(cell.value, 2147483647);
    "#,
    );
    assert!(bindings::counter(&source.replace("this.count", "this.other")).is_err());
}

#[test]
fn safe_library_code_agrees_with_native_rust() {
    macro_rules! functions {
        ($($name:ident)*) => { [$((stringify!($name), language::$name as fn(&str) -> String)),*] };
    }
    let texts = [
        "",
        "a",
        "ab b",
        "abc é x",
        "é 𠮷 a",
        "e\u{301}\u{85}\u{feff}\0",
        "1,2, 3",
        "0,1",
        "1,,2",
        "42",
        "300",
        "-5",
        "1.5",
        "a\"\\'\t",
        "ab bb ccc a",
        "0 10 9 é \u{ffff}",
    ];
    let mut checks = String::new();
    for (name, function) in functions!(
        captures callbacks adapters consumers stops_early evaluation_order formatting
        debug_output values errors text places aliasing generics integers
    ) {
        for s in texts {
            writeln!(
                checks,
                "assert.equal(m.{name}({}),{});",
                serde_json::json!(s),
                serde_json::json!(function(s))
            )
            .unwrap();
        }
    }
    for s in [
        "index", "slice", "unwrap", "expect", "divide", "assert", "custom", "other",
    ] {
        let error = std::panic::catch_unwind(|| language::panics(s)).unwrap_err();
        let message = match (s, error.downcast_ref::<String>()) {
            // These leave out the numbers.
            ("index", _) => "index out of bounds",
            ("slice", _) => "string index is out of bounds or not on a char boundary",
            (_, Some(message)) => message,
            _ => error.downcast_ref::<&str>().unwrap(),
        };
        writeln!(checks, "stops({s:?},{});", serde_json::json!(message)).unwrap();
    }
    assert_js(
        include_str!("../language.rs"),
        &format!(
            "const stops = (s, message) => {{
                try {{ m.panics(s); }} catch (e) {{ return assert.equal(e.message, message); }}
                assert.fail(s);
            }};
            {checks}"
        ),
    );
}

#[test]
fn diagnostics_and_unsupported_input_stop_emission() {
    for bad in [
        "pub fn broken( {",
        "pub fn wrong(x: bool) -> u32 { x }",
        "pub fn uninit() -> i32 { let x: i32; x }",
        "pub fn capacity(s: String) -> usize { s.capacity() }",
        "pub unsafe fn bad() -> u32 { 10 }",
        "pub fn bad() -> u32 { unsafe { 10 } }",
        "pub fn bad(p: *const i32) -> i32 { 0 }",
        "pub fn bad() -> u32 { extern \"C\" { fn f(); } 1 }",
        "pub fn nested(x: Option<Option<u32>>) -> bool { x.is_none() }",
        "pub fn alias(s: &mut String) { let a = &mut *s; s.clear(); a.clear(); }",
        "pub fn generic<T>(x: T) -> T { x }",
        "struct Point { x: i32 }",
        "use std::sync::atomic::*; static N: AtomicU32 = AtomicU32::new(0); pub fn f() -> u32 { N.load(Ordering::Relaxed) }",
        "struct D; impl Drop for D { fn drop(&mut self) {} } pub fn f() { D; }",
        "trait T { fn f(&self); } impl T for u8 { fn f(&self) {} } pub fn f() { let x: &dyn T = &1_u8; x.f(); }",
        "pub fn shared() -> u32 { let x = std::cell::RefCell::new(1); *x.borrow_mut() += 1; x.into_inner() }",
        "pub fn copied() -> u32 { let mut n = 0; let mut f = move || { n += 1; n }; let mut g = f; f() + g() }",
        "pub fn units(v: Vec<()>) -> usize { v.len() }",
        "pub fn short(x: f32) -> String { x.to_string() }",
        "pub fn closure() -> impl Fn(u32) -> u32 { |x| x }",
        "pub fn alignment(x: u32) -> usize { std::mem::align_of_val(&x) }",
        "pub async fn later() -> u32 { 1 }",
    ] {
        assert!(compile(bad).is_err(), "accepted {bad}");
    }
}

#[test]
fn sign_up_matches_rust_string_and_number_semantics() {
    let view = include_str!("../../../crates/rxui/examples/sign_up.rs");
    let mut checks = String::new();
    for s in [
        "",
        " ",
        "\u{85}",
        "\u{feff}",
        "\u{2000}\t\u{3000}",
        "a@b.c",
        "@host.org",
        "a@@.",
        "𠮷@.中",
        "a.b@host",
        "a@b@c.d",
        "É <b>&",
        "17",
        "18",
        "120",
        "121",
        "00018",
        "+36",
        "4294967295",
        "4294967296",
        "1e2",
        "36\n",
        "٣٦",
        " 36",
        "0x21",
        "-0",
    ] {
        let name = s.trim().is_empty().then_some("Enter your name");
        let email = match s.split_once('@') {
            Some((user, host)) if !user.is_empty() && host.contains('.') => None,
            _ => Some("Enter an address such as ada@example.org"),
        };
        let age = match s.parse::<u32>() {
            Ok(18..=120) => None,
            Ok(_) => Some("You have to be 18 or older"),
            Err(_) => Some("Enter your age"),
        };
        for (i, expected) in [name, email, age].into_iter().enumerate() {
            writeln!(
                checks,
                "assert.equal(m.check_{i}({}),{});",
                serde_json::json!(s),
                serde_json::json!(expected)
            )
            .unwrap();
        }
    }
    for c in [' ', '0', '5', '9', ':', '/', '١', '𠮷'] {
        for (i, expected) in [true, c != ' ', c.is_ascii_digit()].into_iter().enumerate() {
            writeln!(
                checks,
                "assert.equal(m.accept_{i}({}),{expected});",
                u32::from(c)
            )
            .unwrap();
        }
    }
    assert_js(&bindings::form(view).unwrap(), &checks);
}

#[test]
fn bindings_follow_members_instead_of_declaration_order() {
    let form = r#"
        impl Application {
            fn new() -> Self { Self {
                code: Entry::new(|s| s.is_empty().then_some("Missing \"code\"")),
                city: Entry::new(|s| s.trim().is_empty().then_some("城市")),
            } }
            fn build(&self, ui: &mut Ui) {
                self.field(ui, "City", &self.city, |_| true);
                self.field(ui, "Join code", &self.code, |ch| ch != '𠮷');
            }
        }
    "#;
    assert_js(
        &bindings::form(form).unwrap(),
        r#"
        assert.equal(m.label_0(), "City");
        assert.equal(m.check_0(" "), "城市");
        assert.equal(m.check_1(" "), null);
        assert.equal(m.label_1(), "Join code");
        assert.equal(m.check_1(""), 'Missing "code"');
        assert.equal(m.accept_1("𠮷".codePointAt(0)), false);
    "#,
    );
    assert!(bindings::form(&form.replace("&self.code", "&self.city")).is_err());
    assert!(bindings::form(&form.replace("&self.city", "&self.unknown")).is_err());
}

#[test]
fn view_bindings_use_one_model_and_distinguish_readers_from_actions() {
    let source = include_str!("../../../crates/rxui/examples/guest_list/model.rs");
    for (kind, name) in [
        ("edit", "email"),
        ("when", "details"),
        ("text", "add"),
        ("submit", "missing"),
        ("disabled", "edit_email"),
    ] {
        let bindings = [["init".into(), "start".into()], [kind.into(), name.into()]];
        assert!(super::emit(source, &bindings).is_err(), "{kind} {name}");
    }
    // Nested containers are tracked. Shared mutable handles are not.
    for (field, value, tracked) in [
        ("Vec<String>", "Vec::new()", true),
        ("Option<(u32, String)>", "None", true),
        ("Vec<Vec<u32>>", "Vec::new()", true),
        ("Vec<std::cell::Cell<u32>>", "Vec::new()", false),
        (
            "std::rc::Rc<std::cell::Cell<u32>>",
            "Default::default()",
            false,
        ),
    ] {
        let model =
            format!("pub struct A {{ x: {field} }} pub fn new() -> A {{ A {{ x: {value} }} }}");
        let result = super::emit(&model, &[["init".into(), "new".into()]]);
        assert_eq!(result.is_ok(), tracked, "{field}: {result:?}");
    }
    let models = "pub struct A { n:u32 } pub struct B { n:u32 } pub fn new()->A{ A { n:1 } } pub fn clear(b:&mut B){b.n=0;}";
    assert!(
        super::emit(
            models,
            &[
                ["init".into(), "new".into()],
                ["click".into(), "clear".into()]
            ]
        )
        .is_err()
    );
}

#[test]
fn string_and_vector_operations_agree_with_rust() {
    let source = r#"
        pub fn bytes(s:&str)->usize {s.len()}
        pub fn middle(s:&str)->Vec<u8> {
            let mut it=s.bytes();
            it.next();
            it.next_back();
            it.rev().collect()
        }
        pub fn characters(s:&str)->usize {s.chars().count()}
        pub fn checksum(s:&str)->u32 {
            let mut sum=0;
            for b in s.as_bytes() { sum+=*b as u32; }
            sum
        }
        pub fn ascii(s:&str)->bool {s.is_ascii()}
        pub fn same(a:&str,b:&str)->bool{a.eq_ignore_ascii_case(b)}
        pub fn fold(s:&str)->String{s.to_ascii_lowercase()}
        pub fn upper(s:&str)->String{s.to_ascii_uppercase()}
        pub fn copy(s:&str)->String{
            let mut result=String::from("<");
            for c in s.chars(){result.push(c);}
            result.push_str(">");
            result
        }
        pub fn pop(xs:&mut Vec<u32>)->u32{xs.pop().unwrap_or(999)}
        pub fn remove(xs:&mut Vec<u32>,i:usize)->u32{xs.remove(i)}
        pub fn get(xs:&[u32],i:usize)->u32{xs.get(i).cloned().unwrap_or(17)}
        pub fn item(xs:&[u32],i:usize)->u32{xs[i]}
        pub fn first(xs:Vec<u32>)->u32{xs[0]}
        pub fn sum(xs:Vec<u32>)->u32{let mut s=0; for x in xs {s+=x;} s}
        pub fn duplicate(xs:&mut Vec<String>)->Vec<String>{let copy=xs.clone();xs.clear();copy}
        pub fn number(s:&str)->u32{s.parse::<u32>().unwrap_or(77)}
    "#;
    let mut checks = String::new();
    for s in [
        "",
        "\0a",
        "ßıſK",
        "ASCII",
        "Aé中𠮷",
        "\u{85}\u{feff}",
        "e\u{301}",
        "0",
        "+42",
        "4294967296",
        "</script>",
    ] {
        let literal = serde_json::json!(s);
        let sum: u32 = s.bytes().map(u32::from).sum();
        let mut it = s.bytes();
        it.next();
        it.next_back();
        writeln!(
            checks,
            "assert.deepEqual(m.middle({literal}),{:?});",
            it.rev().collect::<Vec<_>>()
        )
        .unwrap();
        writeln!(checks, "assert.equal(m.bytes({literal}),{});", s.len()).unwrap();
        writeln!(
            checks,
            "assert.equal(m.characters({literal}),{});",
            s.chars().count()
        )
        .unwrap();
        writeln!(checks, "assert.equal(m.checksum({literal}),{sum});").unwrap();
        writeln!(
            checks,
            "assert.equal(m.copy({literal}),{});",
            serde_json::json!(format!("<{s}>"))
        )
        .unwrap();
        writeln!(checks, "assert.equal(m.ascii({literal}),{});", s.is_ascii()).unwrap();
        writeln!(
            checks,
            "assert.equal(m.fold({literal}),{});",
            serde_json::json!(s.to_ascii_lowercase())
        )
        .unwrap();
        writeln!(
            checks,
            "assert.equal(m.upper({literal}),{});",
            serde_json::json!(s.to_ascii_uppercase())
        )
        .unwrap();
        writeln!(
            checks,
            "assert.equal(m.number({literal}),{});",
            s.parse::<u32>().unwrap_or(77)
        )
        .unwrap();
    }
    checks.push_str(
        r#"
        assert(m.same("AéZ","aéz"));
        assert(!m.same("É","é"));
        const xs={value:[1,2,0]};
        assert.equal(m.sum(xs.value),3);
        assert.equal(m.get(xs.value,2),0);
        assert.equal(m.get(xs.value,3),17);
        assert.equal(m.item(xs.value,1),2);
        assert.equal(m.remove(xs,1),2);
        assert.equal(m.pop(xs),0);
        assert.equal(m.pop(xs),1);
        assert.equal(m.pop(xs),999);
        assert.throws(()=>m.item([],0),RangeError);
        assert.throws(()=>m.remove(xs,0),RangeError);
        assert.throws(()=>m.first([]),RangeError);
        const words={value:["a","𠮷"]};
        assert.deepEqual(m.duplicate(words),["a","𠮷"]);
        assert.deepEqual(words.value,[]);
    "#,
    );
    assert_js(source, &checks);
}

#[test]
fn widths_and_runtime_checks() {
    let source = r#"
        pub fn wide(a:u64,b:u64)->u64{ (a*b) >> 1 }
        pub fn wrap(a:u64,b:u64)->u64{a.wrapping_mul(b).wrapping_add(2).wrapping_sub(1)}
        pub fn signed(a:i64,b:u32)->i64{ (a << b) - 1 }
        pub fn low(a:u128)->u32{ a as u32 }
        pub fn extend(a:i32)->i128{a as i128}
        pub fn large(n:u64)->bool{ match n { 9007199254740993=>true, _=>false } }
        pub fn tiny(a:i8,b:u64)->i8{a>>b}
        pub fn small(a:i16,b:u16)->i16{a+b as i16}
        pub fn select(n:i8)->u8{match n { -1=>255, _=>0 }}
        pub fn divide(x:i32,y:i32)->i32{x/y}
        pub fn rem(x:i32,y:i32)->i32{x%y}
    "#;
    let mut checks = String::new();
    for n in [0, 1, u64::MAX, 1 << 63, (1 << 53) + 1] {
        writeln!(
            checks,
            "assert.equal(m.wide({n}n,3n),{}n);",
            n.wrapping_mul(3) >> 1
        )
        .unwrap();
        writeln!(
            checks,
            "assert.equal(m.wrap({n}n,3n),{}n);",
            n.wrapping_mul(3).wrapping_add(1)
        )
        .unwrap();
        writeln!(
            checks,
            "assert.equal(m.signed({n}n,66),{}n);",
            (n as i64).wrapping_shl(66).wrapping_sub(1)
        )
        .unwrap();
    }
    checks.push_str(
        r#"
        assert.equal(m.low(340282366920938463463374607431768211455n),4294967295);
        assert.equal(m.extend(-7),-7n);
        assert.equal(m.tiny(-64,9007199254740994n),-16);
        assert.equal(m.small(32767,1),-32768);
        assert.equal(m.select(-1),255);
        assert.equal(m.large(9007199254740993n),true);
        assert.equal(m.large(9007199254740992n),false);
        assert.equal(m.divide(-7,3),-2);
        assert.equal(m.rem(-7,3),-1);
        for(const fn of [m.divide,m.rem]) {
            assert.throws(()=>fn(1,0),RangeError);
            assert.throws(()=>fn(-2147483648,-1),RangeError);
        }
    "#,
    );
    assert_js(source, &checks);
}

#[test]
fn build_compiles_helpers_loops_and_shared_values() {
    let source = r#"
        use rxui::*;
        struct Tap { count: Value<i32>, mirror: Value<i32> }
        impl Tap {
            fn start() -> Self {
                let count = Value::new(4);
                Self { mirror: count.clone(), count }
            }
            fn controls(&self, ui: &mut Ui<'_, Self>) {
                for step in [1, 3, 9] {
                    let target = self.count.clone();
                    ui.button("Add").on_click(move |_, _| target.update(|n| *n += step));
                }
            }
        }
        impl View for Tap {
            fn build(&self, ui: &mut Ui<'_, Self>) {
                self.controls(ui);
                ui.text(|this, out| write!(out, "Total {}", this.mirror.get()));
            }
        }
        fn main() { platform_entry(); }
        #[test]
        fn native_only() { native_test(); }
    "#;
    let module = super::application(source, "Tap", "start").unwrap();
    assert_module(
        &module,
        r#"
        const state = m.rx_init();
        assert.equal(state.count, state.mirror);
        const actions = [];
        let label;
        m.rx_build(state, {
            node() {},
            event(name, action) { actions.push(action); },
            read(name, read) { label = read; }
        });
        assert.equal(actions.length, 3);
        assert.equal(label(state), "Total 4");
        actions[2](state);
        actions[0](state);
        assert.equal(label(state), "Total 14");
    "#,
    );
}

#[test]
fn view_rejects_unsupported_controls_and_invalid_entry_points() {
    let source = r#"
        #[derive(Default)]
        struct Panel { on: Value<bool> }
        impl View for Panel {
            fn build(&self, ui: &mut Ui<'_, Self>) {
                ui.unknown_widget();
            }
        }
    "#;
    let failure = super::application(source, "Panel", "default").unwrap_err();
    assert!(
        failure.contains("unknown_widget") && failure.contains("view.rs:6:"),
        "{failure}"
    );
    assert!(super::application(source, "Panel", "new(); evil").is_err());
    assert!(super::application(source, "Panel{}", "new").is_err());
    assert_js(
        "pub fn rx_share(n: u32) -> u32 { n + 1 }",
        "assert.equal(m.rx_share(1), 2);",
    );
}

#[test]
fn collection_edits_preserve_mutated_items_and_check_rotation_bounds() {
    let source = r#"
        pub fn cycle(v: &mut Vec<u32>, n: usize, back: bool) {
            if back { v.rotate_right(n); } else { v.rotate_left(n); }
        }
        pub fn edit() -> Vec<Vec<i32>> {
            let mut grid = Vec::new();
            grid.resize_with(4, || vec![1,2,3]);
            grid[0].push(4);
            grid.retain_mut(|row| {
                row.retain_mut(|n| { *n *= 2; *n != 4 });
                row.len() == 2
            });
            grid[0][1] = 7;
            grid
        }
    "#;
    assert_js(
        source,
        r#"
        assert.deepEqual(m.edit(), [[2,7], [2,6], [2,6]]);
        const v = { value: [1,2,3,4] };
        m.cycle(v, 1, false);
        assert.deepEqual(v.value, [2,3,4,1]);
        m.cycle(v, 2, true);
        m.cycle(v, 0, false);
        m.cycle(v, 4, true);
        assert.deepEqual(v.value, [4,1,2,3]);
        for (const back of [false, true]) assert.throws(() => m.cycle(v, 5, back), RangeError);
        assert.deepEqual(v.value, [4,1,2,3]);
    "#,
    );
}

#[test]
fn mutable_subslices_write_back_through_nested_views() {
    assert_js(
        r#"
        pub fn edit(v: &mut Vec<u32>) {
            v[1..].reverse();
            let (left, right) = v.split_at_mut(2);
            left[0] = right[0];
            right[1..=2].swap(0, 1);
            if let Some(mid) = v.get_mut(1..4) { mid[1..].fill(9); }
        }
        pub fn checked(v: &mut Vec<u32>, n: usize) -> bool {
            v.get_mut(n..3).is_some()
        }
        pub fn invalid(v: &mut Vec<u32>) { v[1..9].reverse(); }
        pub fn pattern(v: &mut Vec<u32>) {
            if let [_, ref mut tail @ ..] = v[..] { tail[0] += 10; }
        }
    "#,
        r#"
        const v = { value: [0, 1, 2, 3, 4, 5] };
        m.edit(v);
        assert.deepEqual(v.value, [4, 5, 9, 9, 3, 1]);
        assert(m.checked(v, 3));
        assert(!m.checked(v, 4));
        assert.throws(() => m.invalid(v), RangeError);
        assert.deepEqual(v.value, [4, 5, 9, 9, 3, 1]);
        m.pattern(v);
        assert.deepEqual(v.value, [4, 15, 9, 9, 3, 1]);
    "#,
    );
}

#[test]
fn reusable_controls_and_browser_cfg_compile_from_rust() {
    let source = r#"
        use rxui::*;
        #[cfg(not(target_arch = "wasm32"))]
        mod missing;
        #[cfg(all(target_arch = "wasm32", feature = "dom"))]
        mod parts {
            use rxui::*;
            pub struct Tally { pub count: Value<u32> }
            impl<V: 'static> Control<V> for Tally {
                fn show(self, ui: &mut Ui<'_, V>) {
                    ui.control(self, |_, ui| {
                        ui.button("Add").on_click(|this, _| this.count.update(|n| *n += 1));
                        ui.text(|this, out| write!(out, "{}", this.count.get()));
                    });
                }
            }
        }
        #[derive(Default)]
        struct Panel { count: Value<u32> }
        impl View for Panel {
            fn build(&self, ui: &mut Ui<'_, Self>) {
                if cfg!(feature = "dom") {
                    ui.add(parts::Tally {count: self.count.clone()});
                }
            }
        }
    "#;
    let module = super::application(source, "Panel", "default").unwrap();
    assert_module(
        &module,
        r#"
        let click,read,child;
        const v=m.rx_init();
        m.rx_build(v,{child(value){
           child=value;
           return {view:value,node(){},event(_,fn){click=fn},read(_,fn){read=fn}};
        }});
        assert.notEqual(child,v);
        assert.equal(read(child),"0");
        click(child);
        assert.equal(v.count.value,1);
        assert.equal(read(child),"1");
    "#,
    );
}

#[test]
fn module_locations_survive_cfg_and_path_expansion() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/example.rs");
    let src = "#[path = \"../navigation.rs\"] mod nav;\n#[cfg(test)] mod missing;\nfn last(){}";
    let files = super::source::Sources::prepare(src, &path).unwrap();
    let child = files.text.find("pub fn").unwrap();
    assert!(files.location(child).contains("navigation.rs:"));
    assert!(
        files
            .location(files.text.find("fn last").unwrap())
            .ends_with("example.rs:3:1")
    );
}

#[test]
fn path_in_a_file_module_is_relative_to_its_source_file() {
    let dir = std::env::temp_dir().join(format!("flux-modules-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("view.rs"), r#"#[path = "shared.rs"] mod data;"#).unwrap();
    std::fs::write(dir.join("shared.rs"), "pub struct Marker;").unwrap();
    let files = super::source::Sources::prepare("mod view;", &dir.join("app.rs"));
    std::fs::remove_dir_all(dir).unwrap();
    let files = files.unwrap();
    let at = files.text.find("pub struct Marker").unwrap();
    assert!(files.location(at).ends_with("shared.rs:1:1"));
}

#[test]
fn a_view_cannot_construct_a_refcell() {
    for init in ["std::cell::RefCell::new(1u32)", "Default::default()"] {
        let source = format!(
            "struct Panel {{ data: Option<std::cell::RefCell<u32>> }}
            impl Panel{{fn new()->Self{{Self{{data:Some({init})}}}}}}
            impl View for Panel {{fn build(&self,_:&mut Ui<'_,Self>){{}}}}"
        );
        assert!(
            super::application(&source, "Panel", "new").is_err(),
            "{init}"
        );
    }
}

#[test]
fn option_edits_and_result_observers_preserve_values() {
    assert_js(
        r#"
        pub fn edit(mut n: Option<u32>) -> (Option<u32>, u32) {
            let taken=n.take_if(|v|{*v+=1;*v>3});
            *n.get_or_insert_default()+=2;
            (taken,n.unwrap())
        }
        pub fn fields(pair:Option<(u32,bool)>)->(Option<u32>,Option<bool>){pair.unzip()}
        pub fn inspect(result:Result<u32,u32>)->u32{
            let mut seen=0;
            let next=result.inspect(|v|seen=*v).inspect_err(|e|seen=*e+1);
            next.and(Ok(10u32)).or(Ok::<u32,u32>(20)).unwrap()+seen
        }
    "#,
        r#"
        assert.deepEqual(m.edit(null),[null,2]);
        assert.deepEqual(m.edit(2),[null,5]);
        assert.deepEqual(m.edit(3),[4,2]);
        assert.deepEqual(m.fields(null),[null,null]);
        assert.deepEqual(m.fields([7,false]),[7,false]);
        assert.equal(m.inspect([0,3]),13);
        assert.equal(m.inspect([1,4]),25);
    "#,
    );
}

#[test]
fn module_exports_only_the_entry_points_and_uses_rxui_text_windows() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("model.rs");
    let src = r#"
        #[cfg(test)] mod missing;
        #[path="../../crates/rxui-core/src/text_window.rs"] mod window;
        pub fn projection() -> (usize,usize,Option<usize>) {
            let mut view=window::TextWindow::new(4);
            view.reset(vec![12usize]);
            view.replace_lines(0..1, vec![6usize, 1]);
            view.fit();
            let p=view.projection(|line,col| if line==0 {col} else if line==1 {7} else {8});
            (p.local(4), p.source().len(), p.document(4))
        }
    "#;
    assert_module(
        &super::module(src, &path).unwrap(),
        r#"
        assert.deepEqual(Object.keys(m),["projection"]);
        assert.deepEqual(m.projection(),[5,8,4]);
    "#,
    );
    let err = super::module("use rxui::Missing;\npub fn f() {}", &path).unwrap_err();
    assert!(err.contains("model.rs:1:"), "{err}");
}

#[test]
fn splice_utf16_and_mutable_slots_work_across_repeated_edits() {
    assert_js(
        r#"
        pub fn change(xs:&mut Vec<u16>,a:usize,b:usize,add:Vec<u16>)->Vec<u16> {
            xs.splice(a..b,add).collect()
        }
        pub fn units(s:&str) -> (usize,Vec<u16>,usize) {
            let mut it=s.encode_utf16();
            it.next();
            (it.count(),s.encode_utf16().collect(),s.chars().map(|c| c.len_utf16()).sum())
        }
        pub fn slots(mut next:usize) -> (usize,Vec<usize>) {
            fn bump(x:&mut usize) { *x+=1; }
            let mut out=Vec::new();
            let mut pair:[Vec<usize>;2]=Default::default();
            let r:std::ops::Range<usize>=Default::default();
            for _ in 0..4 {
                bump(&mut next);
                out.push(next);
            }
            pair[0].push(42);
            (r.len()+pair[1].len()+next,out)
        }
    "#,
        r#"
        const v={value:[0,1,2,3]};
        assert.deepEqual(m.change(v,1,2,[4,5,6]),[1]);
        assert.deepEqual(v.value,[0,4,5,6,2,3]);
        assert.deepEqual(m.change(v,0,5,[7]),[0,4,5,6,2]);
        assert.deepEqual(v.value,[7,3]);
        assert.throws(()=>m.change(v,1,0,[]),RangeError);
        assert.deepEqual(m.change(v,1,1,Array(200000).fill(8)),[]);
        assert.equal(v.value.length,200002);
        assert.equal(v.value.at(-1),3);
        assert.deepEqual(m.units("A𠮷"),[2,[65,0xd842,0xdfb7],3]);
        assert.deepEqual(m.slots(8),[12,[9,10,11,12]]);
    "#,
    );
}

#[path = "../collections.rs"]
mod collections;

#[test]
fn native_collections_preserve_shared_snapshots_across_calls() {
    let source = include_str!("../collections.rs");
    let mut log = collections::create();
    let mut expected = Vec::new();
    for i in 0..1024u32 {
        let id = i.wrapping_mul(2654435769) % 51;
        let value = if i % 5 == 0 {
            u32::from(collections::restore(&mut log, id))
        } else {
            collections::push(&mut log, id)
        };
        expected.push([id, value, collections::checksum(&log)]);
    }
    let mut assertions = format!("const expected={};", serde_json::json!(expected));
    assertions.push_str(
        r#"
        const log=m.create();
        assert(log.revisions instanceof Map);
        assert(log.visits instanceof Map);
        assert(log.seen instanceof Set);
        assert(Array.isArray(log.order));
        for(const [i,[id,result,checksum]] of expected.entries()){
            assert.equal(i%5===0 ? +m.restore(log,id) : m.push(log,id),result);
            assert.equal(m.checksum(log),checksum);
            assert(log.order.length<=32);
            if(i%5) assert.equal(log.revisions.get(id),log.active);
        }
        const a=m.snapshot(log);
        a.push(0);
    "#,
    );
    writeln!(
        assertions,
        "assert.deepEqual(m.snapshot(log),{:?});",
        collections::snapshot(&log)
    )
    .unwrap();
    assert_js(source, &assertions);
    let bridge = super::emit_program(source, None, crate::Target::Native).unwrap();
    assert!(bridge.contains("pub struct Log(JsValue)"));
    assert!(bridge.contains("fn push(a0: &mut Log,a1: u32)"));
    assert!(bridge.contains("new Map()"));
}

#[test]
fn shared_identity_is_separate_from_payload_equality() {
    assert_js(
        r#"
        use std::{rc::Rc, sync::Arc, cell::Cell};
        pub fn check(x:u32) -> bool {
            let a=Rc::new(x);
            let b=Rc::clone(&a);
            let c=Rc::new(x);
            let nested=Arc::new(b);
            let absent=Rc::new(None::<u32>);
            let alias=Some(absent.clone());
            let cell=Rc::new(Cell::new(9u32));
            cell.clone().set(14);
            Rc::ptr_eq(&a,&nested) && !Rc::ptr_eq(&a,&c) && a==c
                && alias.is_some() && alias.unwrap().is_none() && Some(c).as_deref()==Some(&x) && cell.get()==14
        }
        pub fn detach(x:u32)->(u32,u32) {
            let mut a=Arc::new(vec![x]);
            let b=a.clone();
            Arc::make_mut(&mut a).push(42);
            let mut v=Arc::unwrap_or_clone(b);
            v[0]=23;
            (a[0],v[0])
        }
    "#,
        r#"
        for (const x of [0,1,42,4294967295]) {
            assert(m.check(x));
            assert.deepEqual(m.detach(x),[x,23]);
        }
    "#,
    );
}

#[test]
fn ordered_collections_use_rust_order_and_mutate_live_values() {
    assert_js(
        r#"
        use std::collections::{BTreeMap,BTreeSet,HashMap,HashSet,VecDeque};
        pub fn keys() -> Vec<String> {
            let mut tree=BTreeMap::new();
            for key in ["𐀀","","漢","a"] {tree.insert(key.to_owned(),1u32);}
            for v in tree.values_mut() { *v+=1; }
            assert!(tree.values().all(|v|*v==2));
            tree.keys().cloned().collect()
        }
        pub fn change()->Vec<u32>{
            let mut queue=VecDeque::new();
            queue.push_back(2u32);
            queue.push_front(1);
            queue.push_back(3);
            *queue.back_mut().unwrap()+=1;
            assert!(queue.remove(5).is_none());
            let mut set: BTreeSet<u32>=queue.iter().copied().collect();
            assert!(set.insert(0));
            let mut seen=HashSet::new();
            let mut table=HashMap::new();
            table.insert("key".to_string(),vec![8u32]);
            let old=table.clone();
            table.get_mut("key").unwrap().push(9);
            assert!(old["key"].len()==1);
            let mut nested=HashMap::new();
            nested.insert(3u32,old);
            let mut other=nested.clone();
            assert!(nested==other);
            other.insert(3,table.clone());
            assert!(nested!=other);
            assert!(seen.insert(0u32) && !seen.insert(0));
            assert!(table.remove("key").unwrap().len()==2);
            set.iter().rev().copied().collect()
        }
    "#,
        r#"
        assert.deepEqual(m.keys(),["a","漢","\uE000","𐀀"]);
        assert.deepEqual(m.change(),[4,2,1,0]);
    "#,
    )
}

#[test]
fn unsupported_ownership_and_keys_fail_at_compile_time() {
    for source in [
        "pub fn count(x:std::rc::Rc<u32>)->usize { std::rc::Rc::strong_count(&x) }",
        "pub fn weak(x:std::sync::Arc<u32>)->bool { std::sync::Arc::downgrade(&x).upgrade().is_some() }",
        "pub fn map(x:std::collections::HashMap<(u32,u32),u32>)->usize { x.len() }",
        "pub fn make(x:&mut std::rc::Rc<Custom>){std::rc::Rc::make_mut(x);} pub struct Custom(u32); impl Clone for Custom {fn clone(&self)->Self{panic!()}}",
    ] {
        assert!(compile(source).is_err(), "{source}");
    }
    for source in [
        "pub fn a(x:&mut Vec<u32>) {x.clear();}",
        "pub fn a(x:u128) -> u128 {x}",
        "pub fn a(x:&str) -> &str {x}",
    ] {
        assert!(compile(source).is_ok(), "{source}");
        assert!(
            super::emit_program(source, None, crate::Target::Native).is_err(),
            "{source}"
        );
    }
}

#[test]
fn entry_api_keeps_the_original_slot_and_shared_slice() {
    assert_js(
        r#"
        use std::{collections::{BTreeMap,HashMap,HashSet},sync::Arc,rc::Rc};
        pub fn run() -> u32 {
            let name: Arc<str>=Arc::from("hello");
            let mut values=vec![4u32,5];
            let data:Rc<[u32]>=Rc::from(values.as_slice());
            values[0]=99;
            let mut calls=0u32;
            let mut table=HashMap::from([(1u32,3u32)]);
            *table.entry(1).and_modify(|n|*n+=1).or_insert_with(||{calls+=1;100})+=1;
            *table.entry(2).or_insert_with_key(|k|{calls+=1;*k})+=3;
            assert!(calls==1);
            let mut index:BTreeMap<String,Vec<Rc<[u32]>>>=BTreeMap::new();
            index.entry(name.to_string()).or_default().push(data.clone());
            let copies = index.entry("hello".to_string()).or_insert(vec![]);
            assert!(Rc::ptr_eq(&copies[0], &data));
            let unique=HashSet::from([1u32,1,2]);
            table[&1]+table[&2]+copies[0][0]+unique.len() as u32
        }
    "#,
        r#"assert.equal(m.run(),16);"#,
    )
}

#[test]
fn native_modules_reject_unrepresentable_boundaries() {
    for source in [
        "pub fn count(x:u128)->u128{x}",
        "pub fn read(x:&[String])->usize { x.len() }",
        "pub fn names()->Vec<String>{Vec::new()}",
        "pub fn handle()->std::rc::Rc<u32>{std::rc::Rc::new(1)}",
    ] {
        let error = super::emit_program(source, None, crate::Target::Native).unwrap_err();
        assert!(error.contains("unsupported native JS boundary"), "{error}");
    }
}

#[test]
fn only_collection_views_request_the_reactive_map_runtime() {
    for (ty, maps) in [
        ("Vec<u32>", false),
        ("std::collections::HashMap<u32,Vec<String>>", true),
        ("std::collections::BTreeSet<String>", true),
    ] {
        let source = format!(
            "pub struct Model{{items:{ty}}} pub fn init()->Model{{Model{{items:Default::default()}}}}"
        );
        let js = super::emit(&source, &[["init".into(), "init".into()]]).unwrap();
        assert_eq!(js.lines().next().unwrap().contains("rx_maps"), maps);
    }
}

#[test]
fn fused_text_operations_keep_rust_byte_offsets_and_short_circuiting() {
    let js = compile(
        r#"
        pub fn probe(s:&str, stop:u8) -> Vec<usize>{
            let mut calls=0;
            let prefix=s.bytes().take_while(|b|{calls+=1;*b!=stop}).count();
            vec![
                s.bytes().next().unwrap_or(0) as usize,
                s.chars().next().unwrap_or(' ') as usize,
                s.bytes().count(),s.chars().count(),s.encode_utf16().count(),
                prefix,calls,s.bytes().rev().take_while(|b| *b!=stop).count(),
                s.bytes().skip(1).take_while(|b| *b!=stop).count(),
            ]
        }
    "#,
    )
    .unwrap();
    for name in [
        "textBytes",
        "utf16",
        "chars",
        "takeWhile",
        "fold",
        "skip",
        "rev",
        "encode",
    ] {
        assert!(
            !js.contains(&format!("function {name}(")),
            "unexpected {name}"
        );
    }
    assert!(js.contains("function byteRun("));
    let mut checks = String::new();
    for s in [
        "",
        "\0",
        "a",
        "ß",
        "中𠮷",
        "𠮷𠮷",
        "áB𠮷中é",
        "e\u{301}",
        "\u{7f}\u{80}\u{7ff}\u{800}\u{ffff}\u{10000}\u{10ffff}",
    ] {
        for stop in s.bytes().chain([0, 255]) {
            let mut calls = 0;
            let prefix = s
                .bytes()
                .take_while(|b| {
                    calls += 1;
                    *b != stop
                })
                .count();
            let expected = [
                s.bytes().next().unwrap_or(0) as usize,
                s.chars().next().unwrap_or(' ') as usize,
                s.len(),
                s.chars().count(),
                s.encode_utf16().count(),
                prefix,
                calls,
                s.bytes().rev().take_while(|b| *b != stop).count(),
                s.bytes().skip(1).take_while(|b| *b != stop).count(),
            ];
            writeln!(
                checks,
                "assert.deepEqual(m.probe({},{stop}),{expected:?});",
                serde_json::json!(s)
            )
            .unwrap();
        }
    }
    assert_module(&js, &checks);
}

#[test]
fn retained_cursors_and_bidirectional_text_splits() {
    assert_js(
        r#"
        pub fn keep(s:&str)->Vec<u8>{
            let mut it=s.bytes();
            let a=it.next().unwrap();
            let b=it.next().unwrap();
            let mut out=vec![b,a];
            out.extend(it);
            out
        }
        pub fn indices(s:&str)->Vec<(usize,char)>{
            let mut it=s.char_indices();
            let mut out=vec![];
            while let Some(c)=it.next_back(){
                out.push(c);
                if let Some(c)=it.next() {out.push(c);}
            }
            out
        }
        pub fn parts(s:&str,sep:char)->Vec<&str>{
            let mut it=s.split_inclusive(sep);
            let mut out=vec![];
            while let Some(v)=it.next_back(){
                out.push(v);
                if let Some(v)=it.next(){out.push(v);}
            }
            out
        }
        pub fn trim(s:&str)->&str{s.trim_matches(|c|c=='𠮷'||c==' ')}
        pub fn split(s:&str, i:usize)->(&str,&str){s.split_at(i)}
    "#,
        r#"
        const bytes=Array.from(new TextEncoder().encode("𠮷abc"));
        [bytes[0],bytes[1]]=[bytes[1],bytes[0]];
        assert.deepEqual(m.keep("𠮷abc"),bytes);
        assert.deepEqual(m.indices("éA𠮷中"),[[7,20013],[0,233],[3,134071],[2,65]]);
        const sep="𠮷".codePointAt(0);
        assert.deepEqual(m.parts("",sep),[]);
        assert.deepEqual(m.parts("𠮷",sep),["𠮷"]);
        assert.deepEqual(m.parts("𠮷a𠮷𠮷b",sep),["b","𠮷","𠮷","a𠮷"]);
        assert.deepEqual(m.parts("a,b,,",44),[",","a,","b,"]);
        assert.equal(m.trim(" 𠮷𠮷aé𠮷 "),"aé");
        assert.deepEqual(m.split("𠮷b",4),["𠮷","b"]);
        assert.throws(()=>m.split("𠮷b",2),RangeError);
    "#,
    );
}

#[test]
fn only_derived_fieldless_equality_is_a_tag_comparison() {
    let js = compile(
        r#"
        #[derive(PartialEq)]
        pub enum Tag{One,Two}
        pub enum Custom{One,Two}
        impl PartialEq for Custom {fn eq(&self,_:&Self)->bool {true}}
        pub fn test()->bool {
            Tag::One!=Tag::Two && Tag::One==Tag::One && Custom::One==Custom::Two
        }
    "#,
    )
    .unwrap();
    assert!(!js.contains("BigInt("));
    assert_module(&js, "assert(m.test());");
}

#[test]
fn byte_cursors_can_meet_inside_any_utf8_scalar() {
    let js = compile(
        r#"
        pub fn drain(s:&str, mask:u32)->Vec<usize> {
            let mut bytes=s.bytes();
            let mut n=0;
            let mut v=Vec::new();
            while bytes.len()>0 {
                let b=if mask & (1<<n)==0 {bytes.next()}else{bytes.next_back()};
                v.push(b.unwrap() as usize);
                v.push(bytes.len());
                n+=1;
            }
            assert!(bytes.next().is_none() && bytes.next_back().is_none());
            v
        }
        pub fn predicate(s:&str,b:u8)->(bool,bool,usize){
            let mut calls=0;
            let found=s.bytes().any(|c| {calls+=1;c==b});
            (found,s.bytes().all(|c|c!=b),calls)
        }
    "#,
    )
    .unwrap();
    assert!(!js.contains("TextEncoder"));
    assert!(js.contains("function testBytes("));
    assert_module(
        &js,
        r#"
        for (const s of ["","\0","𠮷","é𠮷","é\0中","𠮷𠮷","a𠮷中bé"]) {
            const bytes=Array.from(new TextEncoder().encode(s));
            for(let mask=0;mask<2**bytes.length;++mask) {
                const left=bytes.slice(),out=[];
                for(let i=0;left.length;++i) out.push((mask>>i)&1 ? left.pop() : left.shift(),left.length);
                assert.deepEqual(m.drain(s,mask),out);
            }
            for(const b of [...bytes,255]) {
                const i=bytes.indexOf(b);
                assert.deepEqual(m.predicate(s,b),[i>=0,i<0,i<0?bytes.length:i+1]);
            }
        }
    "#,
    );
}

#[test]
fn candidate_scan_checks_the_actual_public_boundary() {
    let dir = std::env::temp_dir().join(format!("flux-candidates-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    std::fs::create_dir(dir.join("nested")).unwrap();
    std::fs::write(dir.join("nested/log.rs"), include_str!("../collections.rs")).unwrap();
    std::fs::write(dir.join("private.rs"), "fn private() -> u32 { 1 }").unwrap();
    std::fs::write(dir.join("wide.rs"), "pub fn wide() -> u128 { 1 }").unwrap();
    let result = super::native::candidates(&dir, &Default::default());
    std::fs::remove_dir_all(dir).unwrap();
    let report: serde_json::Value = serde_json::from_str(&result.unwrap()).unwrap();
    let name = std::path::Path::new("nested").join("log.rs");
    assert_eq!(report["candidates"], serde_json::json!([name]));
    assert_eq!(
        report["rejected"]["private.rs"],
        "no public functions at module scope"
    );
    assert!(
        report["rejected"]["wide.rs"]
            .as_str()
            .unwrap()
            .contains("boundary")
    );
}

#[test]
fn structured_branches_follow_the_original_edges() {
    use crate::flow::{Chunk, Jump, emit};
    use std::collections::BTreeMap;

    // Exercise both directions of every branch, including a jump from a
    // nested switch to an outer loop and an exit at the bottom of a loop.
    let cases: &[(&[[usize; 2]], bool)] = &[
        (&[[0, 0]], true),
        (&[[1, 2], [3, 3], [3, 3], [3, 3]], true),
        (&[[3, 1], [0, 2], [1, 0], [3, 3]], true),
        (&[[1, 2], [2, 2], [1, 1]], false), // Two entries into a cycle.
    ];
    for &(edges, structured) in cases {
        let mut graph = BTreeMap::new();
        for (i, &[left, right]) in edges.iter().enumerate() {
            let mut code =
                format!("if(!n--)return trace;trace.push({i});switch(bits&1){{case 0:bits>>>=1;");
            let first = Jump {
                at: code.len(),
                target: left,
            };
            code.push_str("}bits>>>=1;");
            let second = Jump {
                at: code.len(),
                target: right,
            };
            graph.insert(
                i,
                Chunk {
                    code,
                    jumps: vec![first, second],
                },
            );
        }
        let mut module = String::from("export function trace(bits){let n=8,trace=[];");
        emit(&mut module, &graph, 0);
        module.push('}');
        assert_eq!(!module.contains("switch(pc)"), structured, "{module}");
        let mut checks = String::new();
        for bits in 0..256 {
            let mut id = 0;
            let mut expected = vec![];
            for step in 0..8 {
                expected.push(id);
                id = edges[id][(bits >> step) & 1];
            }
            writeln!(checks, "assert.deepEqual(m.trace({bits}),{expected:?});").unwrap();
        }
        assert_module(&module, &checks);
    }
}

#[test]
fn partition_preserves_optional_small_arrays() {
    let bridge = super::emit_program(
        r#"
        pub fn color(x: u32) -> Option<[u8; 3]> {
            match x { 0 => None, 1 => Some([0,0,0]), _ => Some([1,128,255]) }
        }
        pub fn pair() -> Option<[u8; 2]> { Some([18,52]) }
        pub fn byte() -> Option<[u8; 1]> { Some([0]) }
        "#,
        None,
        crate::Target::Native,
    )
    .unwrap();
    let inline = bridge
        .split_once("inline_js = ")
        .unwrap()
        .1
        .split_once(")]\nextern")
        .unwrap()
        .0;
    let js: String = serde_json::from_str(inline).unwrap();
    assert_module(
        &js,
        r#"
        assert.equal(m.color(0),0);
        assert.equal(m.color(1),0x01000000);
        assert.equal(m.color(2),0x01ff8001);
        assert.equal(m.pair(),0x01003412);
        assert.equal(m.byte(),0x01000000);
    "#,
    );
    assert!(bridge.contains("then_some([b[0],b[1],b[2]])"));
}

#[test]
fn forwarding_preserves_temporaries_across_assignments() {
    assert_js(
        r#"
        pub fn pair(mut n:u32) -> (u32,u32) {
            let before=n;
            n+=2;
            (before,n)
        }
        pub fn rotate(mut a:u32,mut b:u32) -> (u32,u32) {
            let x = a;
            a = b;
            b = x;
            (a,b)
        }
    "#,
        r#"
        assert.deepEqual(m.pair(4),[4,6]);
        assert.deepEqual(m.rotate(12,34),[34,12]);
    "#,
    );
}

#[test]
fn native_words_roundtrip_tags_signed_values_slices_and_wide_bits() {
    let bridge=super::emit_program(r#"
        pub fn wide(pair: (i64,u64)) -> (i64,u64) { pair }
        pub fn alternate(x:Result<u64,i32>)->Result<u64,i32> { x }
        pub fn spans(x:Option<&(std::ops::Range<usize>,usize)>)->Vec<(std::ops::Range<usize>,[u8;3])> {
            let mut out=Vec::new();
            if let Some((r,n))=x { out.push((r.start..r.end,[*n as u8,128,255])); }
            out
        }
        pub fn read(bytes:&[u8],words:&[u32])->u32{words[0]+bytes[0] as u32}
        pub fn color(x:Option<[u8;4]>)->Option<[u8;4]>{x}
    "#,None,crate::Target::Native).unwrap();
    let inline = bridge
        .split_once("inline_js = ")
        .unwrap()
        .1
        .split_once(")]\nextern")
        .unwrap()
        .0;
    let js: String = serde_json::from_str(inline).unwrap();
    assert_module(
        &js,
        r#"
        assert.deepEqual([...m.wide(1,0x80000000,3,0xffffffff)],[1,0x80000000,3,0xffffffff]);
        assert.deepEqual([...m.alternate(0,1,0xffffffff,123)],[0,1,0xffffffff,0]);
        assert.deepEqual([...m.alternate(1,345,123,-2)],[1,0,0,0xfffffffe]);
        assert.deepEqual([...m.spans(0,0,0,0)],[]);
        assert.deepEqual([...m.spans(1,0,0,0)],[0,0,0xff8000]);
        assert.deepEqual([...m.spans(1,1,7,42)],[1,7,0xff802a]);
        assert.equal(m.read(Uint8Array.of(8),Uint32Array.of(257)),265);
        assert.deepEqual([...m.color(0,123)],[0,0]);
        assert.deepEqual([...m.color(1,0xffffffff)],[1,0xffffffff]);
    "#,
    );
}

#[test]
fn derived_arc_copy_on_write_is_structural() {
    assert_js(
        r#"
        use std::sync::Arc;
        #[derive(Clone)]
        enum Tree { Leaf(String), Branch(Vec<Arc<Tree>>) }
        pub fn edit()->bool{
            let mut root=Arc::new(Tree::Branch(vec![Arc::new(Tree::Leaf("a".to_string()))]));
            let snapshot=root.clone();
            if let Tree::Branch(children)=Arc::make_mut(&mut root){
                if let Tree::Leaf(s)=Arc::make_mut(&mut children[0]){s.push_str("b");}
            }
            let check=|node:&Tree,word:&str|match node {
                Tree::Branch(x)=>match &*x[0] {Tree::Leaf(s)=>s==word,_=>false},
                _=>false,
            };
            check(&root,"ab") && check(&snapshot,"a")
        }
    "#,
        "assert(m.edit());",
    );
    let custom = r#"
        use std::sync::Arc;
        struct Effect(u32);
        impl Clone for Effect{fn clone(&self)->Self{panic!()}}
        #[derive(Clone)]
        struct Envelope { effects: Vec<Effect> }
        pub fn edit(value:&mut Arc<Envelope>){Arc::make_mut(value).effects.clear();}
    "#;
    assert!(compile(custom).unwrap_err().contains("effect-free Clone"));
}

#[test]
fn range_bounds_keep_inclusive_exclusive_and_missing_ends() {
    assert_js(
        r#"
        use std::ops::{Bound,RangeBounds};
        fn limits<R:RangeBounds<usize>>(r:R)->(usize,usize){
            let decode=|b:Bound<&usize>|match b {
                Bound::Included(n)=>*n, Bound::Excluded(n)=>*n+100, Bound::Unbounded=>999,
            };
            (decode(r.start_bound()),decode(r.end_bound()))
        }
        pub fn cases()->Vec<(usize,usize)>{
            let mut done=1..=1;done.next();
            vec![limits(done),limits(..),limits(2..),limits(..3),limits(..=4),limits(5..6),limits(7..=8)]
        }
    "#,
        "assert.deepEqual(m.cases(),[[1,101],[999,999],[2,999],[999,103],[999,4],[5,106],[7,8]]);",
    );
}

#[test]
fn copied_enums_detach_only_the_active_payload() {
    assert_js(
        r#"
        #[derive(Clone,Copy)] struct Count{n:u32}
        #[derive(Clone,Copy)] enum Choice{Empty,One(Count),Two{a:Count,b:Count}}
        fn check(x:Choice)->u32{
            let mut y=x;
            match &mut y{Choice::One(v)=>v.n=19,Choice::Two{b,..}=>b.n=21,_=>{}}
            match x{Choice::Empty=>0,Choice::One(v)=>v.n,Choice::Two{a,b}=>a.n+b.n}
        }
        pub fn cases()->Vec<u32>{
            let c=Count{n:4};
            vec![check(Choice::Empty),check(Choice::One(c)),check(Choice::Two{a:c,b:c})]
        }
    "#,
        "assert.deepEqual(m.cases(),[0,4,8]);",
    );
}

#[test]
fn count_char_splits_without_materializing_fields() {
    let source = r#"
        pub fn counts(s:&str)->(usize,usize){
           (s.split('\n').count(),s.split('𠮷').count())
        }
    "#;
    let js = compile(source).unwrap();
    assert!(js.contains("function splitCount("));
    assert!(!js.contains("function splitText("));
    assert_js(
        source,
        r#"
        assert.deepEqual(m.counts(""),[1,1]);
        assert.deepEqual(m.counts("\n𠮷a𠮷\n\n"),[4,3]);
        assert.deepEqual(m.counts("𠮷".repeat(1000)),[1,1001]);
    "#,
    );
}

#[test]
fn repeated_string_measurements_keep_checked_byte_offsets() {
    let source = r#"
        pub fn parts(s:&str, left:usize, right:usize)->(usize,&str,usize){
            (s.len(),&s[left..right],s.len())
        }
        pub fn sizes(input:Vec<String>)->Vec<usize>{
            let mut out=Vec::new();
            for item in input {
                let s=item.as_str();
                out.push(s.len()+s.len());
            }
            out
        }
    "#;
    let js = compile(source).unwrap();
    assert!(js.contains("function cachedSlice("));
    assert_js(
        source,
        r#"
        assert.deepEqual(m.parts("ascii",1,5),[5,"scii",5]);
        assert.deepEqual(m.parts("a𠮷b",1,5),[6,"𠮷",6]);
        assert.throws(()=>m.parts("a𠮷b",1,3),RangeError);
        assert.throws(()=>m.parts("abc",1,4),RangeError);
        assert.throws(()=>m.parts("abc",1,0),RangeError);
        assert.deepEqual(m.sizes(["a","中","𠮷","x","é",""]),[2,6,8,2,4,0]);
    "#,
    );
}

#[test]
fn closed_linear_table_becomes_a_map_without_an_adapter() {
    let source = r#"mod small {
    #[derive(Default)]
    pub struct Places { rows: Vec<(u32, i32)> }
    impl Places {
        pub fn set(&mut self, id:u32, score:i32){
            for (index,old) in &mut self.rows {
                if *index==id { *old=score; return; }
            }
            self.rows.push((id,score));
        }
        pub fn read(&self, id:u32)->Option<i32>{
            for (index,v) in &self.rows {
                if *index==id { return Some(*v); }
            }
            None
        }
        pub fn count(&self)->usize{self.rows.len()}
    }
}
pub fn check()->(Option<i32>,Option<i32>,usize) {
    let mut p=small::Places::default();
    p.set(14,3);
    p.set(14,5);
    p.set(7,-2);
    (p.read(7),p.read(10),p.count())
}
"#;
    let js = crate::module(source, "example.rs".as_ref()).unwrap();
    assert!(js.contains("new Map("));
    assert_module(&js, "assert.deepEqual(m.check(),[-2,null,2])");
    for change in [
        "self.rows.push((id,score)); self.rows.push((id,score));",
        "self.rows.insert(0,(id,score));",
        "self.rows.push((id,score)); self.rows.reverse();",
    ] {
        let changed = source.replace("self.rows.push((id,score));", change);
        let module = changed
            .split_once('{')
            .unwrap()
            .1
            .split_once("}\npub fn check")
            .unwrap()
            .0;
        assert!(crate::storage::infer_module(module).is_none());
    }
    let ordered = source.replace(
        "pub fn count",
        "pub fn first(&self)->u32{self.rows[0].0} pub fn count",
    );
    let module = ordered
        .split_once('{')
        .unwrap()
        .1
        .split_once("}\npub fn check")
        .unwrap()
        .0;
    assert!(crate::storage::infer_module(module).is_none());
}

#[test]
fn utf8_buffers_and_cursor_lengths_follow_the_consumed_range() {
    let source = r#"
        pub fn encoded(c:char)->(String,[u8;5]){
            let mut buf=[7u8;5]; let part=c.encode_utf8(&mut buf[1..]).to_string();(part,buf)
        }
        pub fn short(c:char){let mut buf=[0u8;2];c.encode_utf8(&mut buf);}
        pub fn cursor(s:&str)->(usize,usize,usize,String) {
            let mut it=s.chars();
            let full=it.as_str().len();
            it.next();
            let mut other=it.clone();
            let left=it.as_str().len();
            it.next_back();
            let right=it.as_str().len();
            other.next();
            (full,left,right,other.as_str().to_owned())
        }
        fn step(s:&str,take:usize)->(u8,&str){
            let byte=s.as_bytes()[s.len()-1];
            (byte,&s[take..])
        }
        pub fn split(s:&str, at:usize)->(usize,u8,&str,&str){
            (s.len(),s.as_bytes()[0],&s[..at],&s[at..])
        }
        pub fn separate(s:&str, take:usize)->usize{
            let mut it=s.chars();
            it.next();
            let (_,tail)=step(s,take);
            it.as_str().len()+tail.len()
        }
        pub fn visit(mut s:&str, take:usize)->usize{
            let mut result=0;
            while !s.is_empty() {
                let (byte,next)=step(s,take);
                s=next;
                result+=s.len()+byte as usize;
            }
            result
        }
    "#;
    let js = compile(source).unwrap();
    assert!(js.contains(".remainingBytes()"));
    assert!(js.contains("function cachedSuffix("));
    assert_module(
        &js,
        r#"
        for (const c of ["x","é","中","𠮷","\0"]) {
            const bytes = Array.from(new TextEncoder().encode(c));
            assert.deepEqual(m.encoded(c.codePointAt(0)),[c,[7,...bytes,...Array(4-bytes.length).fill(7)]]);
        }
        assert.throws(()=>m.short(0x20bb7),RangeError);
        assert.deepEqual(m.cursor("中a𠮷"),[8,5,1,"𠮷"]);
        assert.deepEqual(m.cursor(""),[0,0,0,""]);
        assert.equal(m.separate("éあab",2),10);
        const ascii = "x".repeat(4096);
        assert.deepEqual(m.split(ascii,4095),[4096,120,ascii.slice(1),"x"]);
        assert.deepEqual(m.split("𠮷"+ascii,4),[4100,240,"𠮷",ascii]);
        assert.throws(()=>m.split(ascii,4097),RangeError);
        assert.throws(()=>m.split("𠮷"+ascii,3),RangeError);
        const original = TextEncoder.prototype.encode;
        let encoded = 0;
        TextEncoder.prototype.encode = function(s) { encoded += s.length; return original.call(this,s); };
        assert.equal(m.visit("𠮷".repeat(5000),4),4*4999*2500+5000*0xb7);
        TextEncoder.prototype.encode = original;
        assert.equal(encoded,10000);
        assert.throws(()=>m.visit("𠮷".repeat(5000),1),RangeError);
    "#,
    );
}

#[test]
fn custom_exact_size_iterator_checks_both_bounds_and_honours_overrides() {
    let js = compile(
        r#"
        struct Count(usize);
        impl Iterator for Count{
            type Item=usize;
            fn next(&mut self)->Option<usize>{None}
            fn size_hint(&self)->(usize,Option<usize>){(self.0,Some(3))}
        }
        impl ExactSizeIterator for Count{}
        struct Override;
        impl Iterator for Override{
            type Item=usize;
            fn next(&mut self)->Option<usize>{None}
        }
        impl ExactSizeIterator for Override{fn len(&self)->usize{7}}
        pub fn remaining(n:usize)->usize{Count(n).len()}
        pub fn explicit()->usize{Override.len()}
    "#,
    )
    .unwrap();
    assert_module(
        &js,
        "assert.equal(m.remaining(3),3);assert.throws(()=>m.remaining(2));assert.equal(m.explicit(),7)",
    );
}

#[test]
fn binary_runs_only_the_checked_main_and_its_dependencies() {
    for main in ["fn main()", " /* fn main() */ pub fn main ( )"] {
        let source = format!(
            r#"{main} {{ println!("{{}}", twice(21)); }}
            fn twice(v:i32)->i32 {{ v * 2 }}
            pub fn unused<T>(value:T)->T {{value}}
        "#
        );
        let js = super::binary(&source).unwrap();
        assert!(!js.contains("export{"));
        let output = Command::new("node")
            .args(["--input-type=module", "-e", &js])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.stdout, b"42\n");
    }
    for source in [
        "fn helper() {}",
        "fn main(x:u8) {}",
        "fn main()->i32 { 1 }",
        "fn main<T>(){}",
    ] {
        assert!(super::binary(source).is_err(), "{source}");
    }
}

#[test]
fn character_properties_use_the_flux_unicode_version() {
    let js = compile(
        r#"
        pub fn classes(c:char)->(bool,bool,bool,bool,bool) {
            let alphabetic:fn(char)->bool = char::is_alphabetic;
            (alphabetic(c), c.is_alphanumeric(), c.is_numeric(), c.is_lowercase(), c.is_uppercase())
        }
    "#,
    )
    .unwrap();
    assert_eq!(js.matches("=rangeTable(").count(), 2);
    assert_module(
        &js,
        r#"
        assert.deepEqual(m.classes(0x558), [true,true,false,true,false]);
        assert.deepEqual(m.classes(0xa7dd), [true,true,false,false,true]);
        assert.deepEqual(m.classes(0xb2), [false,true,true,false,false]);
        assert.deepEqual(m.classes(0x10ffff), [false,false,false,false,false]);
    "#,
    );
}

#[test]
fn app_root_resolves_view_modules_and_reports_their_errors() {
    let dir = std::env::temp_dir().join(format!("flux-app-root-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let compile = || {
        super::app_in(
            "#[derive(Default)] struct Page { count: Value<u32> } mod panel;",
            &dir.join("root.rs"),
            "Page",
            "default",
            true,
        )
    };
    let source = r#"use super::*;
        impl View for Page {
            fn build(&self, ui: &mut Ui<'_, Self>) { ui.label("ready"); }
        }"#;
    let panel = dir.join("panel.rs");
    std::fs::write(&panel, source).unwrap();
    let ok = compile();
    std::fs::write(&panel, source.replace("ui.label", "ui.unknown_widget")).unwrap();
    let bad = compile();
    std::fs::remove_dir_all(dir).unwrap();
    assert!(ok.unwrap().contains("rx_build"));
    let error = bad.unwrap_err();
    assert!(
        error.contains("panel.rs:3:") && error.contains("unknown_widget"),
        "{error}"
    );
}
