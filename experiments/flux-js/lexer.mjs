// Compare rustc_lexer's complete token kinds and UTF-8 lengths against the
// same Rust caller with the original dependency, including malformed input.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { lexer } from "./partition.mjs";
import { compileModule } from "./snapshot.mjs";

const root = mkdtempSync(join(process.env.RAMTMP || tmpdir(), "flux-lexer-test-"));
const write = (name, source) => writeFileSync(join(root, name), source);
const cargo = process.env.RXUI_CARGO ?? "cargo";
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
[[bin]]
name="oracle"
path="main.rs"
[dependencies]
rustc_lexer={package="${lexer.name}",version="=${lexer.version}"}
unicode-ident="=1.0.27"
unicode-properties={version="=0.1.5",default-features=false,features=["emoji"]}
serde_json="1"
`,
    );
    write(
        "lib.rs",
        `use rustc_lexer::{UNICODE_VERSION,tokenize,FrontmatterAllowed,Cursor,strip_shebang,is_ident,validate_raw_str};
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
    let cases:Vec<(String,bool)>=serde_json::from_reader(std::io::stdin()).unwrap();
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
    const output = execFileSync(
        cargo,
        ["run", "--offline", "--release", "--target-dir", join(root, "target")],
        {
            cwd: root,
            input: JSON.stringify(cases),
            encoding: "utf8",
            maxBuffer: 32 * 1024 * 1024,
        },
    )
        .trim()
        .split("\n");
    assert.equal(output.length, cases.length);
    const module = join(root, "compiled.mjs");
    compileModule(join(root, "lib.rs"), module, join(root, "Cargo.toml"), [], [lexer]);
    globalThis.WebAssembly = undefined;
    const { lex, extras } = await import(pathToFileURL(module));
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
