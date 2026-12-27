import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { pathToFileURL } from "node:url";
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

// One import shifts the map indices. The fixture deliberately has no stack
// pointer export, so the heap pass must also work on its own.
const symbols = `0:observer
1:__rustc[abc]::__rust_alloc
2:alloc[abc]::alloc::handle_alloc_error
3:alloc[abc]::boxed::box_new_uninit
4:__rustc[abc]::__rust_dealloc
5:drop
6:run`;

function box({
    body = "",
    prefix = "",
    suffix = "",
    destructor = "",
    helpers = "",
    program,
    names = symbols,
    size = 8,
    align = 4,
    init,
} = {}) {
    const dir = mkdtempSync(join(process.env.RAMTMP || tmpdir(), "rxui-box-"));
    try {
        const input = join(dir, "before.wasm"),
            output = join(dir, "after.wasm");
        const wat = `(module
            (import "env" "observe" (func $observe (param i32)))
            (memory (export "memory") 1)
            (func $alloc (param i32 i32) (result i32) (i32.const 64))
            (func $error (param i32 i32) (unreachable))
            (func $box (param $align i32) (param $size i32) (result i32) (local $p i32)
                (if (i32.eqz (local.tee $p (call $alloc (local.get $size) (local.get $align))))
                    (then (call $error (local.get $align) (local.get $size)) (unreachable)))
                (local.get $p))
            (func $free (param i32 i32 i32) (nop))
            (func $drop (param i32) ${destructor} (call $free (local.get 0) (i32.const ${size}) (i32.const ${align})))
            ${helpers}
            (func (export "run") (param $x i32) (result i32) (local $ptr i32) (local $value i32) (local $tail i32)
                ${
                    program ??
                    `
                ${init ?? "(local.set $ptr (call $box (i32.const 4) (i32.const 8)))"}
                ${prefix}
                (i32.store8 (local.get $ptr) (local.get $x))
                (i32.store offset=4 (local.get $ptr) (i32.load8_s (local.get $ptr)))
                ${body}
                (local.set $value (i32.load offset=4 (local.get $ptr)))
                (call $drop (local.get $ptr))
                ${suffix}
                (local.get $value)`
                }))`;
        execFileSync("wasm-as", ["-", "-o", input], { input: wat });
        const stats = scalarizeModule(input, output, names);
        const load = file =>
            new WebAssembly.Instance(new WebAssembly.Module(readFileSync(file)), { env: { observe() {} } })
                .exports;
        return { stats, before: load(input), after: load(output) };
    } finally {
        rmSync(dir, { recursive: true, force: true });
    }
}

scalarTest("elides a temporary and its drop while retaining operand traps and signed loads", () => {
    const { stats, before, after } = box({
        body: "(i32.store8 (local.get $ptr) (i32.div_u (i32.const 1) (local.get $x)))",
    });
    assert.equal(stats.elidedBoxes, 1);
    assert.equal(stats.boxBytes, 8);
    for (const x of [-128, -1, 1, 255, 65535]) assert.equal(after.run(x), before.run(x));
    assert.equal(new Int32Array(before.memory.buffer)[17], -1);
    assert.equal(new Int32Array(after.memory.buffer)[17], 0);
    for (const mod of [before, after]) assert.throws(() => mod.run(0), WebAssembly.RuntimeError);
});

scalarTest("keeps escaping boxes, uncertain layouts, side effects and ambiguous fields", () => {
    for (const options of [
        { names: "" },
        { names: symbols.replace("__rust_alloc", "user_alloc") },
        { size: 12 },
        { align: 8 },
        { destructor: "(call $observe (local.get 0))" },
        { init: "(local.set $ptr (call $box (i32.const 4) (local.get $x)))" },
        { prefix: "(drop (i32.load8_u (local.get $ptr)))" },
        { prefix: "(if (local.get $x) (then (i32.store8 (local.get $ptr) (i32.const 1))))" },
        { body: "(i32.store (i32.const 128) (local.get $ptr))" },
        { body: "(local.set $x (local.get $ptr))" },
        { body: "(call $observe (local.get $ptr))" },
        { body: "(i32.store offset=6 (local.get $ptr) (i32.const 1))" },
        { body: "(i32.store16 offset=5 (local.get $ptr) (i32.const 1))" },
        { body: "(drop (i32.load (i32.add (local.get $ptr) (local.get $x))))" },
        { suffix: "(drop (i32.load (local.get $ptr)))" },
    ])
        assert.equal(box(options).stats.elidedBoxes, 0, JSON.stringify(options));
});

scalarTest("only folds bounded pair reads from initialized packed or separate words", () => {
    const index = "(i32.and (local.get $x) (i32.const 1))";
    const at = "(i32.add (local.get $ptr) (i32.shl " + index + " (i32.const 2)))";
    const read = "(i32.store offset=4 (local.get $ptr) (i32.load offset=8 " + at + "))";
    const words =
        "(i32.store offset=8 (local.get $ptr) (i32.const -1)) (i32.store offset=12 (local.get $ptr) (i32.const -2147483648))";
    const packed = "(i64.store offset=8 (local.get $ptr) (i64.const 0x80000000ffffffff))";
    const layout = { init: "(local.set $ptr (call $box (i32.const 4) (i32.const 16)))", size: 16 };
    for (const stores of [words, packed]) {
        const { stats, before, after } = box({ ...layout, body: stores + read });
        assert.equal(stats.elidedBoxes, 1);
        for (const x of [0, 1, 2, -1, 2147483647]) assert.equal(after.run(x), before.run(x));
    }
    for (const body of [
        read,
        words + read.replace("const 1)", "const 3)"),
        packed + read.replace("get $x", "get $ptr"),
    ]) {
        assert.equal(box({ ...layout, body }).stats.elidedBoxes, 0);
    }
});

scalarTest("specializes a factory at the consuming call without changing the escaping caller", () => {
    const { stats, before, after } = box({
        helpers: `
        (func $make (param $a i32) (param $b i32) (result i32) (local $p i32)
            (i32.store (local.tee $p (call $box (i32.const 4) (i32.const 8))) (local.get $a))
            (i32.store offset=4 (local.get $p) (local.get $b))
            (local.get $p))
        (func $forward (param i32 i32) (result i32) (call $make (local.get 0) (local.get 1)))
        (func (export "escape") (param i32) (result i32) (call $make (local.get 0) (i32.const 9)))
        (func $read (param $bias i32) (param $p i32) (result i32)
            (i32.add (local.get $bias) (i32.load (local.get $p))))
        (func $relay (param $p i32) (result i32)
            (call $read (i32.load (local.get $p)) (i32.add (local.get $p) (i32.const 4))))
        (func $bump (param $p i32)
            (i32.store (local.get $p) (i32.add (i32.load (local.get $p)) (i32.const 1))))
        (func $finish (param $p i32) (result i32) (local $v i32)
            (local.set $v (i32.load offset=4 (local.get $p)))
            (call $drop (local.get $p))
            (local.get $v))`,
        program: `
            (local.set $ptr (i32.const 7))
            (local.set $value (i32.load (local.tee $ptr (call $forward
                (local.tee $x (i32.add (local.get $x) (local.get $ptr))) (local.get $x)))))
            (call $bump (local.get $ptr))
            (local.set $x (call $relay (local.get $ptr)))
            (local.set $tail (call $finish (local.get $ptr)))
            (i32.add (i32.add (local.get $value) (local.get $x)) (local.get $tail))`,
    });
    assert.equal(stats.elidedFactoryCalls, 1);
    assert.equal(stats.elidedBoxes, 1);
    assert.equal(stats.inlined, 3);
    for (const x of [-1, 0, 10, 2147483647]) assert.equal(after.run(x), before.run(x));
    const words = new Int32Array(after.memory.buffer);
    assert.equal(words[16], 0);
    assert.equal(after.escape(28), 64);
    assert.equal(words[16], 28);
    assert.equal(words[17], 9);
});

scalarTest("fuses a direct producer and consumer without reordering side effects", () => {
    const { stats, before, after } = box({
        helpers: `
        (func $make (param $x i32) (result i32) (local $p i32)
            (i32.store (local.tee $p (call $box (i32.const 4) (i32.const 8))) (local.get $x))
            (i32.store (i32.const 32) (local.get $x))
            (local.get $p))
        (func $consume (param $p i32) (param $x i32) (result i32) (local $v i32)
            (local.set $v (i32.load (local.get $p)))
            (call $drop (local.get $p))
            (i32.add (local.get $v) (local.get $x)))`,
        program: `(call $consume (call $make (local.get $x)) (i32.load (i32.const 32)))`,
    });
    assert.equal(stats.elidedFactoryCalls, 1);
    for (const x of [5, 19, -1, 2147483647]) assert.equal(after.run(x), before.run(x));
    assert.equal(new Int32Array(after.memory.buffer)[8], 2147483647);
    assert.equal(new Int32Array(after.memory.buffer)[16], 0);
});

scalarTest("does not inline when ownership, initialization or a matching drop cannot be proved", () => {
    const helpers = `
        (func $make (param i32) (result i32) (local $p i32)
            (i32.store (local.tee $p (call $box (i32.const 4) (i32.const 8))) (local.get 0))
            (local.get $p))
        (func $alias (param i32) (result i32) (local.get 0))
        (func $capture (param i32) (call $observe (local.get 0)))
        (func $conditional (param i32) (if (i32.load (local.get 0)) (then (call $drop (local.get 0)))))
        (func $recursive (param i32) (call $recursive (local.get 0)))
        (func $release (param i32)
            (drop (i32.load (local.get 0))) (call $free (local.get 0) (i32.const 4) (i32.const 4)))
        (func $bad (param i32) (result i32) (i32.load offset=4 (local.get 0)))`;
    for (const action of [
        "(drop (call $alias (local.get $ptr)))",
        "(call $capture (local.get $ptr))",
        "(call $conditional (local.get $ptr))",
        "(call $recursive (local.get $ptr))",
        "(drop (call $bad (local.get $ptr)))",
        "(local.set $ptr (i32.const 12))",
    ]) {
        const { stats } = box({
            helpers,
            program: `
            (local.set $ptr (call $make (local.get $x))) ${action}
            (call $drop (local.get $ptr)) (i32.const 9)`,
        });
        assert.equal(stats.elidedBoxes, 0, action);
    }
    const bad = box({
        helpers,
        program: `(local.set $ptr (call $make (local.get $x)))
        (call $release (local.get $ptr)) (i32.const 0)`,
    });
    assert.equal(bad.stats.elidedBoxes, 0);
});

scalarTest("only converts counted reads with a unique induction and a bounded initialized range", () => {
    function traversal(limit, extra = "", start = 0) {
        return box({
            program: `
            (i32.store (local.tee $ptr (call $box (i32.const 4) (i32.const 8))) (local.get $x))
            (i32.store offset=4 (local.get $ptr) (i32.const 17))
            (local.set $x (i32.const ${start}))
            (loop $again
                ${extra}
                (local.set $value (i32.add (local.get $value) (i32.load (i32.add (local.get $x) (local.get $ptr)))))
                (br_if $again (i32.ne (local.tee $x (i32.add (local.get $x) (i32.const 4))) (i32.const ${limit}))))
            (call $drop (local.get $ptr))
            (local.get $value)`,
        });
    }
    const { before, after, stats } = traversal(8);
    assert.equal(stats.elidedBoxes, 1);
    for (const x of [0, 1, -1, 2147483647]) assert.equal(after.run(x), before.run(x));
    for (const test of [
        traversal(12),
        traversal(8, "", 4),
        traversal(8, "(local.set $x (i32.const 4))"),
        traversal(8, "(br_if $again (local.get $value))"),
    ])
        assert.equal(test.stats.elidedBoxes, 0);
});

scalarTest("propagates stack borrows through nested calls with returned scalars", () => {
    const fixture = compile(
        direct +
            `
        (local.set $result (call $outer (local.get $base) (local.get $result)))`,
        `
        (func $outer (param $p i32) (param $x i32) (result i32)
            (call $inner (local.get $x) (local.get $p)))
        (func $inner (param $x i32) (param $p i32) (result i32)
            (i32.add (i32.load (local.get $p)) (local.get $x)))`,
    );
    assert.equal(fixture.stats.removedFrames, 1);
    compare(fixture);
});

// Exercise the real compiler ABI as well as the synthetic rejection cases.
// The direct Flux backend doesn't otherwise require a wasm32 toolchain.
scalarTest("optimized Rust boxes and vectors still agree after translation to JavaScript", async t => {
    const target = "wasm32-unknown-unknown";
    const lib = spawnSync("rustc", ["--target", target, "--print", "target-libdir"], { encoding: "utf8" });
    if (lib.status !== 0 || !existsSync(lib.stdout.trim()) || spawnSync("wasm2js", ["--version"]).error)
        return t.skip("Requires rustc with wasm32 std and wasm2js");
    const cwd = mkdtempSync(join(process.env.RAMTMP || tmpdir(), "rxui-rust-"));
    t.after(() => rmSync(cwd, { recursive: true, force: true }));
    const source = `
        #[unsafe(no_mangle)]
        pub fn pair(x:u32, y:u32) -> u32 { let p=Box::new((x,y)); p.0+p.1 }
        #[unsafe(no_mangle)]
        pub fn index(x:u32, y:u32, i:usize) -> u32 { let a=Box::new([x,y]); a[i&1] }
        #[unsafe(no_mangle)]
        pub fn reverse(x:u32, y:u32, i:usize) -> u32 { let mut v=vec![x,y]; v.reverse(); v[i&1] }
        #[unsafe(no_mangle)]
        pub fn sum(x:u32, y:u32) -> u32 { let v=vec![x,y]; v.iter().sum() }
        #[inline(never)]
        fn make(x:u32, y:u32) -> Box<(u32,u32)> { Box::new((x,y)) }
        #[unsafe(no_mangle)]
        pub fn returned(x:u32, y:u32) -> u32 { let p=make(x,y); p.0-p.1 }
    `;
    execFileSync(
        "rustc",
        [
            "--edition=2024",
            "--target",
            target,
            "--crate-type=cdylib",
            "-Cpanic=abort",
            "-Copt-level=z",
            "-Ccodegen-units=1",
            "-Clto=fat",
            "-Ctarget-feature=-reference-types,-multivalue",
            "-",
            "-o",
            "rust.wasm",
        ],
        { cwd, input: source },
    );
    const map = execFileSync(
        "wasm-opt",
        [
            "rust.wasm",
            "--precompute-propagate",
            "-O1",
            "--converge",
            "--print-function-map",
            "-o",
            "before.wasm",
        ],
        { cwd, encoding: "utf8" },
    );
    const before = join(cwd, "before.wasm");
    const stats = scalarizeModule(before, join(cwd, "after.wasm"), map);
    t.diagnostic(
        "Elided " +
            stats.elidedBoxes +
            " allocations, including " +
            stats.elidedFactoryCalls +
            " through helpers",
    );
    // Rust versions can fold some or all allocations themselves.
    if (stats.boxCandidates >= 4) assert(stats.elidedBoxes > 0);
    execFileSync("wasm2js", ["after.wasm", "--pedantic", "-Os", "-o", "after.mjs"], { cwd });
    const js = await import(pathToFileURL(join(cwd, "after.mjs")));
    const rust = new WebAssembly.Instance(new WebAssembly.Module(readFileSync(before))).exports;
    for (const key of ["pair", "index", "reverse", "sum", "returned"]) {
        for (const x of [-2147483648, -1, 0, 1, 2147483647]) {
            for (const i of [0, 1, -1, 2]) assert.equal(js[key](x, ~x, i), rust[key](x, ~x, i), key);
        }
        // Distinct operands exercise both indices and wrapping arithmetic.
        for (let i = 0; i < 32768; i++) {
            const x = Math.imul(i, 2654435769) ^ 0x98765432;
            const y = (Math.imul(x, 1103515245) + 12345) | 0;
            assert.equal(js[key](x, y, i), rust[key](x, y, i), key + " at " + i);
        }
    }
});
