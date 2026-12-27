import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { scalarizeModule } from "./scalar.mjs";

// The direct Flux compiler also runs this directory's tests without Binaryen.
const missing = ["wasm-as", "wasm-dis", "wasm-opt"].find(
    tool => spawnSync(tool, ["--version"]).error?.code === "ENOENT",
);
function scalarTest(name, run) {
    test(name, { skip: missing ? "Requires Binaryen 133 (" + missing + ")" : false }, run);
}

function compile(body, helper = "", exportStack = true) {
    const dir = mkdtempSync(join(process.env.RAMTMP || tmpdir(), "rxui-scalar-"));
    try {
        const input = join(dir, "before.wasm"),
            output = join(dir, "after.wasm");
        const wat = `(module
            (memory (export "memory") 1)
            (data (i32.const 0) "unchanged (func $17)")
            (global $sp (mut i32) (i32.const 65536))
            (func (export "${exportStack ? "__wbindgen_add_to_stack_pointer" : "other"}")
                (param i32) (result i32)
                (global.set $sp (i32.add (global.get $sp) (local.get 0)))
                (global.get $sp))
            (func (export "run") (param $x i32) (result i32)
                (local $base i32) (local $result i32)
                (global.set $sp (local.tee $base (i32.sub (global.get $sp) (i32.const 16))))
                ${body}
                (global.set $sp (i32.add (local.get $base) (i32.const 16)))
                (local.get $result))
            ${helper})`;
        execFileSync("wasm-as", ["-", "--enable-bulk-memory", "-o", input], { input: wat });
        const stats = scalarizeModule(input, output);
        const load = path => new WebAssembly.Instance(new WebAssembly.Module(readFileSync(path))).exports;
        return { stats, before: load(input), after: load(output) };
    } finally {
        rmSync(dir, { recursive: true, force: true });
    }
}

function compare({ before, after }, privateBytes = 16) {
    for (const x of [0, 1, -1, 127, 128, 255, 32768, 65535, 65536, -2147483648, 2147483647]) {
        assert.equal(after.run(x), before.run(x));
        assert.equal(after.__wbindgen_add_to_stack_pointer?.(0), before.__wbindgen_add_to_stack_pointer?.(0));
        // Released stack bytes are private. All other memory is observable.
        assert.deepEqual(
            new Uint8Array(after.memory.buffer, 0, 65536 - privateBytes),
            new Uint8Array(before.memory.buffer, 0, 65536 - privateBytes),
        );
    }
}

const direct = `
    (i32.store (local.get $base) (local.get $x))
    (local.set $result (i32.load (local.get $base)))`;

scalarTest("promotes private words, preserves narrow integer semantics and removes the leaf frame", () => {
    const fixture = compile(`
        (i32.store8 (local.get $base) (local.get $x))
        (i64.store16 offset=2 (local.get $base) (i64.extend_i32_s (local.get $x)))
        (i64.store offset=8 (local.get $base) (i64.extend_i32_s (local.get $x)))
        (local.set $result (i32.add
            (i32.add (i32.load8_s (local.get $base)) (i32.load8_u (local.get $base)))
            (i32.wrap_i64 (i64.add (i64.load16_u offset=2 (local.get $base)) (i64.load offset=8 (local.get $base))))))`);
    assert.equal(fixture.stats.fields, 3);
    assert.equal(fixture.stats.replaced, 7);
    assert.equal(fixture.stats.removedFrames, 1);
    compare(fixture);
    assert(new Uint8Array(fixture.after.memory.buffer, 65520).every(b => b === 0));
});

scalarTest(
    "inlines write-only outputs, evaluates arguments in order and resets locals on loop re-entry",
    () => {
        const fixture = compile(
            `
        (loop $repeat
            (call $pair (i32.add (local.get $base) (i32.const 8))
                (local.tee $x (i32.add (local.get $x) (i32.const 1))) (local.get $x))
            (i32.store (i32.const 32) (i32.load offset=8 (local.get $base)))
            (local.set $result (i32.add (local.get $result) (i32.const 1)))
            (br_if $repeat (i32.lt_u (local.get $result) (i32.const 3))))
        (local.set $result (i32.load offset=12 (local.get $base)))`,
            `
        (func $pair (param $out i32) (param $a i32) (param $b i32) (local $tmp i32)
            (if (i32.and (local.get $a) (i32.const 1)) (then (local.set $tmp (local.get $a))))
            (i32.store (local.get $out) (local.get $tmp))
            (i32.store offset=4 (local.get $out) (i32.add (local.get $a) (local.get $b))))`,
        );
        assert.equal(fixture.stats.inlined, 1);
        assert.equal(fixture.stats.fields, 2);
        compare(fixture);
    },
);

scalarTest("leaves escaped, aliased, uninitialized or partially overwritten frames in memory", () => {
    const cases = [
        direct + "(i32.store (i32.const 64) (local.get $base))",
        direct + "(local.set $result (i32.add (local.get $base) (i32.const 4)))",
        direct + "(local.set $base (local.get $x))",
        direct + "(i32.store8 offset=1 (local.get $base) (local.get $x))",
        direct + "(i32.store offset=16 (local.get $base) (local.get $x))",
        direct + "(memory.fill (local.get $base) (i32.const 0) (i32.const 2))",
        direct + "(call $capture (i32.add (local.get $base) (i32.const 8)))",
        direct + "(call $conditional (local.get $base) (local.get $x))",
        "(if (local.get $x) (then (i32.store (local.get $base) (local.get $x)))) (local.set $result (i32.load (local.get $base)))",
        "(block $done (br_if $done (local.get $x)) (i32.store (local.get $base) (i32.const 7))) (local.set $result (i32.load (local.get $base)))",
    ];
    for (const body of cases) {
        const { stats } = compile(
            body,
            `
            (func $capture (param i32) (i32.store (i32.const 32) (local.get 0)))
            (func $conditional (param i32 i32) (if (local.get 1) (then (i32.store (local.get 0) (i32.const 1)))))`,
        );
        assert.equal(stats.fields, 0, body);
    }
    assert.equal(compile(direct, "", false).stats.fields, 0);
});

scalarTest("keeps the stack reservation if an inlined writer observes the stack pointer", () => {
    const fixture = compile(
        `
        (call $observe (local.get $base))
        (local.set $result (i32.load (local.get $base)))`,
        `
        (func $observe (param i32) (i32.store (local.get 0) (global.get $sp)))`,
    );
    assert.equal(fixture.stats.inlined, 1);
    assert.equal(fixture.stats.removedFrames, 0);
    assert.equal(fixture.after.run(0), 65520);
    compare(fixture);
});

scalarTest("keeps a trapping store operand even if the private word is unused", () => {
    const fixture = compile("(i32.store (local.get $base) (i32.div_u (i32.const 7) (local.get $x)))");
    assert.equal(fixture.stats.fields, 1);
    for (const module of [fixture.before, fixture.after]) {
        assert.equal(module.run(1), 0);
        assert.throws(() => module.run(0), WebAssembly.RuntimeError);
    }
});

scalarTest("summarizes nested writers independently of function order", () => {
    const fixture = compile(
        `
        (call $outer (local.get $base) (local.get $x))
        (local.set $result (i32.load (local.get $base)))`,
        `
        (func $outer (param $out i32) (param $v i32) (local $p i32)
            (global.set $sp (local.tee $p (i32.sub (global.get $sp) (i32.const 16))))
            (call $inner (local.get $p) (local.get $v))
            (i32.store (local.get $out) (i32.load (local.get $p)))
            (global.set $sp (i32.add (local.get $p) (i32.const 16))))
        (func $inner (param i32 i32)
            (i32.store (local.get 0) (i32.mul (local.get 1) (i32.const 17))))`,
    );
    assert.equal(fixture.stats.inlined, 2);
    assert.equal(fixture.stats.removedFrames, 2);
    compare(fixture, 32);
    assert.equal(new Int32Array(fixture.before.memory.buffer, 65504, 1)[0], Math.imul(2147483647, 17));
    assert(new Uint8Array(fixture.after.memory.buffer, 65504).every(b => b === 0));
});
