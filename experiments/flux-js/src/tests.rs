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
        "pub fn wide(x: u64) -> u64 { x }",
        "pub fn div(x: i32, y: i32) -> i32 { x / y }",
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
