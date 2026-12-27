// Build a standalone HTML file from a single RXUI view.
import { lstatSync, readFileSync, statSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { compile, serve } from "../../crates/rxui/tests/browser/build.mjs";
import { domPage } from "../../crates/rxui/tests/browser/bundle.mjs";
import { buildApp, palette } from "./snapshot.mjs";

export function launch(engine = "chromium", chromiumArgs = []) {
    const { chromium, firefox, webkit } = createRequire(
        resolve(import.meta.dirname, "../../crates/rxui/tests/browser/package.json"),
    )("playwright-core");
    if (engine === "webkit") return webkit.launch();
    if (engine === "firefox") return firefox.launch();
    if (engine !== "chromium") throw new Error("Expected chromium, firefox or webkit");
    return chromium.launch({
        channel: "chromium",
        args: [
            "--disable-gpu",
            "--use-angle=swiftshader",
            "--disable-gpu-compositing",
            "--disable-accelerated-2d-canvas",
            ...chromiumArgs,
        ],
    });
}

export async function controls(browser, folder, origin) {
    const page = await browser.newPage();
    try {
        writeFileSync(
            join(folder, "controls.html"),
            domPage("flux_controls", 'import init from "./flux_controls.js"; await init();'),
        );
        await page.goto(origin + "/controls.html");
        return await palette(page);
    } finally {
        await page.close();
    }
}

async function main(source, type, constructor, output, ...extra) {
    const [host, module, wasm, engine] = extra;
    if (
        !output ||
        !source.endsWith(".rs") ||
        !output.endsWith(".html") ||
        (extra.length &&
            (host !== "--host" ||
                !module ||
                (extra.length !== 2 && (extra.length !== 4 || wasm !== "--wasm"))))
    )
        throw new Error(
            "expected FILE.rs TYPE CONSTRUCTOR OUTPUT.html [--host MODULE.mjs [--wasm ENGINE.wasm]]",
        );
    if (module && (!/\.[cm]?js$/.test(module) || !statSync(module).isFile()))
        throw new Error("expected a JavaScript component module");
    if (engine && (!engine.endsWith(".wasm") || !statSync(engine).isFile()))
        throw new Error("expected a Wasm file");
    const options = { components: module && resolve(module), wasm: engine && readFileSync(engine) };
    const existing = lstatSync(output, { throwIfNoEntry: false });
    if (existing && (!existing.isFile() || existing.nlink > 1))
        throw new Error("expected a regular HTML output file");
    const dir = mkdtempSync(join(process.env.RAMTMP || tmpdir(), "flux-js-"));
    try {
        const folder = compile(["flux_controls"], "dom", "web-small", join(dir, "controls"));
        const browser = await launch();
        try {
            const host = await serve(folder);
            try {
                const theme = await controls(browser, folder, host.origin);
                writeFileSync(output, buildApp(theme, dir, resolve(source), type, constructor, options));
            } finally {
                host.close();
            }
        } finally {
            await browser.close();
        }
    } finally {
        rmSync(dir, { recursive: true, force: true });
    }
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url)
    await main(...process.argv.slice(2)).catch(error => {
        if (error.status == null) console.error("flux-js: " + error.message);
        process.exitCode = 1;
    });
