// Run with node dom.mjs [--optimize] [--serve]. Count exactly the assets each page requested.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { brotliCompressSync, gzipSync } from "node:zlib";
import { chromium } from "playwright-core";
import { compile, serve } from "./build.mjs";

const optimize = process.argv.includes("--optimize");
const examples = ["counter", "sign_up", "tasks", "dom_check"];
const folder = compile(examples, "dom", "web-small", optimize ? "rxui-dom-small" : "rxui-dom");
for (const name of examples) {
    let script = name + ".js";
    if (optimize) {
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
        script = name + ".min.js";
        execFileSync("bun", [
            "build",
            join(folder, name + ".js"),
            "--minify",
            "--target=browser",
            "--outfile",
            join(folder, script),
        ]);
    }
    const check = name === "dom_check";
    writeFileSync(
        join(folder, name + ".html"),
        `<!doctype html>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<link rel="icon" href="data:,">
<title>RXUI · ${name}</title>
<style>body{margin:0}main{height:100dvh}</style>
<main id="app"></main>
<script type="module">
import init${check ? ",{start}" : ""} from "./${script}";
await init();
${check ? 'window.start=start; window.demo=start("app");' : ""}
</script>`,
    );
}

async function check(name, page) {
    const button = name => page.getByRole("button", { name, exact: true });
    const field = name => page.getByRole("textbox", { name });
    const text = value => page.getByText(value, { exact: true });
    const focused = locator => locator.evaluate(el => el === document.activeElement);
    if (name === "counter") {
        await button("More").click();
        await button("More").press("Space");
        await text("2").waitFor();
        await button("Less").click();
        await text("1").waitFor();
    } else if (name === "sign_up") {
        assert.equal(await text("Enter your name").count(), 0);
        await button("Sign up").click();
        await text("Enter your name").waitFor();
        assert.equal(await field("Name").getAttribute("aria-invalid"), "true");
        await field("Name").fill("Ada <b>𠮷</b>");
        await text("Enter your name").waitFor({ state: "detached" });
        assert.equal(await field("Name").getAttribute("aria-invalid"), "false");
        await field("Email").fill("ada@example.org");
        const age = field("Age");
        await age.fill("3");
        await age.press("x");
        assert.equal(await age.inputValue(), "3");
        await age.press("6");
        await age.press("Enter");
        await text("Welcome, Ada <b>𠮷</b>!").waitFor();
        assert.equal(await page.locator("dialog b").count(), 0);
        await page.keyboard.press("Escape");
        assert(await focused(age));
        await age.press("Enter");
        await page.keyboard.press("Enter");
        assert.equal(await page.locator("dialog[open]").count(), 0);
    } else if (name === "tasks") {
        const row = await text("Read").elementHandle();
        await button("Done").click();
        await text("0 open").waitFor();
        assert(await row.evaluate(el => el.isConnected));
        await button("Add…").click();
        assert(await focused(page.getByPlaceholder("Name")));
        await page.keyboard.type("Buy milk");
        await page.keyboard.press("Enter");
        await text("Buy milk").waitFor();
        await text("1 open").waitFor();
        const search = page.getByPlaceholder("Search");
        await search.evaluate(el => {
            el.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
            el.value = "Buy";
            el.dispatchEvent(new InputEvent("input", { bubbles: true, isComposing: true }));
        });
        await text("Read").waitFor();
        await search.evaluate(el =>
            el.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true })),
        );
        await text("Read").waitFor({ state: "detached" });
        await button("Done").click();
        await text("0 open").waitFor();
        await search.fill("");
        await text("Read").waitFor();
        assert.equal(await button("Reopen").count(), 3);
    } else {
        const grid = page.getByRole("checkbox", { name: "Grid" });
        const pixels = () => page.locator("canvas").evaluate(el => el.toDataURL());
        const initial = await pixels();
        await grid.press("Space");
        assert.equal(await grid.isChecked(), false);
        assert.notEqual(await pixels(), initial);
        const noGrid = await pixels();
        await text("Invert").click();
        assert.notEqual(await pixels(), noGrid);
        assert(await page.getByRole("switch").isChecked());
        const high = await text("High gain").elementHandle();
        await page.getByRole("slider", { name: "Gain" }).press("ArrowRight");
        await text("Gain 51%").waitFor();
        assert(await high.evaluate(el => el.isConnected));
        assert.equal(await page.evaluate(() => demo.commits()), 1);
        await page.evaluate(() => demo.reset());
        await text("Gain 25%").waitFor();
        await text("High gain").waitFor({ state: "detached" });
        await page.evaluate(() => demo.later());
        await text("Gain 75%").waitFor();
        await text("High gain").waitFor();
        const list = page.getByRole("list");
        await list.press("ArrowDown");
        assert.equal(await page.locator("[data-selected]").textContent(), "Sample 1");
        await list.evaluate(el => {
            el.scrollTop = el.scrollHeight;
        });
        await text("Sample 100000").waitFor();
        const count = await page.getByRole("listitem").count();
        assert(count < 30);
        assert.equal(await page.evaluate(() => demo.builds()), 1);
        const reads = await page.evaluate(() => demo.reads());
        assert(reads >= count && reads < 1000);
        console.log(`100,000 rows, ${count} mounted at the end, ${reads} reads, one build`);
        await page.setViewportSize({ width: 420, height: 820 });
        await page.waitForFunction(
            count => document.querySelectorAll('[role="listitem"]').length > count,
            count,
        );
        await text("Sample 100000").waitFor();
        await text("Sample 100000").click();
        await list.press("ArrowUp");
        assert.equal(await page.locator('[aria-current="true"]').textContent(), "Sample 99999");
        assert.equal(await page.evaluate(() => demo.builds()), 1);
        // Mounting into an occupied container must leave the first app alone.
        assert(
            await page.evaluate(() => {
                try {
                    start("app");
                } catch {
                    return true;
                }
                return false;
            }),
        );
        // The mounts share a clock but keep separate values and event listeners.
        await page.evaluate(() => {
            const other = document.createElement("main");
            other.id = "other";
            document.body.append(other);
            window.second = start("other");
        });
        await page.locator("#other").getByRole("slider").press("ArrowLeft");
        await text("Gain 49%").waitFor();
        await text("Gain 75%").waitFor();
        await page.evaluate(() => demo.free());
        assert.equal(await page.locator("#app > *").count(), 0);
        await page.evaluate(() => second.later());
        await text("Gain 75%").waitFor();
        await page.evaluate(() => second.free());
        await page.evaluate(() => {
            window.demo = start("app");
        });
        await text("Gain 50%").waitFor();
        await page.evaluate(() => demo.free());
    }
}

const server = await serve(folder);
if (process.argv.includes("--serve")) {
    for (const name of examples) console.log(server.origin + "/" + name + ".html");
} else {
    const browser = await chromium.launch({ channel: "chromium" });
    try {
        const results = {};
        for (const name of examples) {
            const page = await browser.newPage({ viewport: { width: 420, height: 600 } });
            page.setDefaultTimeout(5000);
            const files = new Set();
            const errors = [];
            page.on("pageerror", error => errors.push(error));
            page.on("response", r => {
                if (r.url().startsWith(server.origin + "/")) files.add(new URL(r.url()).pathname.slice(1));
            });
            await page.goto(server.origin + "/" + name + ".html");
            await page.locator(".rx-root").waitFor();
            assert.equal(await page.locator("canvas").count(), Number(name === "dom_check"));
            await check(name, page);
            assert.deepEqual(errors, []);
            assert(files.has(name + "_bg.wasm"));
            const bytes = Array.from(files, file => readFileSync(join(folder, file)));
            const sum = f => bytes.reduce((n, data) => n + f(data).length, 0);
            results[name] = {
                raw: sum(x => x),
                gzip: sum(x => gzipSync(x, { level: 9 })),
                brotli: sum(brotliCompressSync),
            };
            await page.close();
        }
        console.table(results);
    } finally {
        await browser.close();
        server.close();
    }
}
