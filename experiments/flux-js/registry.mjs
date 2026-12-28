// Renamed registry dependencies with no Flux adapters. Compare the original
// implementation against rustc, including transpositions and multibyte input.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { compileModule } from "./snapshot.mjs";

const direct = !!process.env.RXUI_FLUXC;
const smallvec = `pub fn small(n:usize)->Vec<usize>{
    let mut x=compact::SmallVec::<[u16;3]>::new();
    for i in 0..n { x.push(i as u16); }
    let start=x.spilled();
    x.truncate(2);
    let short=x.spilled();
    x.shrink_to_fit();
    let back=x.spilled();
    x.insert_from_slice(0,&[5,9]);
    let mut y=x.clone();
    y[0]=12;
    let mut z=compact::SmallVec::<[u16;3]>::with_capacity(n);
    let initial=z.capacity();
    for i in 0..n { z.push(i as u16); }
    z.reserve_exact(8);
    let reserved=z.capacity();
    z.insert(0,80);
    let removed=z.remove(n);
    z.shrink_to_fit();
    vec![x.inline_size(), start as usize, short as usize, back as usize,
         x.len(), x[0] as usize, y[0] as usize, initial, reserved, z.capacity(), removed as usize]
}`;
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
indices={package="str_indices",version="=0.4.4"}
${direct ? 'compact={package="smallvec",version="1"}' : ""}
`,
    );
    write(
        "lib.rs",
        `use distance::{levenshtein,osa_distance};
use indices::{chars,utf16};
${direct ? smallvec : ""}
pub fn indexes(s:&str,i:usize)->Vec<usize> {
    let lines=indices::lines_lf::count_breaks(s);
    let before=indices::lines_lf::from_byte_idx(s,i);
    let line=indices::lines_lf::to_byte_idx(s,i);
    vec![chars::count(s),chars::from_byte_idx(s,i),chars::to_byte_idx(s,i),
         utf16::count(s),utf16::count_surrogates(s),utf16::from_byte_idx(s,i),utf16::to_byte_idx(s,i),
         lines,before,line]
}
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
    const samples = [...words, "abc\r\né🙂z\n".repeat(64), "𠮷".repeat(257), "x".repeat(1025)];
    write(
        "main.rs",
        `fn main(){
    ${direct ? 'for n in 0..=64 { println!("{:?}",registry_probe::small(n)); }' : ""}
    let words = ${JSON.stringify(words)};
    for a in words { for b in words {
        let (x,y,z) = registry_probe::compare(a,b);
        println!("{x} {y} {z}");
    }}
    for s in ${JSON.stringify(samples)} {
        for i in 0..=s.len()+2 {
            println!("{:?}",registry_probe::indexes(s,i));
        }
    }
}`,
    );
    const output = execFileSync(
        process.env.RXUI_CARGO ?? "cargo",
        ["run", "--offline", "--release", "--target-dir", join(root, "target")],
        { cwd: root, encoding: "utf8", maxBuffer: 4 * 1024 * 1024 },
    )
        .trim()
        .split("\n");
    const path = join(root, "distance.mjs");
    const route = compileModule(join(root, "lib.rs"), path, join(root, "Cargo.toml"));
    assert.equal(route, direct ? "cargo" : "linked");
    // Correct output alone would also pass if every counter fell back.
    const js = readFileSync(path, "utf8");
    for (const expression of [
        "charCount(v1)",
        "(v1.length-charCount(v1))",
        "(splitCount(v1,String.fromCharCode(10))-1)",
    ])
        assert(js.includes("return " + expression + "}"), "missing reduction " + expression);
    globalThis.WebAssembly = undefined;
    const m = await import(pathToFileURL(path));
    if (direct) {
        for (let n = 0; n <= 64; ++n) assert.deepEqual(m.small(n), JSON.parse(output.shift()));
        console.log(
            "SmallVec capacity, reserve, insert, remove, spill, re-inline and clone checks matched native Rust",
        );
    }
    let i = 0;
    for (const a of words)
        for (const b of words) assert.deepEqual(m.compare(a, b), output[i++].split(" ").map(Number));
    const distances = i;
    for (const s of samples)
        for (let j = 0; j <= Buffer.byteLength(s) + 2; j++)
            assert.deepEqual(m.indexes(s, j), JSON.parse(output[i++]));
    assert.equal(i, output.length);
    console.log(
        distances * 3,
        "strsim results and",
        (i - distances) * 10,
        "str_indices results matched native Rust without adapters",
    );
} finally {
    rmSync(root, { recursive: true, force: true });
}
