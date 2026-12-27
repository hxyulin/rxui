// Use the same HTML, bundler and compression as the WebDom size tests.
import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { pathToFileURL } from "node:url";
import { join, resolve } from "node:path";
import { buildCounter, buildForm, buildReactive } from "./snapshot.mjs";
import { compile, serve } from "../../crates/rxui/tests/browser/build.mjs";
import { domPage, optimizeFiles, sizes } from "../../crates/rxui/tests/browser/bundle.mjs";

const root = resolve(import.meta.dirname, "../..");
const { chromium } = createRequire(join(root, "crates/rxui/tests/browser/package.json"))("playwright-core");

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
        input.dispatchEvent(
            new KeyboardEvent("keydown", { key: "Enter", bubbles: true, isComposing: true }),
        );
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
    const { email, confirm, add, undo, clear } = guestControls(page);
    // Reveal the conditional subtree for the snapshot. The offline page
    // always starts from model::start, without the example guest.
    const sample = "sample@example.org";
    await email.fill(sample);
    await confirm.fill(sample);
    await add.click();
    await undo.waitFor();
    const latest = page.getByText("Last added", { exact: false });
    const html = await buildReactive(page, dir, join(root, "crates/rxui/examples/guest_list/model.rs"), {
        init: "start",
        bindings: [
            [email, { text: "email", edit: "edit_email", error: "email_error", submit: "add" }],
            [
                confirm,
                {
                    text: "confirmation",
                    edit: "edit_confirmation",
                    error: "confirmation_error",
                    submit: "add",
                },
            ],
            [add, { click: "add", disabled: "blocked" }],
            [page.getByText("1 guest", { exact: true }), { text: "summary" }],
            [page.locator("[data-rx=group]").filter({ has: undo }), { when: "has_guests" }],
            [latest, { text: "details" }],
            [page.locator("[data-rx=checkbox]"), { checked: "show_all", toggle: "set_show_all" }],
            [undo, { click: "undo" }],
            [clear, { click: "reset" }],
        ],
        showErrors: async () => {
            await email.fill("x");
            await confirm.fill("y");
        },
    });
    assert(!html.includes(sample));
    return html;
}

async function guestList(page, capture) {
    const { email, confirm, add, undo, clear } = guestControls(page);
    const message = el => el.getAttribute("aria-description");
    const ada = "ada@example.org";
    const other = "漢字<b>𠮷</b>@example.org";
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
        input.dispatchEvent(
            new KeyboardEvent("keydown", { key: "Enter", bubbles: true, isComposing: true }),
        );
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
    await all.check();
    assert.equal(await all.isChecked(), true);
    await page.getByText(ada + " " + other, { exact: true }).waitFor();
    await capture("show all guests");
    await all.press("Space");
    assert.equal(await all.isChecked(), false);
    await capture("hide earlier guests");
    await all.check();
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
    await capture("reset checkbox");
}

const examples = {
    guest_list: {
        viewport: { width: 380, height: 448 },
        build: buildGuests,
        exercise: guestList,
    },
    counter: {
        viewport: { width: 320, height: 110 },
        build: buildCounter,
        exercise: counter,
    },
    sign_up: {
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
    const files = new Set();
    page.on("pageerror", e => errors.push(e.message));
    page.on("request", req => {
        const path = new URL(req.url()).pathname;
        files.add(offline ? path.split("/").pop() : path.slice(1));
    });
    if (offline)
        await page.addInitScript(() => {
            globalThis.WebAssembly = undefined;
        });
    await page.goto(url);
    await page.locator("[data-rx=button]").first().waitFor();
    const states = [];
    await exercise(page, async step => {
        const controls = await page.evaluate(() => ({
            focus:
                document.activeElement.tagName === "BUTTON"
                    ? document.activeElement.textContent
                    : document.activeElement.getAttribute("aria-labelledby"),
            fields: Array.from(document.querySelectorAll("input"), input => [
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
            pixels: await page.screenshot(),
        });
    });
    assert.deepEqual(errors, []);
    if (offline) assert.deepEqual([...files], [url.split("/").pop()]);
    else assert(files.has(example + "_bg.wasm"));
    await page.close();
    return { states, files };
}

const optimize = process.argv.includes("--optimize");
const temp = mkdtempSync(join(process.env.RAMTMP || tmpdir(), "flux-js-"));
try {
    const names = Object.keys(examples);
    const folder = compile(names, "dom", "web-small", "rxui-flux-js");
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
        const results = {};
        for (const [name, recipe] of Object.entries(examples)) {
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
            const page = await browser.newPage({ viewport: recipe.viewport });
            page.setDefaultTimeout(5000);
            await page.goto(url);
            await page.locator("[data-rx=button]").first().waitFor();
            const html = await recipe.build(page, temp);
            await page.close();
            const file = prefix + "flux.html";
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
                assert(state.pixels.equals(reference.pixels), where + " pixels");
            }
            results[name + " Flux"] = sizes(folder, files);
            console.log(states.length + " matching states in " + join(folder, file));
        }
        console.table(results);
    } finally {
        host.close();
        await browser.close();
    }
} finally {
    rmSync(temp, { recursive: true, force: true });
}
