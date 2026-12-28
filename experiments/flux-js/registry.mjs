// A renamed registry dependency with no Flux adapter. Compare the original
// implementation against rustc, including transpositions and multibyte input.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { compileModule } from "./snapshot.mjs";

const root = mkdtempSync(join(process.env.RAMTMP || tmpdir(), "flux-registry-"));
const write = (name, source) => writeFileSync(join(root, name), source);
try {
    write(
        "Cargo.toml",
        `[workspace]
[package]
name="registry_probe"
version="0.0.0"
edition="2024"
[lib]
path="lib.rs"
[[bin]]
name="oracle"
path="main.rs"
[dependencies]
distance={package="strsim",version="=0.11.1"}
`,
    );
    write(
        "lib.rs",
        `use distance::{levenshtein,osa_distance};
pub fn compare(a:&str,b:&str)->(usize,usize,f64){
    (levenshtein(a,b),osa_distance(a,b),distance::normalized_levenshtein(a,b))
}
`,
    );
    const words = [
        "",
        "a",
        "aa",
        "on",
        "no",
        "cat",
        "act",
        "kitten",
        "sitting",
        "é",
        "é",
        "中",
        "中文",
        "a𠮷",
        "𠮷a",
        "𠮷",
        "a".repeat(130),
    ];
    write(
        "main.rs",
        `fn main(){
    let words = ${JSON.stringify(words)};
    for a in words { for b in words {
        let (x,y,z) = registry_probe::compare(a,b);
        println!("{x} {y} {z}");
    }}
}`,
    );
    const output = execFileSync(
        process.env.RXUI_CARGO ?? "cargo",
        ["run", "--offline", "--release", "--target-dir", join(root, "target")],
        { cwd: root, encoding: "utf8" },
    )
        .trim()
        .split("\n");
    const path = join(root, "distance.mjs");
    compileModule(join(root, "lib.rs"), path, join(root, "Cargo.toml"));
    globalThis.WebAssembly = undefined;
    const m = await import(pathToFileURL(path));
    let i = 0;
    for (const a of words)
        for (const b of words) assert.deepEqual(m.compare(a, b), output[i++].split(" ").map(Number));
    assert.equal(i, output.length);
    console.log(i * 3, "strsim results matched native Rust without an adapter");
} finally {
    rmSync(root, { recursive: true, force: true });
}
