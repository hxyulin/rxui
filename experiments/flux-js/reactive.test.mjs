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
