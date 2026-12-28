// Compare rustc_lexer's complete token kinds and UTF-8 lengths against the
// same Rust caller with the original dependency, including malformed input.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { compileModule } from "./snapshot.mjs";

const root = mkdtempSync(join(process.env.RAMTMP || tmpdir(), "flux-lexer-test-"));
const write = (name, source) => writeFileSync(join(root, name), source);
const version = process.argv.includes("--previous-memchr") ? "2.8.3" : "2.8.4";
const cargo = process.env.RXUI_CARGO ?? "cargo";

const direct = !!process.env.RXUI_FLUXC;

try {
    write(
        "Cargo.toml",
        `[package]
name="lexer_probe"
version="0.1.0"
edition="2024"
[workspace]
[lib]
path="lib.rs"
[[example]]
name="oracle"
path="main.rs"
[dependencies]
rustc_lexer={package="ra-ap-rustc_lexer",version="=0.186.0"}
unicode-ident="=1.0.27"
unicode-properties={version="=0.1.5",default-features=false,features=["emoji"]}
memchr="=${version}"
[dev-dependencies]
serde_json="1"
`,
    );
    write(
        "lib.rs",
        `use rustc_lexer::{UNICODE_VERSION,tokenize,FrontmatterAllowed,Cursor,strip_shebang,is_ident,validate_raw_str};
pub fn search(s:&[u8],a:u8,b:u8,c:u8)->[Option<usize>;6] {
    use memchr::{memchr,memchr2,memchr3,memrchr,memrchr2,memrchr3};
    [memchr(a,s),memchr2(a,b,s),memchr3(a,b,c,s),
     memrchr(a,s),memrchr2(a,b,s),memrchr3(a,b,c,s)]
}
${
    direct
        ? `pub fn positions(s:&[u8],a:u8,b:u8)->(usize,[Option<usize>;3]){
    let mut matches=memchr::memchr2_iter(a,b,s);
    (memchr::memchr_iter(a,s).count(),[matches.next(),matches.next_back(),matches.next()])
}`
        : ""
}
pub fn properties(c:char)->u8 {
    use unicode_properties::UnicodeEmoji;
    (unicode_ident::is_xid_start(c) as u8)
        | ((unicode_ident::is_xid_continue(c) as u8)<<1)
        | ((c.is_emoji_char() as u8)<<2)
        | ((c.is_emoji_component() as u8)<<3)
        | ((c.is_emoji_char_or_emoji_component() as u8)<<4)
}
pub fn lex(s:&str,front:bool)->Vec<(String,u32)>{
    let policy=if front{ FrontmatterAllowed::Yes }else{ FrontmatterAllowed::No };
    let mut out=Vec::new();
    for token in tokenize(s,policy){
        out.push((format!("{:?}",token.kind),token.len));
    }
    out
}
pub fn extras(s:&str)->((u8,u8,u8),Option<usize>,bool,bool,bool){
    let mut cursor=Cursor::new(s,FrontmatterAllowed::No);
    (UNICODE_VERSION,strip_shebang(s),is_ident(s),s.starts_with('r') && validate_raw_str(s,1).is_ok(),cursor.guarded_double_quoted_string().is_some())
}
`,
    );
    write(
        "main.rs",
        `fn main(){
    let properties:Vec<u8>=(char::MIN..=char::MAX).map(lexer_probe::properties).collect();
    std::fs::write("properties.bin",properties).unwrap();
    let (cases, searches):(Vec<(String,bool)>,Vec<(Vec<u8>,u8,u8,u8)>)=serde_json::from_reader(std::io::stdin()).unwrap();
    let hits:Vec<_>=searches.iter().map(|(s,a,b,c)| lexer_probe::search(s,*a,*b,*c)).collect();
    std::fs::write("searches.json",serde_json::to_vec(&hits).unwrap()).unwrap();
    ${
        direct
            ? `let positions:Vec<_>=searches.iter().map(|(s,a,b,_)| lexer_probe::positions(s,*a,*b)).collect();
    std::fs::write("positions.json",serde_json::to_vec(&positions).unwrap()).unwrap();`
            : ""
    }
    for (text,front) in cases{
        println!("{}",serde_json::to_string(&(lexer_probe::lex(&text,front),lexer_probe::extras(&text))).unwrap());
    }
}
`,
    );
    const fragments = [
        "",
        " ",
        "\t",
        "\r\n",
        "\n",
        "\0",
        "\u0085",
        "\u00ad",
        "a",
        "中",
        "𝜋",
        "𝟘",
        "e\u0301",
        "\u200d",
        "\u{1f642}",
        "\u{11bc0}",
        "𠮷",
        "fn f<'r#type>() {let π=1.25e-12f64;}",
        "'lifetime",
        "'_",
        "'r",
        "'\\u{a}'",
        "'\\0'",
        "'a",
        "'a'",
        "b'x'",
        'c"hi"',
        "r#type",
        "k#fn",
        "0x_",
        "0xef_u8",
        "0o7",
        "0b_100",
        "0.0",
        "0..=3",
        "1e+",
        "1e-90f32",
        ".",
        "?",
        "->",
        "=>",
        "+",
        "'",
        "!",
        "#",
        ";",
        "::",
        'br##"𠮷 "##',
        'cr#""#',
        'r#"real"#',
        'r#"unfinished',
        'b"unfinished',
        '"\\"\n"',
        '#"guard"#',
        "// x\n",
        "/// hi",
        "//!\r\n",
        "/*",
        "/* nested /*a*/ */",
        "*/",
        "/**",
        "/*!",
        "\ufeff",
        "#![allow(dead_code)]",
        "#!/usr/bin/env rust\nfn main() {}",
        "#! /* hi */ [feature(foo)]",
        "---Cargo.toml\n---\n",
    ];
    const cases = fragments.map(source => [source, false]);
    for (const hashes of [0, 1, 2, 5, 255, 256]) {
        const d = "#".repeat(hashes);
        cases.push(["r" + d + '"foo\n"' + d + "suffix", false]);
    }
    for (const source of [
        "---\nkey = 3\n---\nfn main() {}",
        "   ---hi\nbody\n---",
        "------\nbody\n    ---",
        "---cargo\n//! text",
        "---\nbody",
    ]) {
        cases.push([source, true]);
    }
    let seed = 41240;
    for (let i = 0; i < 1024; i++) {
        let source = "";
        for (let j = 0; j < 20; j++) {
            seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
            source += fragments[seed % fragments.length];
        }
        cases.push([source, i % 5 === 0]);
    }
    const searches = [];
    for (let a = 0; a < 256; a++) {
        const bytes = Array.from({ length: a * 2 }, (_, i) => (29 * i + 113) & 255);
        searches.push([bytes, a, 0, 255], [bytes, a, a, a], [[a, 0, a, 255], a, 255, 0]);
    }
    const output = execFileSync(
        cargo,
        ["run", "--example", "oracle", "--offline", "--release", "--target-dir", join(root, "target")],
        {
            cwd: root,
            input: JSON.stringify([cases, searches]),
            encoding: "utf8",
            maxBuffer: 32 * 1024 * 1024,
        },
    )
        .trim()
        .split("\n");
    assert.equal(output.length, cases.length);
    const module = join(root, "compiled.mjs");
    const route = compileModule(join(root, "lib.rs"), module, join(root, "Cargo.toml"));
    assert.equal(route, process.env.RXUI_FLUXC ? "cargo" : "linked");
    globalThis.WebAssembly = undefined;
    const { lex, extras, properties, search, positions } = await import(pathToFileURL(module));
    const results = JSON.parse(readFileSync(join(root, "searches.json"), "utf8"));
    assert.deepEqual(
        searches.map(args => search(...args)),
        results,
    );
    if (direct) {
        const expected = JSON.parse(readFileSync(join(root, "positions.json"), "utf8"));
        for (const [i, [bytes, a, b, c]] of searches.entries()) {
            const offset = i % 8;
            const storage = new Uint8Array(bytes.length + offset + 1).fill(a);
            storage.set(bytes, offset);
            const view = storage.subarray(offset, offset + bytes.length);
            assert.deepEqual(search(view, a, b, c), results[i]);
            assert.deepEqual(positions(view, a, b), expected[i]);
        }
        console.log(
            searches.length,
            "offset views matched native memchr searches, counts and iterator positions",
        );
    }
    console.log(searches.length * 6, "forward and reverse byte searches matched native memchr", version);
    const expected = readFileSync(join(root, "properties.bin"));
    let scalar = 0;
    for (let c = 0; c <= 0x10ffff; c++) {
        if (c >= 0xd800 && c <= 0xdfff) continue;
        const actual = properties(c);
        if (actual !== expected[scalar]) assert.equal(actual, expected[scalar], "U+" + c.toString(16));
        scalar++;
    }
    assert.equal(scalar, expected.length);
    console.log("Five Unicode predicates matched native Rust for", scalar, "scalars");
    let n = 0;
    for (const [i, [source, front]] of cases.entries()) {
        const tokens = lex(source, front);
        assert.deepEqual(
            [tokens, extras(source)],
            JSON.parse(output[i]),
            JSON.stringify({ i, source, front }),
        );
        n += tokens.length;
    }
    console.log(n, "Rust tokens matched native rustc_lexer across", cases.length, "inputs");
} finally {
    rmSync(root, { recursive: true, force: true });
}
