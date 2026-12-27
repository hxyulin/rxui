// Use the same HTML, bundler and compression as the WebDom size tests.
import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { scratchpad, tasks } from "../../crates/rxui/tests/browser/apps.mjs";
import { controls, launch } from "./build-app.mjs";
import { tmpdir } from "node:os";
import { pathToFileURL } from "node:url";
import { join, resolve } from "node:path";
import { buildApp, buildCounter, buildForm, buildReactive } from "./snapshot.mjs";
import { compile, serve } from "../../crates/rxui/tests/browser/build.mjs";
import { domPage, optimizeFiles, sizes } from "../../crates/rxui/tests/browser/bundle.mjs";

const root = resolve(import.meta.dirname, "../..");

// Canvas is an application surface, so test the rendered pixels directly.
async function drawing(browser, theme, dir) {
    const file = join(dir, "drawing.html");
    const source = join(import.meta.dirname, "drawing.rs");
    writeFileSync(file, buildApp(theme, dir, source, "Chart", "default"));
    const page = await browser.newPage({
        offline: true,
        deviceScaleFactor: 2,
        viewport: { width: 480, height: 360 },
    });
    page.setDefaultTimeout(5000);
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    await page.addInitScript(() => {
        globalThis.WebAssembly = undefined;
    });
    await page.goto(pathToFileURL(file).href);
    await page.getByText("Mounted", { exact: true }).waitFor();
    const surface = page.getByRole("img", { name: "Traffic" }).locator("canvas");
    async function check(width, center) {
        await page.waitForFunction(w => {
            const el = document.querySelector("canvas");
            return el?.width === w && el.height === 2 * el.clientHeight;
        }, 2 * width);
        const result = await surface.evaluate(el => {
            const ctx = el.getContext("2d");
            const at = (x, y) => [...ctx.getImageData(x, y, 1, 1).data];
            return [at(2, 2), at(8, 24), at(10, 80), at(el.width / 2, el.height / 2)];
        });
        assert.deepEqual(result, [[34, 68, 102, 255], [0, 255, 0, 255], [0, 0, 255, 255], center]);
    }
    await check(480, [255, 255, 0, 255]);
    await page.getByText("Change").click();
    await page.locator('input[aria-label="Caption"]:focus').waitFor();
    await page.getByText("Blur").click();
    assert(await page.evaluate(() => document.activeElement === document.body));
    await check(480, [255, 0, 0, 255]);
    await page.setViewportSize({ width: 332, height: 460 });
    await check(332, [255, 0, 0, 255]);
    await page.getByText("Hide").click();
    await page.getByText("Gone", { exact: true }).waitFor();
    assert.equal(await page.locator("canvas").count(), 0);
    assert.deepEqual(errors, []);
    await page.close();
    console.log("Canvas pixels, resize, focus and lifecycle passed");
}

async function meter(browser, theme, dir) {
    const file = join(dir, "meter.html");
    const components = join(import.meta.dirname, "meter.mjs");
    writeFileSync(
        file,
        buildApp(theme, dir, join(import.meta.dirname, "meter.rs"), "Meter", "default", { components }),
    );
    const page = await browser.newPage({ offline: true });
    page.setDefaultTimeout(5000);
    await page.addInitScript(() => {
        globalThis.WebAssembly = undefined;
    });
    await page.goto(pathToFileURL(file).href);
    await page.getByRole("button", { name: "Advance" }).click();
    await page.getByText("5%", { exact: true }).waitFor();
    assert.equal(await page.getByRole("progressbar", { name: "Progress" }).evaluate(el => el.value), 5);
    await page.close();
    console.log("Native component command and status passed");
}

async function counter(page, capture) {
    const less = page.getByRole("button", { name: "Less" });
    const more = page.getByRole("button", { name: "More" });
    const label = page.locator("[data-rx=label]");
    const captureCount = async value => {
        assert.equal(await label.textContent(), String(value));
        await capture();
    };
    await captureCount(0);
    await less.hover();
    await captureCount(0);
    await less.click();
    await captureCount(-1);
    await page.keyboard.press("Tab");
    await captureCount(-1);
    await page.keyboard.press("Space");
    await captureCount(0);
    await page.keyboard.press("Enter");
    await captureCount(1);
    for (let i = 0; i < 9; ++i) await more.click();
    await captureCount(10);
    await page.setViewportSize({ width: 240, height: 80 });
    await captureCount(10);
}

async function signUp(page, capture) {
    const field = name => page.getByRole("textbox", { name });
    const name = field("Name"),
        email = field("Email"),
        age = field("Age");
    const submit = page.getByRole("button", { name: "Sign up" });
    const dialog = page.getByRole("dialog");
    const message = input => input.getAttribute("aria-description");
    await capture("initial");
    await name.fill("   ");
    await email.fill("unfinished");
    await age.fill("17");
    assert.equal(await message(age), "");
    await capture("before submit");
    await submit.click();
    assert.equal(await message(age), "You have to be 18 or older");
    await capture("errors");
    await name.fill("\u0085");
    assert.equal(await message(name), "Enter your name");
    await name.fill("\ufeff");
    assert.equal(await message(name), "");
    await capture("Rust whitespace");
    const person = "Ada <b>𠮷 & 科</b>";
    await name.fill(person);
    await email.fill("bad address");
    assert.equal(await email.inputValue(), "unfinished");
    await capture("rejected paste");
    await email.fill("a@b.c");
    await age.fill("4294967296");
    assert.equal(await message(age), "Enter your age");
    await capture("overflow");
    await age.fill("121");
    await capture("over maximum");
    await age.fill("120");
    await capture("upper bound");
    await age.evaluate(input => input.setSelectionRange(1, 2));
    await age.press("x");
    assert.equal(await age.inputValue(), "120");
    await capture("rejected selection replacement");
    await age.fill("");
    await capture("missing age");

    // Composition text is provisional. Enter during IME conversion cannot submit.
    await age.evaluate(input => {
        input.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
        input.value = "中";
        input.dispatchEvent(new InputEvent("input", { bubbles: true, isComposing: true }));
        input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, isComposing: true }));
    });
    assert.equal(await age.inputValue(), "中");
    await capture("composing");
    await age.dispatchEvent("compositionend", { bubbles: true });
    assert.equal(await age.inputValue(), "");
    await age.fill("18");
    await age.dispatchEvent("keydown", { key: "Enter", keyCode: 229, bubbles: true });
    assert.equal(await dialog.count(), 0);
    await capture("lower bound");
    await age.press("Enter");
    await dialog.waitFor();
    assert.equal(await dialog.locator("[data-rx=label]").textContent(), "Welcome, " + person + "!");
    assert.equal(await dialog.locator("b").count(), 0);
    await capture("welcome");
    await page.keyboard.press("Escape");
    assert(await age.evaluate(el => document.activeElement === el));
    await capture("Escape");
    await name.fill("Grace");
    await submit.click();
    await dialog.getByText("Welcome, Grace!", { exact: true }).waitFor();
    await capture("resubmit");
    await dialog.getByRole("button", { name: "Close" }).click();
    assert.equal(await dialog.count(), 0);
    await page.setViewportSize({ width: 420, height: 460 });
    await capture("close and resize");
    await email.press("Enter");
    await dialog.waitFor();
    await page.keyboard.press("Enter");
    assert.equal(await dialog.count(), 0);
    await capture("default button");
}

function guestControls(page) {
    const byName = (role, name) => page.getByRole(role, { name, exact: true });
    return {
        email: byName("textbox", "Email"),
        confirm: byName("textbox", "Confirm email"),
        add: byName("button", "Add guest"),
        undo: byName("button", "Undo"),
        clear: byName("button", "Clear list"),
    };
}

async function buildGuests(page, dir) {
    const { email, confirm } = guestControls(page);
    const source = join(root, "crates/rxui/examples/guest_list/model.rs");
    const html = await buildReactive(page, dir, source, async () => {
        await email.fill("x");
        await confirm.fill("y");
    });
    assert(!html.includes("sample@example.org"));
    assert(!html.includes("data-flux="));
    return html;
}

async function guestList(page, capture) {
    const { email, confirm, add, undo, clear } = guestControls(page);
    const message = el => el.getAttribute("aria-description");
    const ada = "ada@example.org";
    const other = '漢字<b>𠮷</b>"&@example.org';
    const action = (label, key) => page.getByRole("button", { name: label + " " + key, exact: true });
    const rows = page.locator("[data-record]");
    const roster = async (...keys) => {
        assert.deepEqual(await rows.locator("[data-rx=label]").allTextContents(), keys);
        for (const key of keys) {
            assert.equal(await action("Edit", key).count(), 1);
            assert.equal(await action("Remove", key).count(), 1);
        }
        assert.equal(await rows.locator("b").count(), 0);
    };
    const count = async n => {
        await page.getByText(n + " guest" + (n === 1 ? "" : "s"), { exact: true }).waitFor();
        assert.equal(await undo.count(), n ? 1 : 0);
    };
    await count(0);
    assert(await add.isDisabled());
    await capture("initial");
    await confirm.fill(ada);
    assert.equal(await message(confirm), "The addresses differ");
    await confirm.press("Enter");
    await count(0);
    await capture("blocked keyboard submission");
    await email.fill("ada");
    assert.equal(await message(email), "Enter an address such as ada@example.org");
    await capture("both errors");
    await email.fill("ada\u0085@example.org");
    assert.equal(await message(email), "Remove spaces and control characters");
    await capture("Unicode whitespace");
    await email.fill(ada);
    assert.equal(await message(confirm), "");
    assert(await add.isEnabled());
    await capture("edit the other field");
    await confirm.evaluate(input => {
        input.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
        input.value = "未";
        input.dispatchEvent(new InputEvent("input", { bubbles: true, isComposing: true }));
        input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, isComposing: true }));
    });
    assert(await add.isEnabled());
    await count(0);
    await capture("provisional input");
    await confirm.dispatchEvent("compositionend", { bubbles: true });
    assert(await add.isDisabled());
    await capture("commit composition");
    await confirm.fill(ada);
    await email.focus();
    await email.evaluate(el => el.setSelectionRange(0, 3));
    await page.keyboard.type("bob");
    assert(await add.isDisabled());
    await capture("invalidate a match");
    await email.fill(ada);
    await confirm.press("Enter");
    await count(1);
    assert.equal(await email.inputValue(), "");
    assert.equal(await confirm.inputValue(), "");
    await capture("show conditional controls");
    await email.fill(ada);
    await confirm.fill(ada);
    assert.equal(await message(email), "Already on the guest list");
    assert(await add.isDisabled());
    await capture("duplicate");
    await email.fill(other);
    await confirm.fill(other);
    await add.click();
    await count(2);
    await page.getByText("Last added · " + other, { exact: true }).waitFor();
    assert.equal(await page.locator("b").count(), 0);
    await capture("second guest");
    const all = page.getByRole("checkbox", { name: "Show all" });
    const retained = await action("Remove", other).elementHandle();
    await all.check();
    assert.equal(await all.isChecked(), true);
    await roster(ada, other);
    assert(await retained.evaluate(el => el.isConnected));
    await capture("show all guests");
    await all.press("Space");
    assert.equal(await all.isChecked(), false);
    assert.equal(await rows.count(), 1);
    assert(await retained.evaluate(el => el.isConnected));
    await capture("hide earlier guests");
    await all.check();
    const third = "third@example.org";
    await email.fill(third);
    await confirm.fill(third);
    await confirm.press("Enter");
    await count(3);
    await roster(ada, other, third);
    assert(await retained.evaluate(el => el.isConnected));
    assert(await confirm.evaluate(el => el === document.activeElement));
    await capture("insert with focused input");
    await email.fill(ada);
    await confirm.fill(ada);
    assert.equal(await message(email), "Already on the guest list");
    await capture("draft matches an earlier guest");
    await retained.focus();
    // Remove a sibling without transferring focus to its button.
    await action("Remove", ada).evaluate(button => button.click());
    await count(2);
    await roster(other, third);
    assert(await retained.evaluate(el => el === document.activeElement));
    assert.equal(await message(email), "");
    assert(await add.isEnabled());
    await capture("remove before focused row");
    await action("Edit", third).press("Enter");
    await count(1);
    await roster(other);
    assert.equal(await email.inputValue(), third);
    assert.equal(await confirm.inputValue(), "");
    await capture("edit row");
    await email.fill(ada);
    await confirm.fill(ada);
    await add.click();
    await roster(other, ada);
    await retained.press("Space");
    await count(1);
    await roster(ada);
    assert.equal(await retained.evaluate(el => el.isConnected), false);
    await capture("keyboard removal by key");
    await email.fill(other);
    await confirm.fill(other);
    await add.click();
    await roster(ada, other);
    const replacement = await action("Remove", other).elementHandle();
    assert(await replacement.evaluate((el, old) => el !== old, retained));
    await capture("reinsert removed key");
    await undo.click();
    assert.equal(await email.inputValue(), other);
    await count(1);
    await capture("undo");
    await undo.click();
    assert.equal(await email.inputValue(), ada);
    await count(0);
    await capture("hide conditional controls");
    await confirm.fill(ada);
    await add.click();
    await count(1);
    assert(await all.isChecked());
    await capture("restore controls");
    const oldRow = await action("Edit", ada).elementHandle();
    await email.fill("draft");
    await clear.click();
    await count(0);
    assert.equal(await email.inputValue(), "");
    assert.equal(await message(email), "");
    await page.setViewportSize({ width: 320, height: 460 });
    await capture("replace model");
    await email.fill(ada);
    await confirm.fill(ada);
    await add.click();
    assert.equal(await all.isChecked(), false);
    assert.equal(await oldRow.evaluate(el => el.isConnected), false);
    await capture("reset checkbox");
    await action("Remove", ada).click();
    await count(0);
    assert.equal(await rows.count(), 0);
    await capture("remove last row");
}

async function board(page, capture) {
    const draft = page.getByRole("textbox", { name: "Task" });
    const button = name => page.getByRole("button", { name: new RegExp("^" + name + "( |$)") });
    const click = (name, index = 0) => button(name).nth(index).click();
    const labels = page.locator("[data-rx=label]");
    const check = async (step, ...titles) => {
        assert.deepEqual(await labels.allTextContents(), ["Tasks", ...titles], step);
        await capture(step);
    };
    const title = "查 <i>& 🙂";
    await check("empty", "Personal", "No tasks", "Work", "No tasks");
    await draft.fill("   ");
    await draft.press("Enter");
    assert.equal(await button("Clear all").count(), 0);
    await draft.fill("  " + title + " ");
    await draft.press("Enter");
    assert.equal(await draft.inputValue(), "");
    await check("insert", "Personal", title, "Work", "No tasks");
    await draft.fill("Read");
    await click("Add task");
    await click("Finish", 1);
    assert.equal(await button("Reopen").count(), 1);
    await check("toggle second", "Personal", title, "Read", "Work", "No tasks");
    await click("Move", 1);
    await check("move", "Personal", title, "Work", "Read");
    const work = await page.getByText("Work", { exact: true }).elementHandle();
    const nested = await button("Reopen").elementHandle();
    const isSame = (locator, el) => locator.evaluate((current, saved) => current === saved, el);
    await click("Swap projects");
    await check("reorder", "Work", "Read", "Personal", title);
    assert(await isSame(page.getByText("Work", { exact: true }), work));
    assert(await isSame(button("Reopen"), nested));
    await click("Reopen");
    const stale = await button("Remove").nth(1).elementHandle();
    await click("Move", 1);
    await stale.evaluate(el => el.click());
    await check("merge", "Work", "Read", title, "Personal", "No tasks");
    const survivor = await button("Finish").nth(1).elementHandle();
    await click("Remove");
    assert(await isSame(button("Finish"), survivor));
    await click("Finish");
    await check("shift", "Work", title, "Personal", "No tasks");
    await click("Clear all");
    await check("clear", "Work", "No tasks", "Personal", "No tasks");
    await draft.fill("Again");
    await draft.press("Enter");
    await click("Move");
    await check("reinsert", "Work", "No tasks", "Personal", "Again");
    await page.setViewportSize({ width: 400, height: 520 });
    await check("resize", "Work", "No tasks", "Personal", "Again");
}

const examples = {
    tasks: { viewport: { width: 480, height: 600 }, view: ["Tasks", "new"], exercise: tasks },
    scratchpad: { viewport: { width: 720, height: 540 }, view: ["Scratchpad", "new"], exercise: scratchpad },
    board: {
        viewport: { width: 520, height: 600 },
        view: ["Board", "new"],
        exercise: board,
    },
    guest_list: {
        view: ["GuestList", "new"],
        viewport: { width: 380, height: 448 },
        capture: "?capture",
        build: buildGuests,
        exercise: guestList,
    },
    counter: {
        viewport: { width: 320, height: 110 },
        build: buildCounter,
        view: ["Counter", "default"],
        exercise: counter,
    },
    sign_up: {
        view: ["SignUp", "new"],
        viewport: { width: 360, height: 420 },
        build: (page, dir) =>
            buildForm(
                page,
                dir,
                join(root, "crates/rxui/examples/sign_up.rs"),
                { Name: "RXUI_SAMPLE_NAME", Email: "demo@example.org", Age: "36" },
                "Name",
            ),
        exercise: signUp,
    },
};

async function exercise(browser, url, example, offline) {
    const { viewport, exercise } = examples[example];
    const page = await browser.newPage({ viewport, offline });
    page.setDefaultTimeout(5000);
    const errors = [];
    // Firefox may omit the main file: navigation from its request events.
    const files = new Set(offline ? [url.split("/").pop()] : []);
    page.on("pageerror", e => {
        console.error(e.message);
        errors.push(e.message);
    });
    page.on("request", req => {
        const path = new URL(req.url()).pathname;
        files.add(offline ? path.split("/").pop() : path.slice(1));
    });
    if (offline)
        await page.addInitScript(() => {
            globalThis.WebAssembly = undefined;
        });
    await page.goto(url);
    if (offline) assert.equal(page.url(), url);
    await page.locator("[data-rx=button]").first().waitFor();
    await page.evaluate(() => document.fonts.ready);
    const states = [];
    await exercise(page, async step => {
        // Validation, dialogs and row edits can move controls under the pointer.
        // Counter exercises hover explicitly.
        if (example !== "counter") await page.mouse.move(1, 1);
        // Removing a focused row changes focus and layout together. Let the browser
        // paint the new layout before comparing pixels, including hover styles.
        await page.evaluate(
            () => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done()))),
        );
        const controls = await page.evaluate(() => ({
            focus:
                document.activeElement.tagName === "BUTTON"
                    ? (document.activeElement.getAttribute("aria-label") ??
                      document.activeElement.textContent)
                    : document.activeElement.getAttribute("aria-labelledby"),
            fields: Array.from(document.querySelectorAll("input,textarea"), input => [
                input.value,
                input.checked,
                input.selectionStart,
                input.selectionEnd,
                input.getAttribute("aria-invalid"),
                input.getAttribute("aria-description"),
            ]),
        }));
        states.push({
            step,
            controls,
            tree: await page.locator("main").ariaSnapshot(),
            pixels: await page.screenshot({ animations: "disabled" }),
        });
    });
    assert.deepEqual(errors, []);
    if (offline) assert.deepEqual([...files], [url.split("/").pop()]);
    else assert(files.has(example + "_bg.wasm"));
    await page.close();
    return { states, files };
}

const engine = process.env.RXUI_BROWSER ?? "chromium";
const optimize = process.argv.includes("--optimize");
for (const name of process.argv.slice(2))
    if (name !== "--optimize" && !Object.hasOwn(examples, name))
        throw new Error(`unknown example or flag ${name}`);
const temp = mkdtempSync(join(process.env.RAMTMP || tmpdir(), "flux-js-"));
try {
    const requested = process.argv.slice(2).filter(a => !a.startsWith("--"));
    const names = requested.length ? requested : Object.keys(examples);
    const folder = compile([...names, "flux_controls"], "dom", "web-small", "rxui-flux-js");
    // Incremental rasterization can round the same border differently when
    // the two renderers invalidate different rectangles. Compare whole tiles.
    const browser = await launch(engine, ["--disable-partial-raster"]);
    const host = await serve(folder);
    try {
        const results = {};
        // Ship the same styles as the CLI regardless of which engine exercises the page.
        const sampler = engine === "chromium" ? browser : await launch();
        let theme;
        try {
            theme = await controls(sampler, folder, host.origin);
        } finally {
            if (sampler !== browser) await sampler.close();
        }
        for (const name of names) {
            const recipe = examples[name];
            const prefix = name === "counter" ? "" : name + "-";
            const script = optimize ? optimizeFiles(folder, name) : name + ".js";
            const wasm = prefix + "wasm.html";
            writeFileSync(
                join(folder, wasm),
                domPage(name, `import init from "./${script}";\nawait init();\n`),
            );
            const url = host.origin + "/" + wasm;
            const baseline = await exercise(browser, url, name, false);
            results[name + " WebDom"] = sizes(folder, baseline.files);
            const variants = [];
            if (recipe.view) {
                const source = join(root, "crates/rxui/examples", name + ".rs");
                variants.push(["View", prefix + "view.html", buildApp(theme, temp, source, ...recipe.view)]);
            }
            if (recipe.build && engine === "chromium") {
                const page = await browser.newPage({ viewport: recipe.viewport });
                page.setDefaultTimeout(5000);
                await page.goto(url + (recipe.capture ?? ""));
                await page.locator("[data-rx=button]").first().waitFor();
                variants.push(["Flux", prefix + "flux.html", await recipe.build(page, temp)]);
                await page.close();
            }
            for (const [kind, file, html] of variants) {
                writeFileSync(join(folder, file), html);
                const { states, files } = await exercise(
                    browser,
                    pathToFileURL(join(folder, file)).href,
                    name,
                    true,
                );
                assert.equal(states.length, baseline.states.length);
                for (const [i, state] of states.entries()) {
                    const reference = baseline.states[i];
                    const where = file + " at " + (state.step ?? i);
                    assert.deepEqual(state.controls, reference.controls, where + " controls");
                    assert.equal(state.tree, reference.tree, where + " accessibility");
                    if (!state.pixels.equals(reference.pixels) && process.env.RXUI_DIFF) {
                        writeFileSync(join(process.env.RXUI_DIFF, file + ".expected.png"), reference.pixels);
                        writeFileSync(join(process.env.RXUI_DIFF, file + ".actual.png"), state.pixels);
                    }
                    assert(state.pixels.equals(reference.pixels), where + " pixels");
                }
                results[name + " " + kind] = sizes(folder, files);
                console.log(engine + " " + states.length + " matching states in " + join(folder, file));
            }
        }
        if (!requested.length) {
            await drawing(browser, theme, temp);
            await meter(browser, theme, temp);
        }
        console.table(results);
    } finally {
        host.close();
        await browser.close();
    }
} finally {
    rmSync(temp, { recursive: true, force: true });
}
