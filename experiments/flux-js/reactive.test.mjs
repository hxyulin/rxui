import assert from "node:assert/strict";
import test from "node:test";
import { reactive } from "./reactive.mjs";

test("conditional reads change subscriptions and actions batch writes", () => {
    const { watch, run } = reactive({ left: 1, right: 2, chooseLeft: true });
    const values = [];
    watch(s => values.push(s.chooseLeft ? s.left : s.right));
    run(s => {
        s.right = 9;
        s.left = 1;
    });
    assert.deepEqual(values, [1]);
    run(s => {
        s.left = 8;
        s.chooseLeft = false;
        s.right = 4;
    });
    run(s => {
        s.left = 5;
    });
    assert.deepEqual(values, [1, 4]);
    run(s => {
        s.right = 6;
    });
    assert.deepEqual(values, [1, 4, 6]);
});

test("vectors notify once even when a push overwrites the old length", () => {
    const { watch, run } = reactive({ items: [], other: [] });
    const values = [];
    watch(s => values.push(s.items.join(",")));
    run(s => {
        s.items.push("a");
        s.items.push("b");
        s.items.pop();
    });
    run(s => {
        s.other.push("ignored");
    });
    run(s => {
        s.items.length = 0;
    });
    run(s => {
        s.items = ["new"];
    });
    run(s => {
        s.items.push("list");
    });
    assert.deepEqual(values, ["", "a", "", "new", "new,list"]);
});

test("readers cannot mutate a model, and failed actions still flush changes", () => {
    const { watch, run } = reactive({ n: 0, items: [1] });
    assert.throws(() => watch(s => s.n++), /cannot edit/);
    assert.throws(() => watch(s => s.items.pop()), /cannot edit/);
    const values = [];
    watch(s => values.push([s.n, s.items.length]));
    assert.throws(
        () =>
            run(s => {
                s.n = 2;
                throw new Error("stop");
            }),
        /stop/,
    );
    assert.deepEqual(values, [
        [0, 1],
        [2, 1],
    ]);
});

test("field reads stay local when a nested item moves or is replaced", () => {
    const { watch, run } = reactive({ groups: [{ items: [{ n: 1 }] }, { items: [{ n: 2 }] }] });
    const values = [];
    let reads = 0;
    watch(s => values.push(s.groups[0].items[0]?.n));
    watch(s => {
        reads++;
        return s.groups[1].items[0].n;
    });
    run(s => {
        const item = s.groups[0].items[0];
        item.n = 3;
        item.n = 4;
        s.groups[0].items[0] = item;
    });
    assert.equal(reads, 1);
    let previous;
    run(s => {
        previous = s.groups[0].items[0];
        s.groups.reverse();
    });
    run(s => {
        assert.equal(previous, s.groups[1].items[0]);
        previous.n = 5;
        s.groups[0].items.splice(0, 1, { n: 6 });
    });
    run(s => {
        s.groups[0].items.length = 0;
    });
    run(s => {
        s.groups[0].items.push({ n: 7 });
    });
    assert.deepEqual(values, [1, 4, 2, 6, undefined, 7]);
    assert.equal(reads, 3);
    assert.throws(
        () =>
            watch(s => {
                s.groups[0].items[0].n = 0;
            }),
        /cannot edit/,
    );
});

test("a structural parent disposes a queued child and restores its own tracking", () => {
    const { watch, run } = reactive({ items: [{ n: 1 }], name: "first" });
    const events = [];
    let dispose;
    const stop = watch(s => {
        dispose?.();
        if (s.items.length) dispose = watch(m => events.push(m.items[0].n));
        events.push(s.name);
    });
    run(s => {
        s.items[0].n++;
        s.items.pop();
    });
    run(s => {
        s.name = "second";
    });
    stop();
    run(s => {
        s.items.push({ n: 42 });
    });
    assert.deepEqual(events, [1, "first", "first", "second"]);
});

test("nested array membership reacts to deletion and implicit length changes", () => {
    const { watch, run } = reactive({ grid: [[]] });
    const membership = [];
    const sizes = [];
    watch(s => membership.push(2 in s.grid[0]));
    watch(s => sizes.push(s.grid[0].length));
    run(s => {
        s.grid[0][2] = 0;
    });
    run(s => {
        delete s.grid[0][2];
    });
    run(s => {
        s.grid[0][2] = 3;
    });
    run(s => {
        s.grid[0].length = 1;
    });
    assert.deepEqual(membership, [false, true, false, true, false]);
    assert.deepEqual(sizes, [0, 3, 1]);
});

test("map keys, nested records and set membership update their subscribers", () => {
    const { watch, run } = reactive({ versions: new Map(), selected: new Set() });
    const reads = [],
        all = [];
    watch(({ versions, selected }) => reads.push([versions.get(1)?.n, selected.has(1)]));
    watch(({ versions }) => all.push(Array.from(versions.values(), v => v.n)));
    run(({ versions, selected }) => {
        versions.set(1, { n: 2 }).set(2, { n: 7 });
        selected.add(1);
    });
    run(({ versions, selected }) => {
        versions.get(2).n++;
        selected.add(2);
    });
    run(({ versions }) => versions.get(1).n++);
    run(({ versions, selected }) => {
        versions.clear();
        selected.delete(1);
    });
    assert.deepEqual(reads, [
        [undefined, false],
        [2, true],
        [3, true],
        [undefined, false],
    ]);
    assert.deepEqual(all, [[], [2, 7], [2, 8], [3, 8], []]);
    assert.throws(() => watch(s => s.selected.add(3)), /cannot edit/);
});
