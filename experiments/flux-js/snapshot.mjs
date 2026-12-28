// Build-time only. Capture the actual WebDom controls, including the live
// region and dialog subtree that don't exist until the user submits a form.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { closeSync, openSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

import { emitCargoModule } from "./cargo-module.mjs";
import { cargoImports, modulePlan } from "./partition.mjs";
import { inlineModule } from "../../crates/rxui/web/standalone.mjs";

const runtime = JSON.stringify(join(import.meta.dirname, "runtime.mjs"));

function bundle(dir, code, flags = {}) {
    const input = join(dir, "entry.js");
    writeFileSync(input, code);
    const output = join(dir, "bundle.js");
    execFileSync("bun", [
        "build",
        input,
        "--target=browser",
        "--minify",
        "--outfile",
        output,
        ...Object.entries(flags).flatMap(([key, enabled]) => ["--define", `RX_${key}=${enabled}`]),
    ]);
    const js = readFileSync(output, "utf8").trim();
    assert(js.length > 0 && !/<\/script/i.test(js));
    return js;
}

function emit(file, args) {
    const fd = openSync(file, "w");
    try {
        execFileSync(
            process.env.RXUI_CARGO ?? "cargo",
            [
                "run",
                "--release",
                "--quiet",
                "--locked",
                "--manifest-path",
                join(import.meta.dirname, "Cargo.toml"),
                "--",
                ...args,
            ],
            { stdio: ["ignore", fd, "inherit"] },
        );
    } finally {
        closeSync(fd);
    }
}

export function compileNativeModule(source, output, manifest, args, sidecars) {
    emit(output, [...cargoImports(manifest, args, sidecars), "--native", resolve(source)]);
}

export function compileModule(source, output, manifest, args, sidecars) {
    const plan = modulePlan(source, manifest, args, sidecars);
    if (plan.metadata) {
        emitCargoModule(source, output, plan.metadata);
        return "cargo";
    }
    emit(output, [...plan.args, "--module", resolve(source)]);
    return "linked";
}

function actions(dir, ...args) {
    const file = join(dir, "actions.mjs");
    emit(file, args);
    const code = readFileSync(file);
    if (["--app", "--app-root", "--view"].includes(args[0])) {
        const header = code.toString("utf8", 0, code.indexOf(10));
        assert(header.startsWith("// rxui "), "missing Flux feature list");
        return new Set(JSON.parse(header.slice(8)));
    }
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

// WebDom resolved ElementRefs on the capture mount. Validate the actual
// controls before replacing the Rust names with small numeric binding IDs.
export function capturePlan(root) {
    const controls = [...root.querySelectorAll("[data-flux]")];
    const init = controls[0]?.dataset.init;
    if (!init || controls.some(el => el.dataset.init !== init))
        throw new Error("expected one model initializer");
    if (root.querySelector("[data-bind]")) throw new Error("duplicate binding target");

    const valid = {
        when: ["group"],
        each: ["group"],
        text: ["label", "input", "button"],
        edit: ["input"],
        submit: ["input"],
        error: ["input"],
        disabled: ["input", "button"],
        checked: ["checkbox", "switch"],
        toggle: ["checkbox", "switch"],
        click: ["button"],
        row_click: ["button"],
        row_text: ["label"],
        row_label: ["button"],
    };
    const plan = controls.map((el, id) => {
        const props = {};
        const type = el.dataset.rx;
        const row = el.closest("[data-record]");
        for (const pair of el.dataset.flux.trim().split(/\s+/)) {
            const [kind, name, extra] = pair.split("=");
            if (!name || extra !== undefined || kind in props) throw new Error("bad binding " + pair);
            if (kind.startsWith("row_") !== !!row) throw new Error("wrong row scope for " + kind);
            if (!valid[kind]?.includes(type)) throw new Error("unsupported " + kind + " on " + type);
            props[kind] = name;
        }
        if (props.when && (!el.childElementCount || props.each))
            throw new Error("show each conditional group before capture");
        if (props.each) {
            const sample = el.firstElementChild;
            if (el.childElementCount !== 1 || !sample.hasAttribute("data-record"))
                throw new Error("capture exactly one example row");
            if (
                sample.id ||
                sample.querySelector(
                    "[id], [aria-labelledby], [aria-describedby], [data-record], input, [data-rx=group]",
                )
            )
                throw new Error("expected a flat row with labels and buttons");
        }
        if (props.disabled && !el.disabled) throw new Error("capture the disabled style");
        if (type === "input" && !(props.text && props.edit))
            throw new Error("expected an input reader and writer");
        if (!!props.checked !== !!props.toggle) throw new Error("missing checkbox reader or writer");
        if (
            props.error &&
            (el.nextElementSibling?.dataset.rx !== "group" || el.getAttribute("aria-invalid") === "true")
        )
            throw new Error("capture fields without errors");
        if (type === "button" && !(props.click || props.row_click)) throw new Error("missing button action");
        el.dataset.bind = id;
        return props;
    });

    for (const row of root.querySelectorAll("[data-record]")) {
        if (!plan[row.parentElement.dataset.bind]?.each || !row.querySelector("[data-bind]"))
            throw new Error("missing repeated row binding");
    }
    const interactive = [
        "[data-click]",
        "[data-rx=input]",
        "[data-rx=button]",
        "[data-rx=checkbox]",
        "[data-rx=switch]",
        "[data-rx=range]",
        "[data-rx=textarea]",
        "[data-rx=list]",
    ];
    for (const el of root.querySelectorAll(interactive.join(","))) {
        if (!el.hasAttribute("data-bind")) throw new Error("unbound control " + el.dataset.rx);
    }
    for (const el of controls) {
        const props = plan[el.dataset.bind];
        if (props.row_label) el.removeAttribute("aria-label");
        if (props.text && el.dataset.rx === "button") el.textContent = "";
        delete el.dataset.flux;
        delete el.dataset.init;
    }
    return { init, plan };
}

export async function buildReactive(page, dir, source, showErrors) {
    const { init, plan } = await page.locator(".rx-root").evaluate(capturePlan);
    const spec = [["init", init], ...plan.flatMap(Object.entries)];
    const features = actions(dir, "--view", source, JSON.stringify(spec));
    const reference = name => {
        assert(/^[A-Za-z_][A-Za-z_0-9]*$/.test(name), "invalid model export " + name);
        return "model." + name;
    };
    const entries = plan.map(
        props =>
            "{" +
            Object.entries(props)
                .map(([kind, name]) => kind + ":" + reference(name))
                .join(",") +
            "}",
    );
    const html = await snapshot(page);
    let error = "";
    if (plan.some(b => b.error)) {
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
        { MAPS: features.has("rx_maps") },
    );
    return inline(html, js, error);
}

// Only capture the theme and control defaults. No application or sample rows
// need to run in Chromium to compile a new view.
export async function palette(page) {
    await page.locator("[aria-live=polite]").first().waitFor({ state: "attached" });
    const error = await errorTemplate(page);
    const styles = await page.evaluate(() => {
        const root = document.querySelector(".rx-root");
        const entries = {};
        for (const el of root.querySelectorAll("[data-rx]")) {
            let key = el.dataset.rx;
            if (["button", "label"].includes(key)) key = el.textContent || el.getAttribute("aria-label");
            // Keep only the theme token, so the same color works for ink and paper.
            if (["background", "surface", "accent", "danger-text", "focus", "muted"].includes(key)) {
                const palette = (entries.palette ??= {});
                palette[key === "danger-text" ? "danger" : key] = ["background", "surface"].includes(key)
                    ? el.style.getPropertyValue("--rx-bg")
                    : el.style.color;
                continue;
            }
            if (key === "icon-button" || key === "icon-primary") {
                const style = el.style;
                style.removeProperty("--leading");
                entries[key] = [style.cssText, null];
                continue;
            }
            if (key === "column" && el.style.getPropertyValue("--rx-shadow")) key = "raised";
            if (key === "error" || !key) continue;
            if (el.hasAttribute("data-leading"))
                entries[key] = [
                    el.style.getPropertyValue("--leading"),
                    el.style.getPropertyValue("--rx-size"),
                ];
            else entries[key] ??= [el.style.cssText, el.getAttribute("aria-level")];
        }
        root.replaceChildren();
        return entries;
    });
    return { styles, error, html: await snapshot(page) };
}

export function buildApp(theme, dir, source, type, constructor, { components, wasm } = {}) {
    if (wasm && !components) throw new Error("An embedded engine needs a host module.");
    const { html, js } = compileApp(theme, dir, source, type, constructor, components, !wasm);
    return inline(html, wasm ? inlineModule(Buffer.from(js), wasm) : js);
}

// An optional component module exports one mount function per name plus a
// default initializer. The caller can pass Wasm bytes to the initializer.
export function compileApp(
    { styles, html, error },
    dir,
    source,
    type,
    constructor,
    components,
    autoStart = false,
) {
    const features =
        typeof source === "string"
            ? actions(dir, "--app", source, type, constructor)
            : actions(dir, "--app-root", source.root, type, constructor);
    const has = name => features.has(name);
    const flags = {
        MAPS: has("rx_maps"),
        ATTACH: has("attach"),
        REFS: has("reference") || has("blur") || has("focus") || has("reveal"),
        CANVAS: has("canvas"),
        HOOK: has("on_mount") || has("on_unmount"),
        ICONS: has("icon_button"),
        WEIGHT: has("font_weight"),
        PADDING_Y: has("padding_y"),
        BACKGROUND: has("background"),
        ROWS: has("each_by") || has("list"),
        LIST: has("list"),
        INPUT: has("text_input") || has("text_area"),
        FILES: has("pick_text_file") || has("pick_text_source") || has("rx_download"),
        CHECK: has("checkbox"),
        DISABLE: has("disabled"),
        FIELD: has("field"),
        DIALOG: has("dialog"),
        ICON: has("leading_icon"),
        COLOR: has("color"),
        MONO: has("monospace"),
    };
    const requires = {
        stack: "stack",
        spacer: "spacer",
        scroll: has("list") ? "list" : "scroll",
        input: "text_input",
        textarea: has("document") ? "document" : "text_area",
        "icon-button": "icon_button",
        "icon-primary": "icon_button",
        "file-text": "leading_icon",
        search: "leading_icon",
        x: "leading_icon",
        "chevron-down": "leading_icon",
        "chevron-up": "leading_icon",
        palette: has("color") ? "color" : "background",
        quiet: "quiet",
        field: "field",
        checkbox: "checkbox",
        dialog: "dialog",
        primary: "primary",
        danger: "danger",
        raised: "raised",
        folder: "leading_icon",
        download: "leading_icon",
        caption: "text_role",
        subheading: "text_role",
        heading: "text_role",
        title: "text_role",
    };
    const used = Object.fromEntries(
        Object.entries(styles).filter(([key]) => !requires[key] || has(requires[key])),
    );
    if (flags.ATTACH && !components)
        throw new Error("ui.attach needs a component module. Pass --host MODULE.mjs.");
    const host = JSON.stringify(join(import.meta.dirname, "app.mjs"));
    const mount = `mountApp(rx_create,null,${JSON.stringify(used)}${components ? ",components" : ""});`;
    let start = mount;
    if (components) {
        const imports = `import * as components from ${JSON.stringify(components)};`;
        start = autoStart
            ? imports + mount
            : `${imports}
            export default async function start(options) {
                await components.default(options);
                return ${mount}
            }`;
    }
    const js = bundle(
        dir,
        `
        import { mountApp } from ${host};
        import { rx_create } from "./actions.mjs";
        ${start}
    `,
        flags,
    );
    html = html.replace("RXUI · flux_controls", "RXUI · " + type);
    if (flags.FIELD) html = html.replace("</body>", () => error + "</body>");
    return { html, js };
}
