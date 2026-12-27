// Exercise the generic adapter on a second, independent DOM shape.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createRequire } from "node:module";
import { join } from "node:path";
import test from "node:test";
import { capturePlan } from "./snapshot.mjs";

const { chromium } = createRequire(import.meta.resolve("../../crates/rxui/tests/browser/package.json"))(
    "playwright-core",
);

test("a repeated template accepts one flat sample with scoped bindings", async t => {
    const browser = await chromium.launch({ channel: "chromium", args: ["--disable-gpu"] });
    t.after(() => browser.close());
    const page = await browser.newPage({ offline: true });
    const sample = `<div data-record="0">
        <span data-rx="label" data-init="new_list" data-flux="row_text=item">example</span>
    </div>`;
    async function capture(content) {
        await page.setContent(`<main class="rx-root">
            <div data-rx="group" data-init="new_list" data-flux="each=keys">${content}</div>
        </main>`);
        return page.locator("main").evaluate(capturePlan);
    }
    await assert.rejects(capture(""), /exactly one example row/);
    await assert.rejects(capture(sample + sample), /exactly one example row/);
    await assert.rejects(capture(sample.replace("row_text", "text")), /wrong row scope/);
    await assert.rejects(capture(sample.replace("row_text", "row_click")), /unsupported row_click/);
    await assert.rejects(capture(sample.replace("row_text", "row_text=again row_text")), /bad binding/);
    await assert.rejects(capture(sample.replace("<span", '<span id="shared"')), /flat row/);
    await assert.rejects(capture(sample.replace("new_list", "other")), /one model initializer/);
    assert.deepEqual(await capture(sample), {
        init: "new_list",
        plan: [{ each: "keys" }, { row_text: "item" }],
    });

    const js = execFileSync("bun", ["build", join(import.meta.dirname, "reactive.mjs"), "--target=browser"]);
    const mount = () =>
        page.evaluate(
            async url => {
                const { mount } = await import(url);
                mount({ items: ["same", "same"] }, [{ each: s => s.items }, { row_text: (_, k) => k }]);
            },
            "data:text/javascript;base64," + js.toString("base64"),
        );
    await assert.rejects(mount(), /duplicate row key/);
});
