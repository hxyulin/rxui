import assert from "node:assert/strict";
import test from "node:test";
import { compareNative, nativeVariants } from "./native.mjs";

test("the scan tests standalone modules and their combined build once", () => {
    const a = { A: "a.rs" },
        b = { B: "b.rs" };
    assert.deepEqual(nativeVariants({}), []);
    assert.deepEqual(nativeVariants(a), [a]);
    assert.deepEqual(nativeVariants({ ...a, ...b }), [a, b, { ...a, ...b }]);
});

const build = (brotli, changes) => ({ brotli, samples: { scroll: changes.flatMap(x => [x, x, x + 1]) } });
const base = build(100, Array(8).fill(5));
test("the native comparison pairs rounds and flags conflicting outcomes", () => {
    const improved = build(96, [4, 4, 4, 4, 4, 4, 6, 6]);
    const noise = build(97, [4, 4, 4, 4, 6, 6, 6, 6]);
    assert.deepEqual(compareNative(base, improved, 8), {
        bytes: -4,
        faster: "scroll",
        slower: "",
        tail: "",
        verdict: "candidate",
    });
    assert.equal(compareNative(improved, base, 8).verdict, "keep baseline");
    assert.equal(compareNative(base, noise, 8).faster, "");
    assert.equal(compareNative(base, { ...improved, brotli: 110 }, 8).verdict, "tradeoff");
    assert.equal(compareNative(base, improved, 2).verdict, "short run");
});
test("a missing, partial or invalid measurement cannot qualify a module", () => {
    assert.throws(() => compareNative(base, build(80, [2]), 8));
    assert.throws(() => compareNative(base, build(80, Array(8).fill(NaN)), 8));
    assert.throws(() => compareNative(base, { ...base, samples: { edit: [1] } }, 8));
    assert.throws(() => compareNative(base, { ...base, brotli: 0 }, 8));
});

test("a faster median and a worse p95 are reported as a tradeoff", () => {
    const r = compareNative(build(200, Array(20).fill(10)), build(150, [...Array(18).fill(8), 19, 20]), 20);
    assert.equal(r.faster, "scroll");
    assert.equal(r.tail, "scroll");
    assert.equal(r.verdict, "tradeoff");
});
