// Optional compatibility path for Cargo libraries outside the direct Flux subset.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

import { buildPartition } from "./partition.mjs";
import { compileNativeModule } from "./snapshot.mjs";
import { features, scalarizeModule } from "./scalar.mjs";

export function compileCargoJs({
    root,
    args,
    input,
    stage,
    name,
    initialize,
    scalarize = false,
    nativeModules = {},
    manifest,
    partition,
}) {
    // wasm2js needs a single function table and scalar returns. Disable externref
    // in the Rust bindings as well as in the CLI. Prebuilt std can advertise
    // newer features even when nothing in the linked module uses them.
    const key = "CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS";
    const flags = "-Ctarget-feature=-reference-types,-multivalue";
    const env = { ...process.env, [key]: [process.env[key], flags].filter(Boolean).join(" ") };
    // Keep native JS objects behind wasm-bindgen handles. Select a whole
    // typed module before Rust erases collection types and pointer provenance.
    for (const [key, source] of Object.entries(nativeModules)) {
        if (!/^[A-Z][A-Z0-9_]*$/.test(key)) throw new Error("Invalid native module name " + key);
        const file = resolve(stage, key + ".rs");
        compileNativeModule(resolve(root, source), file, manifest && resolve(root, manifest), args);
        env["RXUI_NATIVE_" + key] = file;
    }
    const run = (tool, ...args) => execFileSync(tool, args, { cwd: root, env, stdio: "inherit" });
    const report = partition && buildPartition({ root, args, stage, input, env, manifest: partition });
    if (report) {
        console.log("Cargo partitions", report.selected);
        writeFileSync(
            join(stage, "partition.json"),
            JSON.stringify(
                { selected: report.selected, rejected: report.rejected, linked: report.linked },
                null,
                2,
            ),
        );
    }
    if (report?.wasm) input = report.wasm;
    else run(process.env.RXUI_CARGO ?? "cargo", ...args);
    const stripped = join(stage, "stripped.wasm");
    const scalar = join(stage, "scalar.wasm");
    const debug = scalarize ? ["-g"] : [];
    run("wasm-opt", ...debug, input, "--strip-target-features", "-o", stripped);
    run("wasm-opt", ...debug, stripped, ...features, "--emit-target-features", "-o", scalar);
    run(
        "wasm-bindgen",
        "--target",
        "bundler",
        "--no-typescript",
        ...(scalarize ? [] : ["--remove-name-section"]),
        "--remove-producers-section",
        "--out-dir",
        stage,
        "--out-name",
        name,
        scalar,
    );

    const base = join(stage, name + "_bg");
    const translated = base + ".mjs";
    let module = base + ".wasm";
    if (initialize) {
        // Run a deterministic, host-independent export exactly once. Wizer
        // rejects calls into the host and removes the initializer export.
        const image = join(stage, "initialized.wasm");
        run("wizer", "--init-func", initialize, "--wasm-bulk-memory", "true", "-o", image, module);
        verifyImage(module, image, initialize);
        module = image;
    }
    const reduced = join(stage, "reduced.wasm");
    const symbols = execFileSync(
        "wasm-opt",
        [
            module,
            "--precompute-propagate",
            "-O1",
            "--converge",
            ...(scalarize ? ["--print-function-map"] : []),
            "-o",
            reduced,
        ],
        { cwd: root, env, encoding: "utf8", maxBuffer: 32 * 1024 * 1024 },
    );
    let engine = reduced;
    if (scalarize) {
        engine = join(stage, "promoted.wasm");
        console.log("Scalar replacement", scalarizeModule(reduced, engine, symbols));
    }
    run("wasm2js", engine, "--pedantic", "-Os", "-o", translated);
    // wasm-bindgen caches views until the previous buffer detaches. Binaryen
    // copies on grow and leaves those views live. Transfer detaches them and
    // preserves all bytes without a second copy in JS.
    const source = readFileSync(translated, "utf8");
    const grow =
        /var newBuffer = new ArrayBuffer\(newPages << 16\);\s*var newHEAP8 = new Int8Array\(newBuffer\);\s*newHEAP8.set\(HEAP8\);/;
    if (!grow.test(source)) throw new Error("Unrecognized wasm2js memory growth. Expected Binaryen 133.");
    writeFileSync(translated, source.replace(grow, "var newBuffer = buffer.transfer(newPages * 65536);"));
    const entry = join(stage, name + ".js");
    const loader = readFileSync(entry, "utf8");
    const specifier = "./" + name + "_bg.wasm";
    if (!loader.includes(specifier)) throw new Error("Expected wasm-bindgen bundler output");
    let js = loader.replace(specifier, "./" + name + "_bg.mjs");
    if (initialize) {
        // Wizer consumed this build-only entry. Do not expose a dead binding.
        js = js.replace(
            /export \{([^}]+)\} from/,
            (_, names) =>
                "export {" +
                names
                    .split(",")
                    .filter(n => n.trim() !== initialize)
                    .join(",") +
                "} from",
        );
    }
    writeFileSync(entry, js);
    return report;
}

// The original and initialized engines must have identical linear memory
// before any browser effects. Never call an imported function at build time.
function verifyImage(source, image, initialize) {
    function instantiate(file) {
        const module = new WebAssembly.Module(readFileSync(file));
        const imports = Object.create(null);
        for (const { module: path, name, kind } of WebAssembly.Module.imports(module)) {
            if (kind !== "function") throw new Error("Unsupported initialization import " + name);
            (imports[path] ??= Object.create(null))[name] = () => {
                throw new Error("Initialization called " + name);
            };
        }
        return new WebAssembly.Instance(module, imports).exports;
    }
    const before = instantiate(source);
    const after = instantiate(image);
    before[initialize]();
    if (initialize in after || !Buffer.from(before.memory.buffer).equals(Buffer.from(after.memory.buffer)))
        throw new Error("Initialized heap differs from runtime initialization");
    console.log("Verified initialized heap bytes", after.memory.buffer.byteLength);
}
