// Build-time only. Capture the actual WebDom controls, including the live
// region and dialog subtree that don't exist until the user submits a form.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { join } from "node:path";

const runtime = JSON.stringify(join(import.meta.dirname, "runtime.mjs"));

function bundle(dir, code) {
    const input = join(dir, "entry.js");
    writeFileSync(input, code);
    const js = execFileSync("bun", ["build", input, "--target=browser", "--minify"], {
        encoding: "utf8",
    }).trim();
    assert(js.length > 0 && !/<\/script/i.test(js));
    return js;
}

function actions(dir, ...args) {
    const code = execFileSync(process.env.RXUI_CARGO ?? "cargo", [
        "run",
        "--quiet",
        "--locked",
        "--manifest-path",
        join(import.meta.dirname, "Cargo.toml"),
        "--",
        ...args,
    ]);
    writeFileSync(join(dir, "actions.mjs"), code);
    // Key Node's module cache by content when building several forms in one run.
    return "data:text/javascript;base64," + code.toString("base64");
}

async function snapshot(page) {
    const html = await page.evaluate(() => {
        const doc = document.documentElement.cloneNode(true);
        doc.querySelector("script").remove();
        // The capture can contain expanded groups that start out closed.
        if (doc.querySelector("[data-bind]")) doc.querySelector(".rx-root").hidden = true;
        for (const el of doc.querySelectorAll("[data-bind]")) {
            if (el.dataset.rx === "label") el.textContent = "";
            if (el.dataset.rx === "input") el.removeAttribute("value");
        }
        return "<!doctype html>" + doc.outerHTML;
    });
    assert(!html.includes("<script"), "expected a static WebDom snapshot");
    return html;
}

function inline(html, js, templates = "") {
    return html.replace("</body>", () => `${templates}<script type="module">${js}</script></body>`);
}

async function errorTemplate(page) {
    return page.evaluate(() => {
        const template = document.createElement("template");
        template.id = "error";
        for (const input of document.querySelectorAll("[data-rx=input]")) {
            const message = input.nextElementSibling.querySelector('[aria-live="polite"]')?.cloneNode(true);
            if (!message) continue;
            message.textContent = "";
            const line = input.style.getPropertyValue("--rx-line");
            const first = template.content.firstElementChild;
            if (first && (!first.isEqualNode(message) || line !== template.dataset.line))
                throw new Error("expected a shared error presentation");
            template.dataset.line = line;
            template.content.replaceChildren(message);
        }
        if (!template.content.firstElementChild) throw new Error("no visible error to capture");
        return template.outerHTML;
    });
}

export async function buildCounter(page, dir) {
    actions(dir, "--counter");
    return inline(
        await snapshot(page),
        bundle(
            dir,
            `
        import {less, more} from "./actions.mjs";
        import {counter} from ${runtime};
        counter({Less: less, More: more});`,
        ),
    );
}

// One submit button, labelled fields, one shared error style, one success
// dialog echoing a field. The caller supplies synthetic, valid sample data.
export async function buildForm(page, dir, source, sample, echo) {
    const model = await import(actions(dir, "--form", source));
    const rules = new Map();
    for (let i = 0; model["label_" + i]; i++) {
        const label = model["label_" + i]();
        assert(label && !rules.has(label), "missing or repeated field label " + label);
        rules.set(label, i);
    }
    const html = await snapshot(page);
    const labels = await page.locator("[data-rx=input]").evaluateAll(inputs =>
        inputs.map(input => {
            const label = document.getElementById(input.getAttribute("aria-labelledby"));
            if (!label || input.value || input.nextElementSibling?.dataset.rx !== "group")
                throw new Error("expected an empty labelled field with an error slot");
            return label.textContent;
        }),
    );
    assert.equal(new Set(labels).size, labels.length, "ambiguous input labels");
    assert.deepEqual(new Set(labels), new Set(rules.keys()), "unmatched validators");
    assert(labels.includes(echo) && sample[echo], "missing example for dialog");
    const submit = page.getByRole("button");
    await submit.click();
    const error = await errorTemplate(page);

    const bindings = [];
    for (const label of labels) {
        const i = rules.get(label);
        const input = page.getByRole("textbox", { name: label, exact: true });
        const message = model["check_" + i]("");
        assert.equal(await input.getAttribute("aria-description"), message ?? "", label);
        assert.equal(typeof sample[label], "string", "missing sample for " + label);
        assert.equal(model["check_" + i](sample[label]), null, "invalid sample for " + label);
        await input.fill(sample[label]);
        assert.equal(await input.inputValue(), sample[label], "rejected sample for " + label);
        bindings.push(`[rules.accept_${i},rules.check_${i}]`);
    }
    await submit.click();
    const dialog = page.locator("dialog[open]");
    await dialog.waitFor();
    const success = await dialog.evaluate((dialog, value) => {
        const template = document.createElement("template");
        template.id = "success";
        template.content.append(...dialog.cloneNode(true).childNodes);
        const labels = template.content.querySelectorAll("[data-rx=label]");
        const buttons = template.content.querySelectorAll("button");
        if (labels.length !== 1 || buttons.length !== 1 || !buttons[0].hasAttribute("data-default"))
            throw new Error("expected a confirmation with one label and one default button");
        const parts = labels[0].textContent.split(value);
        if (parts.length !== 2) throw new Error("expected a single interpolation in the confirmation");
        labels[0].textContent = "";
        [labels[0].dataset.prefix, labels[0].dataset.suffix] = parts;
        return template.outerHTML;
    }, sample[echo]);
    const js = bundle(
        dir,
        `
        import * as rules from "./actions.mjs";
        import {form} from ${runtime};
        form([${bindings.join(",")}], ${labels.indexOf(echo)});`,
    );
    return inline(html, js, error + success);
}

// Each locator names a node in the rendered layout. The builder resolves it
// once and emits only function references. No selectors or sample data ship.
export async function buildReactive(page, dir, source, { init, bindings, showErrors }) {
    const spec = [["init", init], ...bindings.flatMap(([, props]) => Object.entries(props))];
    actions(dir, "--view", source, JSON.stringify(spec));
    const reference = name => {
        assert(/^[A-Za-z_][A-Za-z_0-9]*$/.test(name), "invalid model export " + name);
        return "model." + name;
    };
    const entries = [];
    for (const [locator, props] of bindings) {
        const kinds = Object.keys(props);
        assert(kinds.length, "empty binding");
        assert.equal(await locator.count(), 1, "expected one node for " + locator);
        await locator.evaluate(
            (el, { id, kinds }) => {
                const type = el.dataset.rx;
                if (el.hasAttribute("data-bind") || !el.closest(".rx-root"))
                    throw new Error("bad binding target");
                if (kinds.includes("when") && (type !== "group" || !el.childElementCount))
                    throw new Error("show each conditional group before capture");
                if (kinds.includes("disabled") && !el.disabled)
                    throw new Error("capture the disabled style");
                for (const kind of kinds) {
                    if (["edit", "error", "submit"].includes(kind) && type !== "input")
                        throw new Error("expected an input");
                    if (kind === "click" && type !== "button") throw new Error("expected a button");
                    if (kind === "text" && !["input", "label", "button"].includes(type))
                        throw new Error("expected text");
                }
                if (kinds.includes("edit") && !kinds.includes("text"))
                    throw new Error("missing input reader");
                if (kinds.includes("checked") || kinds.includes("toggle")) {
                    if (
                        !kinds.includes("checked") ||
                        !kinds.includes("toggle") ||
                        !["checkbox", "switch"].includes(type)
                    )
                        throw new Error("expected a checkbox or switch with a reader and writer");
                }
                if (
                    kinds.includes("error") &&
                    (el.nextElementSibling?.dataset.rx !== "group" ||
                        el.getAttribute("aria-invalid") === "true")
                )
                    throw new Error("capture fields without errors");
                el.dataset.bind = id;
            },
            { id: entries.length, kinds },
        );
        entries.push("{" + kinds.map(k => k + ":" + reference(props[k])).join(",") + "}");
    }

    const html = await snapshot(page);
    let error = "";
    if (bindings.some(([, b]) => b.error)) {
        assert(showErrors, "showErrors must reveal a field error for capture");
        await showErrors();
        error = await errorTemplate(page);
    }
    const runtime = JSON.stringify(join(import.meta.dirname, "reactive.mjs"));
    const js = bundle(
        dir,
        `
        import * as model from "./actions.mjs";
        import {mount} from ${runtime};
        mount(${reference(init)}(), [${entries.join(",")}]);`,
    );
    return inline(html, js, error);
}
