// Build and measure web examples with the same compressor settings.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { brotliCompressSync, gzipSync } from "node:zlib";

export function optimizeFiles(folder, name) {
    const wasm = join(folder, name + "_bg.wasm");
    execFileSync("wasm-opt", [
        wasm,
        "-Oz",
        "--gufa",
        "-Oz",
        "--converge",
        "--strip-debug",
        "--strip-producers",
        "-o",
        wasm,
    ]);
    const script = name + ".min.js";
    execFileSync("bun", [
        "build",
        join(folder, name + ".js"),
        "--minify",
        "--target=browser",
        "--outfile",
        join(folder, script),
    ]);
    return script;
}

export function sizes(folder, files) {
    const size = { raw: 0, gzip: 0, brotli: 0, wasmBrotli: 0 };
    for (const file of files) {
        const bytes = readFileSync(join(folder, file));
        const brotli = brotliCompressSync(bytes).length;
        size.raw += bytes.length;
        size.gzip += gzipSync(bytes, { level: 9 }).length;
        size.brotli += brotli;
        if (file.endsWith(".wasm")) size.wasmBrotli += brotli;
    }
    return size;
}

export function domPage(name, entry) {
    return `<!doctype html>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<link rel="icon" href="data:,">
<title>RXUI · ${name}</title>
<style>body{margin:0}main{height:100dvh}</style>
<main id="app"></main>
<script type="module">
${entry}
</script>`;
}
