// Exercise one Rust implementation through both Cargo builds and direct Flux.
// Run separately from the JS suite because this builds a wasm-bindgen crate.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { brotliCompressSync } from "node:zlib";

import { compileCargoJs } from "./cargo-js.mjs";
import { compareNative } from "./native.mjs";
import { compileModule } from "./snapshot.mjs";

function build(root, native) {
    const stage = join(root, native ? "native" : "scalar");
    mkdirSync(stage);
    const target = "wasm32-unknown-unknown";
    const args = ["build", "--release", "--target-dir", "target", "--target", target];
    if (native) args.push("--locked");
    const report = compileCargoJs({
        root,
        stage,
        args,
        input: join(root, "target", target, "release/history.wasm"),
        name: "history",
        scalarize: true,
        partition: native ? "Cargo.toml" : undefined,
    });
    if (native) assert.deepEqual(report.selected, ["revisions/lib.rs"]);
    const file = join(stage, "bundle.mjs");
    execFileSync("bun", [
        "build",
        join(stage, "history.js"),
        "--target=browser",
        "--minify",
        "--outfile",
        file,
    ]);
    const src = readFileSync(file);
    const brotli = brotliCompressSync(src).length;
    console.log(native ? "Native" : "Scalar", src.length, "bytes,", brotli, "Brotli");
    return { url: pathToFileURL(file), brotli };
}

function keys(seed) {
    return Uint32Array.from({ length: 4096 }, () => {
        seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
        return seed % 51;
    });
}

function compare(Scalar, Native, flux) {
    let hits = 0;
    for (let seed = 0; seed < 4; seed++) {
        const a = new Scalar(),
            b = new Native(),
            c = flux.create();
        for (const [i, id] of keys(seed).entries()) {
            const edit = i % 5 !== 0;
            const step = edit ? "push" : "restore";
            const expected = a[step](id);
            if (!edit && expected) hits++;
            assert.equal(b[step](id), expected);
            assert.equal(flux[step](c, id), expected);
            assert.equal(b.checksum(), a.checksum());
            assert.equal(flux.checksum(c), a.checksum());
            const values = Array.from(a.snapshot());
            assert.deepEqual(Array.from(b.snapshot()), values);
            assert.deepEqual(flux.snapshot(c), values);
        }
        a.free();
        b.free();
    }
    assert(hits > 0 && hits < 4 * 820);
    console.log("16,384 operations matched across three builds,", hits, "restores found a snapshot");
}

function bench(Scalar, Native, scalar, native) {
    const sample = (History, ids) => {
        const log = new History();
        let sum = 0;
        const start = performance.now();
        for (let i = 0; i < ids.length; i++) {
            sum += i % 5 ? log.push(ids[i]) : Number(log.restore(ids[i]));
        }
        const ms = performance.now() - start;
        const digest = [sum, log.checksum(), ...log.snapshot()];
        log.free();
        return { ms, digest };
    };
    const times = [[], []];
    for (let i = -4; i < 20; i++) {
        const ids = keys(i + 19);
        const order = i % 2 ? [1, 0] : [0, 1];
        const samples = order.map(k => sample([Scalar, Native][k], ids));
        assert.deepEqual(samples[0].digest, samples[1].digest);
        if (i >= 0) order.forEach((k, j) => times[k].push(samples[j].ms));
    }
    console.table({
        LOG: compareNative(
            { ...scalar, samples: { edit: times[0] } },
            { ...native, samples: { edit: times[1] } },
            20,
        ),
    });
    for (const [i, t] of times.entries()) {
        t.sort((a, b) => a - b);
        console.log(
            i ? "Native" : "Scalar",
            "ms per 4,096 changes, median",
            (t[9] + t[10]) / 2,
            "p95",
            t[18],
        );
    }
}

const root = mkdtempSync(join(process.env.RAMTMP || tmpdir(), "rxui-collections-"));
try {
    const log = join(root, "revisions/lib.rs");
    for (const name of ["revisions", "facade"]) {
        const dir = join(root, name);
        mkdirSync(dir);
        writeFileSync(
            join(dir, "Cargo.toml"),
            `[package]
name = "${name}"
version = "0.1.0"
edition = "2024"
[lib]
path = "lib.rs"
${name === "facade" ? '[dependencies]\nstore = { package = "revisions", path = "../revisions" }' : ""}
`,
        );
    }
    copyFileSync(join(import.meta.dirname, "collections.rs"), log);
    writeFileSync(join(root, "facade/lib.rs"), "pub use store::*;\n");
    writeFileSync(
        join(root, "Cargo.toml"),
        `[package]
name = "history"
version = "0.1.0"
edition = "2024"
[lib]
path = "lib.rs"
crate-type = ["cdylib"]
[dependencies]
wasm-bindgen = "=0.2.130"
log = { package = "facade", path = "facade" }
[workspace]
members = ["facade","revisions"]
[profile.release]
opt-level = "z"
lto = "fat"
panic = "abort"
codegen-units = 1
`,
    );
    writeFileSync(
        join(root, "lib.rs"),
        `use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct History(log::Log);
#[wasm_bindgen]
impl History {
    #[wasm_bindgen(constructor)]
    pub fn new() -> History { History(log::create()) }
    pub fn push(&mut self, id: u32) -> u32 { log::push(&mut self.0, id) }
    pub fn restore(&mut self, id: u32) -> bool { log::restore(&mut self.0, id) }
    pub fn checksum(&self) -> u32 { log::checksum(&self.0) }
    pub fn snapshot(&self) -> Vec<u32> { log::snapshot(&self.0) }
}
`,
    );
    const scalar = build(root, false);
    const files = ["Cargo.lock", "revisions/Cargo.toml", "revisions/lib.rs"];
    const originals = () => files.map(file => readFileSync(join(root, file)));
    const before = originals();
    const native = build(root, true);
    assert.deepEqual(originals(), before);
    const direct = join(root, "direct.mjs");
    compileModule(log, direct);
    globalThis.WebAssembly = undefined;
    const { History: Scalar } = await import(scalar.url);
    const { History: Native } = await import(native.url);
    compare(Scalar, Native, await import(pathToFileURL(direct)));
    if (process.argv.includes("--bench")) bench(Scalar, Native, scalar, native);
} finally {
    rmSync(root, { recursive: true, force: true });
}
