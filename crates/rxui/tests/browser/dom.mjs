// Run with node dom.mjs [--optimize] [--canvas-sizes] [--serve | --pictures DIR]. Count exactly the assets each page requested.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { chromium } from "playwright-core";
import { inlineModule } from "../../web/standalone.mjs";
import { compile, serve } from "./build.mjs";
import { domPage, optimizeFiles, sizes } from "./bundle.mjs";
import { parity } from "./parity.mjs";

const picturesAt = process.argv.indexOf("--pictures");
if (picturesAt >= 0 && (!process.argv[picturesAt + 1] || process.argv.includes("--serve"))) {
    throw new Error("Use --pictures DIR to compare both renderers or --serve to run the pages.");
}
const pictures = picturesAt < 0 ? null : resolve(process.argv[picturesAt + 1]);
if (pictures) {
    mkdirSync(pictures, { recursive: true });
    execFileSync(
        process.env.RXUI_CARGO ?? "cargo",
        ["run", "-p", "rxui", "--example", "dom_check", "--features", "dom", "--locked", "--", pictures],
        { cwd: new URL("../../../../", import.meta.url), stdio: "inherit" },
    );
}
const canvasSizes = process.argv.includes("--canvas-sizes");
const optimize = canvasSizes || process.argv.includes("--optimize");
const examples = ["counter", "sign_up", "tasks", "dom_check", "scratchpad"];
const folder = compile(examples, "dom", "web-small", optimize ? "rxui-dom-small" : "rxui-dom");
const standalone = join(folder, "../Scratchpad.html");

// Same views, profile, minifier, compression and target. WebCanvas embeds Source Sans.
async function measureCanvas(browser, results, features, backend) {
    const views = ["counter", "sign_up"];
    const dir = compile(views, features, "web-small", "rxui-canvas-" + backend);
    const host = await serve(dir);
    try {
        for (const name of views) {
            const script = optimizeFiles(dir, name);
            const html = `<!doctype html>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<link rel="icon" href="data:,">
<title>RXUI · ${name}</title>
<style>body{margin:0}canvas{display:block;width:100%;height:100dvh}</style>
<canvas id="app"></canvas>
<script type="module">
import init from "./${script}";
await init();
</script>`;
            writeFileSync(join(dir, name + ".html"), html);
            const page = await browser.newPage();
            const files = new Set();
            const errors = [];
            page.on("pageerror", error => errors.push(error));
            page.on("response", response => {
                const url = new URL(response.url());
                if (url.origin === host.origin) files.add(url.pathname.slice(1));
            });
            await page.goto(host.origin + "/" + name + ".html");
            const label = name === "counter" ? "More" : "Sign up";
            await page.getByRole("button", { name: label }).waitFor({ state: "attached", timeout: 12000 });
            assert.deepEqual(errors, []);
            assert(files.has(name + "_bg.wasm"));
            results[name + " canvas " + backend] = sizes(dir, files);
            await page.close();
        }
    } finally {
        host.close();
    }
}

for (const name of examples) {
    const script = optimize ? optimizeFiles(folder, name) : name + ".js";
    const check = name === "dom_check";
    const entry = `import init${check ? ",{start,start_editing}" : ""} from "./${script}";
await init();
${check ? 'Object.assign(window, { start, start_editing, demo: start("app") });' : ""}`;
    writeFileSync(join(folder, name + ".html"), domPage(name, entry));
    if (optimize && name === "scratchpad") {
        const js = readFileSync(join(folder, script));
        const wasm = readFileSync(join(folder, name + "_bg.wasm"));
        writeFileSync(standalone, domPage(name, inlineModule(js, wasm)));
    }
}

async function incremental(page, body, button, file) {
    const prefix = ("青𠮷 e\u0301".repeat(30) + "\n").repeat(500);
    const initial = prefix + "🌏aaa" + prefix;
    await file("large.txt", initial);
    await button("Discard and open").click();
    await page.getByText("large.txt", { exact: true }).waitFor();
    await body.focus();
    await body.evaluate((el, offset) => {
        // Observe both directions at the Wasm boundary. ASCII arguments bypass TextEncoder.
        const host = el.closest(".rx-root").page;
        const send = host.dispatch;
        const decode = TextDecoder.prototype.decode;
        window.edits = [];
        window.largest = 0;
        host.dispatch = (id, action, value, start, end) => {
            if (id === el.rxId) edits.push([action, value, start, end]);
            return send(id, action, value, start, end);
        };
        TextDecoder.prototype.decode = function (bytes, ...args) {
            largest = Math.max(largest, bytes?.byteLength ?? 0);
            return decode.call(this, bytes, ...args);
        };
        el.setSelectionRange(offset, offset + 2);
    }, prefix.length);
    await page.keyboard.insertText("🌍");
    await body.press("ArrowRight");
    await body.press("a");
    await body.press("Backspace");
    const at = prefix.length;
    assert.deepEqual(await page.evaluate(() => edits), [
        ["edit", "🌍", at, at + 2],
        ["edit", "a", at + 3, at + 3],
        ["edit", "", at + 3, at + 4],
    ]);
    await body.evaluate((el, offset) => {
        const input = () => el.dispatchEvent(new InputEvent("input", { bubbles: true }));
        // No beforeinput, a common high surrogate, then a common low surrogate.
        el.setRangeText("🌎", offset, offset + 2);
        input();
        el.setRangeText("𐌎", offset, offset + 2);
        input();
        el.setSelectionRange(offset, offset + 2);
        el.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
        el.setRangeText("zh", offset, offset + 2);
        input();
        el.setRangeText("中", offset, offset + 2);
        el.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true }));
        input();
    }, at);
    assert.deepEqual(await page.evaluate(() => edits.slice(3)), [
        ["edit", "🌎", at, at + 2],
        ["edit", "𐌎", at, at + 2],
        ["edit", "中", at, at + 2],
    ]);
    // Drive Chromium's composition machinery, including replacement of the marked text.
    await body.evaluate((el, pos) => el.setSelectionRange(pos, pos + 1), at);
    const ime = await page.context().newCDPSession(page);
    await ime.send("Input.imeSetComposition", { text: "ni", selectionStart: 2, selectionEnd: 2 });
    assert.equal(await page.evaluate(() => edits.length), 6);
    await ime.send("Input.insertText", { text: "你" });
    await ime.detach();
    assert.deepEqual(await page.evaluate(() => edits.slice(6)), [["edit", "你", at, at + 1]]);
    assert((await page.evaluate(() => largest)) < 1024, "Rust sent the document back during an edit");
    const saved = page.waitForEvent("download");
    await button("Save copy").click();
    const download = await saved;
    assert.equal(readFileSync(await download.path(), "utf8") === prefix + "你aaa" + prefix, true);
    await download.delete();
}

async function checkEditing(page) {
    await page.evaluate(() => {
        window.editing = start_editing("app");
    });
    try {
        const message = page.getByRole("textbox", { name: "Message", exact: true });
        const reference = page.getByRole("textbox", { name: "Reference", exact: true });
        const contents = () => page.evaluate(() => editing.contents());
        const select = (start, end) => message.evaluate(
            (el, [start, end]) => el.setSelectionRange(start, end, "backward"), [start, end],
        );
        const selection = () =>
            message.evaluate(el => [el.selectionStart, el.selectionEnd, el.selectionDirection]);
        const ax = await page.context().newCDPSession(page);
        const state = async (name, property) => {
            const { nodes } = await ax.send("Accessibility.getFullAXTree");
            const node = nodes.find(node =>
                !node.ignored && node.role.value === "textbox" && node.name.value === name);
            assert(node, `Missing accessible textbox "${name}"`);
            return node.properties.find(p => p.name === property)?.value.value;
        };
        assert.equal(await state("Reference", "readonly"), true);
        await reference.press("x");
        assert.equal(await reference.inputValue(), "Reference text");

        await message.focus();
        await select(1, 3);
        await page.evaluate(() => editing.update("++A🌏B"));
        assert.deepEqual(await selection(), [3, 5, "backward"], "preserve both ends after a prefix edit");
        await page.evaluate(() => editing.update("++A🌏B!"));
        assert.deepEqual(await selection(), [3, 5, "backward"], "leave a selection before a suffix edit");

        await select(3, 3);
        const compose = text => ax.send("Input.imeSetComposition", {
            text, selectionStart: text.length, selectionEnd: text.length,
        });
        await compose("ni");
        assert.equal(await message.inputValue(), "++Ani🌏B!");
        assert.equal(await contents(), "++A🌏B!");
        // Some engines report the key at the end of a composition without isComposing.
        // Dispatch only the key event so Chromium's textarea default action cannot end the CDP draft.
        await message.dispatchEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
        assert.equal(await page.evaluate(() => editing.submits()), 0);
        await compose("");
        assert.equal(await message.inputValue(), "++A🌏B!");
        assert.equal(await contents(), "++A🌏B!");

        await select(3, 5);
        await compose("ni");
        await page.evaluate(() => editing.update("New document"));
        assert.equal(await message.inputValue(), "++AniB!");
        await ax.send("Input.insertText", { text: "你" });
        assert.equal(await message.inputValue(), "New document");
        assert.equal(await contents(), "New document");

        await message.press("Shift+Enter");
        assert.match(await contents(), /\n/);
        assert.equal(await page.evaluate(() => editing.submits()), 0);
        await page.keyboard.down("Enter");
        await page.keyboard.down("Enter");
        await page.keyboard.up("Enter");
        assert.equal(await page.evaluate(() => editing.submits()), 1, "holding Enter submits once");
        await message.press("ControlOrMeta+Enter");
        assert.equal(await page.evaluate(() => editing.submits()), 2);

        await page.evaluate(() => editing.disable(true));
        assert.equal(await message.isDisabled(), true);
        assert.equal(await state("Message", "disabled"), true);
        await reference.focus();
        await page.keyboard.press("Shift+Tab");
        assert.equal(await message.evaluate(el => el === document.activeElement), false);
        await page.evaluate(() => editing.disable(false));
        await reference.focus();
        await page.keyboard.press("Shift+Tab");
        assert.equal(await message.evaluate(el => el === document.activeElement), true);
        await ax.detach();
        // Removing the click target also invalidates its own accessible name.
        const remove = name => page.getByRole("button", { name, exact: true });
        await remove("Remove Ada of 2").click();
        await remove("Remove Bea of 1").click();
        assert.equal(await page.getByRole("button", { name: /^Remove / }).count(), 0);
    } finally {
        await page.evaluate(() => editing.free());
    }
}

async function check(name, page) {
    const button = name => page.getByRole("button", { name, exact: true });
    const field = name => page.getByRole("textbox", { name });
    const text = value => page.getByText(value, { exact: true });
    const focused = locator => locator.evaluate(el => el === document.activeElement);
    if (name === "counter") {
        const more = await button("More").boundingBox();
        assert.equal(more.y + more.height / 2, 300);
        assert.equal(more.height, 28);
        await button("More").click();
        await button("More").press("Space");
        await text("2").waitFor();
        await button("Less").click();
        await text("1").waitFor();
    } else if (name === "sign_up") {
        const input = field("Name");
        const ime = await page.context().newCDPSession(page);
        assert.equal(await text("Enter your name").count(), 0);
        await input.focus();
        await ime.send("Input.imeSetComposition", { text: "Ad", selectionStart: 2, selectionEnd: 2 });
        // Revalidate while the field still has focus. Its bound text is unchanged.
        await button("Sign up").evaluate(el => el.click());
        await text("Enter your name").waitFor();
        const { nodes } = await ime.send("Accessibility.getFullAXTree");
        const nameField = nodes.find(node =>
            !node.ignored && node.role.value === "textbox" && node.name.value === "Name");
        assert(nameField, "the visible label names the textbox");
        assert.equal(nameField.properties.find(p => p.name === "invalid").value.value, "true");
        assert.equal(nameField.description.value, "Enter your name");
        assert.equal(
            await text("Enter your name").evaluate(el => getComputedStyle(el, "::before").width),
            "12px",
        );
        await ime.send("Input.insertText", { text: "Ada <b>𠮷</b>" });
        await ime.detach();
        await text("Enter your name").waitFor({ state: "detached" });
        assert.equal(await input.getAttribute("aria-invalid"), "false");
        assert.equal(await input.getAttribute("aria-description"), "");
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
        await page.keyboard.down("Enter");
        await page.keyboard.down("Enter");
        await page.keyboard.up("Enter");
        assert.equal(await page.locator("dialog[open]").count(), 1, "held submit leaves a new dialog open");
        await page.keyboard.press("Escape");
    } else if (name === "scratchpad") {
        const body = field("Document");
        const file = async (name, data) => {
            const chooser = page.waitForEvent("filechooser");
            await button("Open…").click();
            const input = await chooser;
            assert.equal(await input.element().getAttribute("accept"), "text/*,.txt,.md,.rs,.toml");
            await input.setFiles(name ? { name, mimeType: "text/plain", buffer: Buffer.from(data) } : []);
        };
        const downloadIcon = await button("Save copy").evaluate(
            el => getComputedStyle(el, "::before").maskImage,
        );
        assert.equal(decodeURIComponent(downloadIcon).split("<path ").length - 1, 3);
        // Autofill and assistive input can arrive without a preceding beforeinput.
        await body.evaluate(el => {
            el.value = "initial";
            el.dispatchEvent(new InputEvent("input", { bubbles: true }));
        });
        await text("1 line · 1 word").waitFor();
        assert.equal(await body.evaluate(el => typeof el.before), "function");
        await body.fill("One two");
        await body.press("Enter");
        await body.pressSequentially("Three");
        await text("2 lines · 3 words").waitFor();
        await body.press("Shift+ArrowLeft");
        await body.press("Shift+ArrowLeft");
        await body.press("x");
        assert.equal(await body.inputValue(), "One two\nThrx");
        await body.press("ControlOrMeta+z");
        assert.equal(await body.inputValue(), "One two\nThree");
        await body.press("ControlOrMeta+Shift+z");
        assert.equal(await body.inputValue(), "One two\nThrx");
        await file();
        assert.equal(await body.inputValue(), "One two\nThrx");
        assert.equal(await button("Discard and open").count(), 0);
        await file("雪.txt", "猫 𠮷\r\n三\n");
        await button("Cancel").click();
        assert.equal(await body.inputValue(), "One two\nThrx");
        await file("雪.txt", "\uFEFF猫 𠮷\r\n三\n");
        await button("Discard and open").click();
        await text("雪.txt").waitFor();
        await text("3 lines · 3 words").waitFor();
        assert.equal(await body.inputValue(), "猫 𠮷\n三\n");
        await file("invalid.txt", [255, 255]);
        await text("Could not read the file as UTF-8.").waitFor();
        assert.equal(await body.inputValue(), "猫 𠮷\n三\n");
        await body.fill("a\n\nHello 🌏\n");
        const downloaded = page.waitForEvent("download");
        await button("Save copy").click();
        const copy = await downloaded;
        assert.equal(copy.suggestedFilename(), "雪.txt");
        assert.equal(readFileSync(await copy.path(), "utf8"), "a\n\nHello 🌏\n");
        await copy.delete();
        await incremental(page, body, button, file);
        await page.setViewportSize({ width: 320, height: 420 });
        assert(
            await body.evaluate(
                el => el.clientHeight > 270 && document.documentElement.scrollWidth === 320,
            ),
        );
    } else if (name === "tasks") {
        const row = await text("Read").elementHandle();
        await button("Done").click();
        await text("0 open").waitFor();
        assert(await row.evaluate(el => el.isConnected));
        await button("Add…").click();
        assert(await focused(page.getByPlaceholder("Name")));
        assert.equal((await page.locator("dialog").boundingBox()).height, 96);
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
        assert.equal((await page.getByRole("switch").boundingBox()).width, 28);
        assert.equal((await page.locator("canvas").boundingBox()).height, 80);
        const pixels = () => page.locator("canvas").evaluate(el => el.toDataURL());
        const initial = await pixels();
        const waveform = page.getByRole("group", { name: "Waveform" });
        const flip = waveform.getByRole("button", { name: "Invert waveform" });
        assert.equal(await flip.getAttribute("aria-description"), "Gain 50%");
        assert.equal(await flip.getAttribute("aria-pressed"), "false");
        const ax = await page.context().newCDPSession(page);
        const accessible = async () => {
            const { nodes } = await ax.send("Accessibility.getFullAXTree");
            return nodes.filter(node => !node.ignored);
        };
        const buttons = nodes =>
            nodes.filter(node => node.role.value === "button" && node.name.value === "Invert waveform");
        const before = await accessible();
        assert.equal(buttons(before).length, 1);
        assert.equal(buttons(before)[0].description.value, "Gain 50%");
        assert(!before.some(node => node.role.value === "Canvas"));
        assert(before.some(node => node.name.value === "Grid visible"));
        const original = await flip.elementHandle();
        await flip.press("Space");
        assert.equal(await flip.getAttribute("aria-pressed"), "true");
        assert.equal(
            buttons(await accessible())[0].properties.find(p => p.name === "pressed").value.value,
            "true",
        );
        assert(await original.evaluate(el => el === document.activeElement));
        assert.notEqual(await pixels(), initial);
        await flip.press("Enter");
        assert.equal(await pixels(), initial);
        await page.locator("canvas").click();
        assert.equal(await flip.getAttribute("aria-pressed"), "true");
        await flip.press("Space");
        assert.equal(await pixels(), initial);
        await text("Grid visible").waitFor({ state: "attached" });
        await grid.press("Space");
        await text("Grid visible").waitFor({ state: "detached" });
        assert(!(await accessible()).some(node => node.name.value === "Grid visible"));
        await ax.detach();
        assert.equal(await grid.isChecked(), false);
        assert.notEqual(await pixels(), initial);
        const noGrid = await pixels();
        await text("Invert").click();
        assert.notEqual(await pixels(), noGrid);
        assert(await page.getByRole("switch").isChecked());
        const high = await text("High gain").elementHandle();
        await page.getByRole("slider", { name: "Gain" }).press("ArrowRight");
        await text("Gain 51%").waitFor();
        assert.equal(await flip.getAttribute("aria-description"), "Gain 51%");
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
        await page.setViewportSize({ width: 540, height: 820 });
        await page.waitForFunction(() => {
            const el = document.querySelector("[data-rx-parts] button");
            return el.offsetWidth === 508;
        });
        assert.deepEqual(await flip.boundingBox(), await page.locator("canvas").boundingBox());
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
        await checkEditing(page);
    }
}

async function checkDark(browser, origin) {
    const page = await browser.newPage({ colorScheme: "dark" });
    await page.goto(origin + "/dom_check.html");
    assert.equal(await page.locator(".rx-root").evaluate(el => getComputedStyle(el).colorScheme), "dark");
    await page.close();
}

const server = await serve(folder);
if (process.argv.includes("--serve")) {
    for (const name of examples) console.log(server.origin + "/" + name + ".html");
} else {
    const browser = await chromium.launch({ channel: "chromium" });
    try {
        const results = {};
        for (const name of examples) {
            const page = await browser.newPage({
                viewport: { width: 420, height: 600 },
                colorScheme: "light",
            });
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
            results[name] = sizes(folder, files);
            await page.close();
        }
        await checkDark(browser, server.origin);
        if (optimize) {
            const offline = await browser.newPage({ offline: true });
            await offline.goto(pathToFileURL(standalone).href);
            const document = offline.getByLabel("Document", { exact: true });
            await document.fill("One two");
            await offline.getByText("1 line · 2 words", { exact: true }).waitFor();
            await offline.close();
        }
        if (pictures) await parity(browser, server.origin, pictures);
        if (canvasSizes) {
            await measureCanvas(browser, results, "web", "cpu");
            await measureCanvas(browser, results, "web,wgpu", "webgpu");
        }
        console.table(results);
    } finally {
        await browser.close();
        server.close();
    }
}
