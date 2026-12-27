// Shared browser behavior checks. Only WebDom exposes the Wasm edit boundary.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

export async function scratchpad(page, capture = () => {}, incremental) {
    const button = name => page.getByRole("button", { name, exact: true });
    const text = value => page.getByText(value, { exact: true });
    const body = page.getByRole("textbox", { name: "Document" });
    await capture("initial");

    const file = async (name, data) => {
        const chooser = page.waitForEvent("filechooser");
        await button("Open…").click();
        const input = await chooser;
        assert.equal(await input.element().getAttribute("accept"), "text/*,.txt,.md,.rs,.toml");
        await input.setFiles(name ? { name, mimeType: "text/plain", buffer: Buffer.from(data) } : []);
    };
    const downloadIcon = await button("Save copy").evaluate(el => getComputedStyle(el, "::before").maskImage);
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
    await capture("edit");
    // WebKit coalesces even a selection replacement with the preceding typing.
    // Let the browser close its undo group before starting the replacement.
    if (page.context().browser().browserType().name() === "webkit") {
        await body.press("ControlOrMeta+z");
        await body.press("ControlOrMeta+Shift+z");
        assert.equal(await body.inputValue(), "One two\nThree");
    }
    await body.press("Shift+ArrowLeft");
    await body.press("Shift+ArrowLeft");
    await body.press("x");
    assert.equal(await body.inputValue(), "One two\nThrx");
    await body.press("ControlOrMeta+z");
    await capture("undo");
    assert.equal(await body.inputValue(), "One two\nThree");
    await body.press("ControlOrMeta+Shift+z");
    assert.equal(await body.inputValue(), "One two\nThrx");
    await file();
    assert.equal(await body.inputValue(), "One two\nThrx");
    assert.equal(await button("Discard and open").count(), 0);
    await file("雪.txt", "猫 𠮷\r\n三\n");
    await capture("discard dialog");
    await button("Cancel").click();
    assert.equal(await body.inputValue(), "One two\nThrx");
    await file("雪.txt", "\uFEFF猫 𠮷\r\n三\n");
    await button("Discard and open").click();
    await text("雪.txt").waitFor();
    await text("3 lines · 3 words").waitFor();
    await capture("open");
    assert.equal(await body.inputValue(), "猫 𠮷\n三\n");
    await file("invalid.txt", [255, 255]);
    await text("Could not read the file as UTF-8.").waitFor();
    await capture("invalid UTF-8");
    assert.equal(await body.inputValue(), "猫 𠮷\n三\n");
    await body.fill("a\n\nHello 🌏\n");
    const downloaded = page.waitForEvent("download");
    await button("Save copy").click();
    const copy = await downloaded;
    assert.equal(copy.suggestedFilename(), "雪.txt");
    assert.equal(readFileSync(await copy.path(), "utf8"), "a\n\nHello 🌏\n");
    await copy.delete();
    await capture("download");
    if (incremental) await incremental(page, body, button, file);
    await page.setViewportSize({ width: 320, height: 420 });
    assert(await body.evaluate(el => el.clientHeight > 270 && document.documentElement.scrollWidth === 320));

    await capture("resize");
}

export async function tasks(page, capture = () => {}) {
    const button = name => page.getByRole("button", { name, exact: true });
    const text = value => page.getByText(value, { exact: true });
    const focused = locator => locator.evaluate(el => el === document.activeElement);
    await capture("initial");

    const row = await text("Read").elementHandle();
    await button("Done").click();
    await text("0 open").waitFor();
    assert(await row.evaluate(el => el.isConnected));
    await capture("toggle");
    await button("Add…").click();
    assert(await focused(page.getByPlaceholder("Name")));
    await capture("dialog");
    assert.equal((await page.locator("dialog").boundingBox()).height, 96);
    await page.keyboard.type("Buy milk");
    await page.keyboard.press("Enter");
    await text("Buy milk").waitFor();
    await text("1 open").waitFor();
    await capture("add");
    const search = page.getByPlaceholder("Search");
    await search.evaluate(el => {
        el.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
        el.value = "Buy";
        el.dispatchEvent(new InputEvent("input", { bubbles: true, isComposing: true }));
    });
    await text("Read").waitFor();
    await search.evaluate(el => el.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true })));
    await text("Read").waitFor({ state: "detached" });
    await capture("filter");
    await button("Done").click();
    await text("0 open").waitFor();
    await search.fill("");
    await text("Read").waitFor();
    assert.equal(await button("Reopen").count(), 3);

    await capture("restore");
    const list = page.getByRole("list");
    await text("Read").click();
    await page.locator("[aria-current=true]").getByText("Read", { exact: true }).waitFor();
    await capture("select");
    await list.press("ArrowDown");
    assert.match(await page.locator("[aria-current=true]").textContent(), /Buy milk/);
    await capture("next");
    await list.press("ArrowUp");
    assert.match(await page.locator("[aria-current=true]").textContent(), /Read/);
    await capture("previous");
}
