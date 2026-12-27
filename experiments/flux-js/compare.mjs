// Use the same HTML, bundler and compression as the WebDom size tests.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { compile, serve } from "../../crates/rxui/tests/browser/build.mjs";
import { domPage, optimizeFiles, sizes } from "../../crates/rxui/tests/browser/bundle.mjs";

const root = resolve(import.meta.dirname, "../..");
const { chromium } = createRequire(join(root, "crates/rxui/tests/browser/package.json"))("playwright-core");
const cargo = process.env.RXUI_CARGO ?? "cargo";
const read = path => readFileSync(path, "utf8");
const run = (tool, args, env = process.env) =>
    execFileSync(tool, args, { cwd: root, encoding: "utf8", env, stdio: ["ignore", "pipe", "inherit"] });

function bundle(dir, code) {
    const input = join(dir, "entry.js");
    writeFileSync(input, code);
    const js = run("bun", ["build", input, "--target=browser", "--minify"]).trim();
    assert(js.length > 0 && !/<\/script/i.test(js));
    return js;
}

// The current wasm-bindgen module has a second table for externref. Build
// integer handles instead. Remove the prebuilt std's stale feature declaration
// before bindgen chooses its ABI. Keep its imports and initialization intact.
function translate(dir) {
    run(
        cargo,
        [
            "build",
            "--locked",
            "-p",
            "rxui",
            "--no-default-features",
            "--features",
            "dom",
            "--example",
            "counter",
            "--profile",
            "web-small",
            "--target",
            "wasm32-unknown-unknown",
        ],
        {
            ...process.env,
            CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS: "-Ctarget-feature=-reference-types,-multivalue",
        },
    );
    const target = resolve(root, process.env.CARGO_TARGET_DIR ?? "target");
    const raw = join(dir, "counter.wasm");
    run("wasm-opt", [
        join(target, "wasm32-unknown-unknown/web-small/examples/counter.wasm"),
        "--strip-target-features",
        "-o",
        raw,
    ]);
    run("wasm-bindgen", [
        "--target",
        "web",
        "--no-typescript",
        "--remove-name-section",
        "--remove-producers-section",
        "--out-dir",
        dir,
        raw,
    ]);
    const flags = [
        "--enable-bulk-memory",
        "--enable-nontrapping-float-to-int",
        "--enable-sign-ext",
        "--enable-mutable-globals",
    ];
    const wasm = join(dir, "small.wasm");
    run("wasm-opt", [
        join(dir, "counter_bg.wasm"),
        ...flags,
        "-Oz",
        "--gufa",
        "-Oz",
        "--converge",
        "--strip-debug",
        "--strip-producers",
        "-o",
        wasm,
    ]);
    const asm = run("wasm2js", [wasm, ...flags, "-Oz", "--emscripten"]);
    const glue = read(join(dir, "counter.js"));
    const loader = glue.indexOf("async function __wbg_load(");
    assert(
        loader > 0 && asm.includes("function instantiate(info)"),
        "check wasm-bindgen and Binaryen output",
    );
    return domPage(
        "counter",
        bundle(
            dir,
            glue.slice(0, loader) +
                asm +
                "\n__wbg_finalize_init({exports:instantiate(__wbg_get_imports())});",
        ),
    );
}

function hydrate(dir, html) {
    writeFileSync(
        join(dir, "actions.js"),
        run(cargo, [
            "run",
            "--quiet",
            "--locked",
            "--manifest-path",
            "experiments/flux-js/Cargo.toml",
            "--",
            "--counter",
        ]),
    );
    // Counter-specific wiring. The Rust handlers own all changes to the value.
    const js = bundle(
        dir,
        `
        import { less, more } from "./actions.js";
        const label = document.querySelector('[data-rx=label]');
        const count = { value: Number(label.textContent) };
        const buttons = document.querySelectorAll('button');
        [less, more].forEach((action, i) => {
            buttons[i].onclick = () => {
                action(count);
                label.textContent = count.value;
            };
        });`,
    );
    return html.replace("</body>", () => `<script type="module">${js}</script></body>`);
}

async function exercise(browser, origin, name, wasm) {
    const page = await browser.newPage({ viewport: { width: 320, height: 110 } });
    page.setDefaultTimeout(5000);
    const errors = [];
    const files = new Set();
    page.on("pageerror", e => errors.push(e.message));
    page.on("request", req => files.add(new URL(req.url()).pathname.slice(1)));
    if (!wasm)
        await page.addInitScript(() => {
            globalThis.WebAssembly = undefined;
        });
    await page.goto(origin + "/" + name);
    const less = page.getByRole("button", { name: "Less" });
    const more = page.getByRole("button", { name: "More" });
    const label = page.locator("[data-rx=label]");
    await more.waitFor();
    const html = await page.evaluate(() => {
        const doc = document.documentElement.cloneNode(true);
        doc.querySelector("script").remove();
        return "<!doctype html>" + doc.outerHTML;
    });
    const states = [];
    async function capture(expected) {
        assert.equal(await label.textContent(), String(expected));
        states.push({
            tree: await page.locator("main").ariaSnapshot(),
            focus: await page.evaluate(() => document.activeElement.closest("button")?.textContent),
            pixels: await page.screenshot(),
        });
    }
    await capture(0);
    await less.hover();
    await capture(0);
    await less.click();
    await capture(-1);
    await page.keyboard.press("Tab");
    await capture(-1);
    await page.keyboard.press("Space");
    await capture(0);
    await page.keyboard.press("Enter");
    await capture(1);
    for (let i = 0; i < 9; ++i) await more.click();
    await capture(10);
    await page.setViewportSize({ width: 240, height: 80 });
    await capture(10);
    assert.deepEqual(errors, []);
    if (!wasm) assert.deepEqual([...files], [name]);
    else assert(files.has("counter_bg.wasm"));
    await page.close();
    return { states, html, files };
}

const temp = mkdtempSync(join(process.env.RAMTMP || tmpdir(), "flux-js-"));
try {
    const translated = process.argv.includes("--wasm2js") ? translate(temp) : null;
    const folder = compile(["counter"], "dom", "web-small", "rxui-flux-js");
    const script = optimizeFiles(folder, "counter");
    const page = domPage("counter", `import init from "./${script}";\nawait init();\n`);
    writeFileSync(join(folder, "wasm.html"), page);
    const browser = await chromium.launch({
        channel: "chromium",
        args: [
            "--disable-gpu",
            "--use-angle=swiftshader",
            "--disable-gpu-compositing",
            "--disable-accelerated-2d-canvas",
        ],
    });
    const host = await serve(folder);
    try {
        const baseline = await exercise(browser, host.origin, "wasm.html", true);
        const results = { WebDom: sizes(folder, baseline.files) };
        const pages = { Flux: hydrate(temp, baseline.html) };
        assert(!baseline.html.includes("<script"), "expected a static counter snapshot");
        if (translated) pages.Binaryen = translated;
        for (const [name, html] of Object.entries(pages)) {
            const file = name.toLowerCase() + ".html";
            writeFileSync(join(folder, file), html);
            const { states, files } = await exercise(browser, host.origin, file, false);
            for (const [i, state] of states.entries()) {
                const reference = baseline.states[i];
                assert.equal(state.tree, reference.tree, name + " accessibility at " + i);
                assert.equal(state.focus, reference.focus, name + " focus at " + i);
                assert(state.pixels.equals(reference.pixels), name + " pixels at " + i);
            }
            results[name] = sizes(folder, files);
        }
        console.table(results);
        console.log(`${baseline.states.length} matching states. Open ${join(folder, "flux.html")}`);
    } finally {
        host.close();
        await browser.close();
    }
} finally {
    rmSync(temp, { recursive: true, force: true });
}
