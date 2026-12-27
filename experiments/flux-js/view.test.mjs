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

test("keyed parts rebind replacements and dispose nested readers", async t => {
    const browser = await chromium.launch({ channel: "chromium", args: ["--disable-gpu"] });
    t.after(() => browser.close());
    const page = await browser.newPage({ offline: true });
    await page.setContent('<main class="rx-root"></main>');
    const js = execFileSync("bun", ["build", join(import.meta.dirname, "app.mjs"), "--target=browser"]);
    const result = await page.evaluate(
        async url => {
            const { mountApp } = await import(url);
            const original = { id: 1, name: "old" };
            const model = { list: { value: [original] }, visible: true, edits: 0 };
            let reads = 0;
            const build = (v, ui) => {
                ui.node("button", "Replace");
                ui.event("click", m => {
                    m.list.value[0] = { id: 1, name: "new" };
                });
                ui.node("button", "Toggle");
                ui.event("click", m => {
                    m.visible = !m.visible;
                });
                ui.node("group", "");
                ui.region(
                    m => m.visible,
                    (m, part) => {
                        part.node("group", "");
                        part.each(m.list, {
                            key: item => item.id,
                            steps: [
                                {
                                    part: (_, item, row) => {
                                        row.node("button", "");
                                        row.read("text", s => {
                                            reads++;
                                            return item.name + s.edits;
                                        });
                                        row.event("click", s => {
                                            s.edits++;
                                        });
                                    },
                                },
                            ],
                        });
                    },
                );
            };
            mountApp(model, build, { group: [""], button: [""] });
            const [replace, toggle, old] = document.querySelectorAll("button");
            const record = old.closest("[data-record]");
            replace.click();
            old.click();
            const next = record.querySelector("button");
            const rebound = next.textContent;
            next.click();
            const changed = next.textContent;
            toggle.click();
            next.click();
            toggle.click();
            return [rebound, changed, record.isConnected, model.edits, reads];
        },
        "data:text/javascript;base64," + js.toString("base64"),
    );
    assert.deepEqual(result, ["new0", "new1", false, 1, 4]);
});

test("a virtual list keeps one window of rows through scrolling, selection and filtering", async t => {
    const browser = await chromium.launch({ channel: "chromium", args: ["--disable-gpu"] });
    t.after(() => browser.close());
    const page = await browser.newPage({ offline: true });
    await page.setContent('<main class="rx-root"></main>');
    const js = execFileSync("bun", ["build", join(import.meta.dirname, "app.mjs"), "--target=browser"]);
    await page.evaluate(
        async url => {
            const { mountApp } = await import(url);
            const model = {
                tasks: { value: Array.from({ length: 10000 }, (_, i) => ({ id: i + 1 })) },
                selected: { value: null },
            };
            mountApp(
                model,
                (v, ui) => {
                    ui.node("button", "Filter");
                    ui.event("click", m => {
                        m.tasks.value = m.tasks.value.slice(-2);
                    });
                    ui.node("list", "");
                    ui.number("item-height", 20);
                    ui.each(v.tasks, {
                        key: item => item.id,
                        steps: [
                            { op: "label", value: "" },
                            { op: "text", read: (_, item) => String(item.id) },
                        ],
                    });
                    ui.select(v.selected);
                },
                { button: [""], scroll: ["display:block;height:100px;overflow:auto"], label: [""] },
            );
        },
        "data:text/javascript;base64," + js.toString("base64"),
    );
    const rows = page.getByRole("listitem");
    const list = page.getByRole("list");
    assert.equal(await rows.first().getAttribute("aria-setsize"), "10000");
    assert((await rows.count()) <= 7);
    await rows.first().click();
    for (let i = 0; i < 9; i++) await list.press("ArrowDown");
    await page.locator('[aria-current=true][aria-posinset="10"]').waitFor();
    assert((await rows.count()) <= 7);
    await list.evaluate(el => {
        el.scrollTop = el.scrollHeight;
    });
    await page.locator('[aria-posinset="10000"]').waitFor();
    assert.equal(await rows.last().textContent(), "10000");
    assert((await rows.count()) <= 7);
    await page.getByRole("button").click();
    assert.deepEqual(await rows.allTextContents(), ["9999", "10000"]);
    assert.equal(await rows.first().getAttribute("aria-setsize"), "2");
    assert.equal(await list.evaluate(el => el.scrollTop), 0);
});

test("a conditional host releases its listeners, drops late signals and may remount", async t => {
    const browser = await chromium.launch({ channel: "chromium", args: ["--disable-gpu"] });
    t.after(() => browser.close());
    const page = await browser.newPage({ offline: true });
    await page.setContent('<main class="rx-root"></main>');
    const js = execFileSync("bun", ["build", join(import.meta.dirname, "app.mjs"), "--target=browser"]);
    const events = await page.evaluate(
        async url => {
            const { mountApp } = await import(url);
            const log = [];
            let late;
            const destroy = mountApp(
                { show: true, slot: {} },
                (_, ui) => {
                    ui.node("button", "Toggle");
                    ui.event("click", m => {
                        m.show = !m.show;
                    });
                    ui.node("group", "");
                    ui.region(
                        m => m.show,
                        (m, child) => {
                            child.node("stack", "");
                            child.attach(m.slot, "tile", (_, key, value) => log.push(key + value));
                        },
                    );
                },
                { button: [""], group: [""], stack: [""] },
                {
                    tile(el, emit, signal) {
                        late = emit;
                        return {
                            start() {
                                emit("start", el.isConnected);
                            },
                            destroy() {
                                log.push("destroy" + signal.aborted);
                            },
                        };
                    },
                },
            );
            await Promise.resolve();
            const button = document.querySelector("button");
            button.click();
            late("after removal");
            button.click();
            await Promise.resolve();
            destroy();
            destroy();
            late("after unmount");
            return [...log, document.querySelector("main").childElementCount];
        },
        "data:text/javascript;base64," + js.toString("base64"),
    );
    assert.deepEqual(events, ["starttrue", "destroytrue", "starttrue", "destroytrue", 0]);
});

test("build-time values keep aliases within a mount and bind live host objects", async () => {
    const { materialize } = await import("./materialize.mjs");
    const host = { now: () => 17 };
    const shared = { data: [undefined, , -0, 12n, "é"], host };
    const source = [shared, shared];
    shared.parent = source;
    const code = "export default " + materialize(source, [host]);
    const { default: make } = await import("data:text/javascript," + encodeURIComponent(code));
    const browser = { now: () => 35 };
    const first = make([browser]);
    assert.equal(first[0], first[1]);
    assert.equal(first[0].parent, first);
    assert.equal(first[0].host.now(), 35);
    assert.deepEqual(first[0].data, shared.data);
    first[0].data.push("changed");
    assert.deepEqual(make([browser])[0].data, shared.data);
    assert.throws(() => materialize(host), /Unbound host/);
    assert.throws(() => materialize(new WeakMap()), /plain mutable/);
    assert.throws(
        () =>
            materialize({
                get x() {
                    throw Error("read accessor");
                },
            }),
        /Unsupported property/,
    );
});

test("precomputed maps and sets retain shared references, cycles and fresh mounts", async () => {
    const { materialize } = await import("./materialize.mjs");
    const shared = { value: [42] };
    const map = new Map([
        [1, shared],
        [2, shared],
    ]);
    const set = new Set([map]);
    map.set(3, set);
    const code = "export default " + materialize({ map, set });
    const { default: create } = await import("data:text/javascript," + encodeURIComponent(code));
    const a = create([]);
    assert(a.set.has(a.map));
    assert.equal(a.map.get(3), a.set);
    assert.equal(a.map.get(1), a.map.get(2));
    a.map.get(1).value.push(7);
    assert.deepEqual(create([]).map.get(2).value, [42]);
});

test("the UTF-8 reader respects subviews and split scalar boundaries", async () => {
    const { utf8_reader, read_utf8 } = await import("../../crates/rxui-core/src/dom/files.js");
    for (const text of ["", "a\r\n漢ß𠮷\0\udfff\ud800z", "a".repeat(2047) + "🌲\n".repeat(42)]) {
        const expected = new TextEncoder().encode(text);
        for (const size of [1, 2, 3, 4, 7, 2048]) {
            const reader = utf8_reader(text);
            const actual = [];
            const buffer = new Uint8Array(size + 2).fill(255);
            const dest = buffer.subarray(1, -1);
            while (actual.length < expected.length) {
                assert.equal(read_utf8(reader, dest.subarray(0, 0)), 0);
                const count = read_utf8(reader, dest);
                assert(count > 0 && count <= size);
                actual.push(...dest.subarray(0, count));
            }
            assert.equal(read_utf8(reader, dest), 0);
            assert.equal(read_utf8(reader, dest), 0);
            assert.equal(buffer[0], 255);
            assert.equal(buffer.at(-1), 255);
            assert.deepEqual(Uint8Array.from(actual), expected);
        }
    }
});
