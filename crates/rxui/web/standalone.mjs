import { gzipSync } from "node:zlib";

/**
 * Build the body of an inline module for a self-contained WebDom page.
 * Supply a bundled wasm-bindgen web module with automatic startup and its Wasm
 * as byte buffers. The page must allow inline scripts and blob module imports.
 */
export function inlineModule(js, wasm, { gzip = true } = {}) {
    const encoded = bytes => (gzip ? gzipSync(bytes, { level: 9 }) : bytes).toString("base64");
    return `async function unpack(data) {
    const bytes = Uint8Array.from(atob(data), c => c.charCodeAt(0));
    if (!${gzip}) return bytes;
    const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream("gzip"));
    return new Response(stream).arrayBuffer();
}
const [js, wasm] = await Promise.all([unpack("${encoded(js)}"), unpack("${encoded(wasm)}")]);
const url = URL.createObjectURL(new Blob([js], { type: "text/javascript" }));
try {
    const { default: init } = await import(url);
    await init({ module_or_path: wasm });
} finally {
    URL.revokeObjectURL(url);
}`;
}
