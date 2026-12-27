use std::fmt::Write;
use std::process::Command;

use super::{bindings, compile};

#[path = "../navigation.rs"]
mod navigation;

fn assert_js(source: &str, assertions: &str) {
    let module = compile(source).unwrap();
    let script = format!(
        r#"import assert from "node:assert/strict";
        const m = await import("data:text/javascript," + encodeURIComponent(process.argv[1]));
        {assertions}"#
    );
    let result = Command::new("node")
        .args(["--input-type=module", "-e", &script, &module])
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
fn diagnostics_and_unsupported_input_stop_emission() {
    for bad in [
        "pub fn broken( {",
        "pub fn wrong(x: bool) -> u32 { x }",
        "pub fn uninit() -> i32 { let x: i32; x }",
        "pub fn float(x: f64) -> f64 { x }",
        "pub fn capacity(s: String) -> usize { s.capacity() }",
        "pub unsafe fn bad() -> u32 { 10 }",
        "pub fn bad() -> u32 { unsafe { 10 } }",
        "pub fn bad(p: *const i32) -> i32 { 0 }",
        "pub fn bad() -> u32 { extern \"C\" { fn f(); } 1 }",
        "pub fn nested(x: Option<Option<u32>>) -> bool { x.is_none() }",
        "struct State { hidden: f64 } pub fn f() {}",
        "struct Vec { field: i32 } pub fn f() {}",
        "pub fn alias(s: &mut String) { let a = &mut *s; s.clear(); a.clear(); }",
        "pub fn generic<T>(x: T) -> T { x }",
        "pub fn nested() -> i32 { fn inner() -> i32 { 1 } inner() }",
        "struct Point { x: i32 }",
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
