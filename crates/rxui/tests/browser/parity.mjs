// Replay TestUi's inputs in a real browser. No stored golden images or platform-specific baselines.
import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

async function replay(page, [action, target, value]) {
    switch (action) {
        case "click":
            return page.getByRole(target, { name: value, exact: true }).click();
        case "type":
            return page.getByRole("textbox", { name: target, exact: true }).pressSequentially(value);
        case "enter":
            return page.keyboard.press("Enter");
        case "waveform":
            return page.locator("canvas").click();
        case "edit":
            await page.getByRole("textbox", { name: "Document" }).fill(target);
            return page.mouse.click(20, 441);
        default:
            throw new Error("Unknown native step " + action);
    }
}

function snapshot() {
    const visible = el => {
        const rect = el.getBoundingClientRect();
        const clip = el.closest('[data-rx="list"]')?.getBoundingClientRect();
        return (
            rect.width > 0 &&
            rect.height > 0 &&
            rect.top < (clip?.bottom ?? innerHeight) &&
            rect.bottom > (clip?.top ?? 0)
        );
    };
    const texts = Array.from(
        document.querySelectorAll(
            '[data-rx="label"],[data-rx="button"],[data-rx="input"],[data-rx="textarea"]',
        ),
    )
        .filter(visible)
        .map(el => el.value || el.textContent)
        .filter(Boolean);
    const controls = [];
    let focus = null;
    for (const kind of ["button", "input", "textarea", "checkbox", "switch", "range"]) {
        for (const el of document.querySelectorAll(`[data-rx="${kind}"]`)) {
            if (!visible(el)) continue;
            const input = el.box ?? el;
            const label = document.getElementById(input.getAttribute("aria-labelledby"));
            const name =
                label?.textContent ||
                input.getAttribute("aria-label") ||
                input.placeholder ||
                el.textContent;
            const { x, y, width, height } = el.getBoundingClientRect();
            controls.push({
                kind,
                name,
                rect: [x, y, width, height],
                placeholder: input.placeholder ?? "",
                checked: el.box?.checked ?? null,
                number: kind === "range" ? input.valueAsNumber : null,
                invalid: input.getAttribute("aria-invalid") === "true",
                disabled: !!input.disabled,
            });
            if (input === document.activeElement) focus = name;
        }
    }
    const dialog = document.querySelector("dialog[open]");
    // Desktop can focus the dialog itself. HTML focuses its first control.
    if (
        dialog &&
        dialog.contains(document.activeElement) &&
        !document.activeElement.matches("input,textarea")
    )
        focus = "inside dialog";
    return { texts, controls, dialog: !!dialog, focus };
}

// Average RGB differences measure global drift. The worst 40px square catches
// missing controls even when most of the page is empty. Ignore the blinking caret.
async function pixels({ sources, drawings }) {
    const images = await Promise.all(
        sources.map(async src => {
            const image = new Image();
            image.src = src;
            await image.decode();
            return image;
        }),
    );
    const [{ width, height }] = images;
    const canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    const [a, b] = images.map(image => {
        if (image.width !== width || image.height !== height) throw new Error("Different image dimensions");
        ctx.drawImage(image, 0, 0);
        return ctx.getImageData(0, 0, width, height).data;
    });
    const delta = ctx.createImageData(width, height);
    let total = 0,
        worst = 0;
    for (let y = 0; y < height; y += 40)
        for (let x = 0; x < width; x += 40) {
            const rows = Math.min(40, height - y),
                cols = Math.min(40, width - x);
            let tile = 0;
            for (let j = y; j < y + rows; j++)
                for (let i = x; i < x + cols; i++) {
                    const at = (j * width + i) * 4;
                    for (let c = at; c < at + 3; c++) {
                        const error = Math.abs(a[c] - b[c]);
                        tile += error;
                        delta.data[c] = error * 3;
                    }
                    delta.data[at + 3] = 255;
                }
            worst = Math.max(worst, tile / (3 * rows * cols));
            total += tile;
        }
    // A missing stroke can disappear in the average over a whole window.
    let drawing = 0;
    for (const [x, y, w, h] of drawings) {
        let sum = 0,
            count = 0;
        for (let j = Math.max(0, Math.floor(y)); j < Math.min(height, y + h); j++) {
            for (let i = Math.max(0, Math.floor(x)); i < Math.min(width, x + w); i++) {
                const at = (j * width + i) * 4;
                for (let c = at; c < at + 3; c++) sum += Math.abs(a[c] - b[c]);
                count += 3;
            }
        }
        if (count) drawing = Math.max(drawing, sum / count);
    }
    ctx.putImageData(delta, 0, 0);
    return { mean: total / (3 * width * height), worst, drawing, diff: canvas.toDataURL().split(",")[1] };
}

function compare(expected, actual, score) {
    const native = {
        controls: expected.controls,
        texts: expected.texts,
        focus: expected.focus,
        dialog: expected.dialog,
    };
    const rects = controls => controls.map(({ rect }) => rect);
    const states = data => ({ ...data, controls: data.controls.map(({ rect, ...other }) => other) });
    assert.deepEqual(states(actual), states(native));
    const observed = rects(actual.controls);
    for (const [i, rect] of rects(native.controls).entries()) {
        for (const [axis, value] of rect.entries()) {
            assert(
                Math.abs(observed[i][axis] - value) <= 10,
                `${native.controls[i].name} bounds: native ${rect} vs DOM ${observed[i]}`,
            );
        }
    }
    assert(score.mean <= 6 && score.worst <= 65 && score.drawing <= 4, "RGB difference exceeds limits");
}

export async function parity(browser, origin, folder) {
    const scenes = JSON.parse(readFileSync(join(folder, "native.json"), "utf8"));
    const metrics = {};
    const errors = [];
    for (const [example, frames] of Object.entries(scenes)) {
        const dark = example === "dark";
        const page = await browser.newPage({
            viewport: { width: 420, height: 460 },
            colorScheme: dark ? "dark" : "light",
        });
        page.setDefaultTimeout(5000);
        page.on("pageerror", error => errors.push(error));
        try {
            await page.goto(origin + "/" + (dark ? "dom_check" : example) + ".html");
            await page.locator(".rx-root").waitFor();
            for (const frame of frames) {
                const path = suffix => join(folder, frame.name + suffix);
                for (const step of frame.actions) await replay(page, step);
                await page.mouse.move(0, 0);
                await page.evaluate(() => document.fonts.ready);
                const png = await page.screenshot({
                    path: path("-html.png"),
                    caret: "hide",
                    animations: "disabled",
                });
                const actual = await page.evaluate(snapshot);
                writeFileSync(path("-html.json"), JSON.stringify(actual, null, 2));
                const sources = [readFileSync(path("-cpu.png")), png].map(
                    bytes => "data:image/png;base64," + bytes.toString("base64"),
                );
                const { diff, ...score } = await page.evaluate(pixels, {
                    sources,
                    drawings: frame.drawings,
                });
                writeFileSync(path("-diff.png"), Buffer.from(diff, "base64"));
                metrics[frame.name] = {
                    mean: +score.mean.toFixed(2),
                    worst: +score.worst.toFixed(2),
                    drawing: +score.drawing.toFixed(2),
                };
                try {
                    compare(frame, actual, score);
                } catch (error) {
                    errors.push(frame.name + " " + error.message);
                }
            }
        } finally {
            await page.close();
        }
    }
    console.table(metrics);
    if (errors.length) throw new Error(errors.join("\n"));
}
