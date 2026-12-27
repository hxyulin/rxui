// Operate on Binaryen's folded, name-stripped wasm-dis output, before
// wasm2js erases the distinction between pointers and array indices.
import { execFileSync } from "node:child_process";
import { copyFileSync } from "node:fs";

export const features = [
    "--enable-bulk-memory",
    "--enable-nontrapping-float-to-int",
    "--enable-sign-ext",
    "--enable-mutable-globals",
];

function print(node) {
    return Array.isArray(node) ? "(" + node.map(print).join(" ") + ")" : node;
}

// Leave data, strings, table declarations and import/export names untouched.
function functionsIn(wat) {
    const tokens = /[()]|[^\s()]+/g;
    function expression() {
        const node = [];
        for (;;) {
            const token = tokens.exec(wat)?.[0];
            if (!token || /[";]/.test(token)) throw new Error("Expected folded wasm-dis instructions");
            if (token === ")") return node;
            node.push(token === "(" ? expression() : token);
        }
    }
    const functions = new Map();
    for (const match of wat.matchAll(/^ \(func \$\d+\b/gm)) {
        tokens.lastIndex = match.index + 2;
        const fn = expression();
        functions.set(fn[1], { fn, start: match.index, end: tokens.lastIndex });
    }
    return functions;
}

function memory(node) {
    const match = /^(i32|i64)\.(load|store)(8|16|32)?(_[su])?$/.exec(node[0]);
    if (!match) return;
    const [, type, op, bits, sign] = match;
    const load = op === "load";
    const ptr = node.at(load ? -1 : -2);
    const offset = node[1]?.startsWith?.("offset=") ? Number(node[1].slice(7)) : 0;
    return { type, load, ptr, offset, bytes: Number(bits ?? type.slice(1)) / 8, sign };
}

// Narrow stores truncate. A later signed or unsigned read must reconstruct
// the value from the low bits, even when the store itself was removed.
function read(slot, access) {
    const value = ["local.get", slot];
    const { sign, type, bytes } = access;
    if (!sign) return value;
    if (sign === "_s") return [type + ".extend" + bytes * 8 + "_s", value];
    return [type + ".and", value, [type + ".const", String(2 ** (8 * bytes) - 1)]];
}

function visit(node, action) {
    if (action(node) === false) return;
    for (const child of node) if (Array.isArray(child)) visit(child, action);
}

function stackPointer(wat, functions) {
    const target = wat.match(/\(export "__wbindgen_add_to_stack_pointer" \(func (\$\d+)\)\)/)?.[1];
    const fn = functions.get(target)?.fn;
    if (!fn) return;
    const set = fn.at(-2),
        get = fn.at(-1);
    if (
        set[0] === "global.set" &&
        get[0] === "global.get" &&
        set[1] === get[1] &&
        set[2][0] === "i32.add" &&
        set[2].some(child => child[0] === "global.get" && child[1] === get[1])
    )
        return get[1];
}

function bodyStart(fn) {
    return fn.findIndex((node, i) => i >= 2 && !["param", "result", "local", "type"].includes(node[0]));
}

// A Rust aggregate result is usually a hidden first argument. Summarize
// small helpers whose only use of that argument is fixed-offset writes.
// Keep the callee for other callers, including calls through the table.
function writer(fn) {
    if (fn[2]?.[0] !== "param" || fn[2][2] !== "i32" || fn.some(n => n[0] === "result")) return;
    let safe = true,
        count = 0;
    const stores = [];
    function check(node) {
        const [op, id] = node;
        // Limit code growth when one writer has many call sites.
        if (
            ++count > 128 ||
            op === "return" ||
            op.startsWith("return_call") ||
            (op.startsWith("local.") && id === fn[2][1])
        )
            safe = false;
        if (!safe) return false;
        const access = memory(node);
        if (access && !access.load && access.ptr[0] === "local.get" && access.ptr[1] === fn[2][1]) {
            stores.push(node);
            visit(node.at(-1), check);
            return false;
        }
    }
    visit(fn, check);
    if (safe && stores.length && stores.every(store => fn.includes(store))) return { fn, stores };
}

function address(node, base) {
    if (node[0] === "local.get" && node[1] === base) return 0;
    if (
        node[0] === "i32.add" &&
        node[1][0] === "local.get" &&
        node[1][1] === base &&
        node[2][0] === "i32.const" &&
        Number(node[2][1]) >= 0
    )
        return Number(node[2][1]);
}

// Only expand calls if their result can actually live in locals. Evaluate
// arguments once, in order, then reset the callee's locals on every call.
function expand({ node, helper, outputs }, local) {
    const { fn, stores } = helper;
    const start = bodyStart(fn),
        ids = new Map(),
        init = [];
    let arg = 3;
    for (const [kind, id, type] of fn.slice(3, start)) {
        const name = local(type);
        ids.set(id, name);
        init.push(["local.set", name, kind === "param" ? node[arg++] : [type + ".const", "0"]]);
    }
    function copy(expr) {
        if (!Array.isArray(expr)) return expr;
        const i = stores.indexOf(expr);
        if (i !== -1) return ["local.set", outputs[i].slot, copy(expr.at(-1))];
        const clone = expr.map(copy);
        if (clone[0].startsWith("local.")) clone[1] = ids.get(clone[1]);
        return clone;
    }
    node.splice(0, node.length, "block", ...init, ...fn.slice(start).map(copy));
}

// A private Rust frame cannot alias existing pointers. Reject the whole
// frame if a derived address is stored, returned or passed to unknown code.
function promote(fn, sp, writers, local, stats) {
    const start = bodyStart(fn),
        push = fn[start];
    if (push?.[0] !== "global.set" || push[1] !== sp) return;
    const tee = push[2],
        sub = tee[2];
    if (
        tee[0] !== "local.tee" ||
        sub[0] !== "i32.sub" ||
        sub[1][0] !== "global.get" ||
        sub[1][1] !== sp ||
        sub[2][0] !== "i32.const"
    )
        return;
    const base = tee[1],
        size = Number(sub[2][1]);
    stats.frames++;
    if (size <= 0) return;
    const fields = new Map(),
        calls = [],
        uses = [],
        pops = [];
    let escapes = false;
    function field(offset, { type, bytes }) {
        if (offset + bytes > size) escapes = true;
        const entry = fields.get(offset) ?? { bytes, type };
        if (entry.bytes !== bytes || entry.type !== type) escapes = true;
        fields.set(offset, entry);
        return entry;
    }
    function analyze(node, initialized, parent, index) {
        if (escapes) return;
        const [op, id] = node;
        if (
            op === "global.set" &&
            id === sp &&
            print(node[2]) === "(i32.add (local.get " + base + ") (i32.const " + size + "))"
        ) {
            // Only accept a final restore or a restore followed by an
            // immediate return. No slot may be read after it is released.
            const next = parent[index + 1];
            if (parent === fn && index >= fn.length - 2) {
                if (next)
                    visit(next, child => {
                        if (child[0].startsWith("local.") && child[1] === base) escapes = true;
                    });
            } else if (next?.[0] !== "return" || next.length !== 1) escapes = true;
            pops.push(node);
            return;
        }
        if ((op.startsWith("local.") && id === base) || (op.startsWith("global.") && id === sp)) {
            escapes = true;
            return;
        }

        if (op === "call" && writers.has(id)) {
            const offset = address(node[2], base);
            if (offset !== undefined) {
                const helper = writers.get(id);
                const outputs = helper.stores.map(store => {
                    const a = memory(store);
                    return field(offset + a.offset, a);
                });
                calls.push({ node, helper, outputs });
                for (let i = 3; i < node.length; i++) analyze(node[i], initialized, node, i);
                for (const output of outputs) initialized.add(output);
                return;
            }
        }
        const a = memory(node);
        if (a && a.ptr[0] === "local.get" && a.ptr[1] === base) {
            const entry = field(a.offset, a);
            uses.push({ node, access: a, entry });
            if (a.load) {
                if (!initialized.has(entry)) escapes = true;
            } else {
                analyze(node.at(-1), initialized, node, node.length - 1);
                initialized.add(entry);
            }
            return;
        }
        // Branches can skip stores before a block exit. A loop branch
        // targets its entry, so only fallthrough reaches the next statement.
        if (op === "block" || op === "then" || op === "else") initialized = new Set(initialized);
        for (let i = 1; i < node.length; i++)
            if (Array.isArray(node[i])) analyze(node[i], initialized, node, i);
    }
    const initialized = new Set();
    for (let i = start + 1; i < fn.length; i++) analyze(fn[i], initialized, fn, i);
    if (escapes || !pops.length || !fields.size) return;
    let end = 0;
    for (const offset of [...fields.keys()].sort((a, b) => a - b)) {
        if (offset < end) return;
        end = offset + fields.get(offset).bytes;
    }
    for (const entry of fields.values()) entry.slot = local(entry.type);
    for (const { node, access, entry } of uses) {
        const replacement = access.load ? read(entry.slot, access) : ["local.set", entry.slot, node.at(-1)];
        node.splice(0, node.length, ...replacement);
    }
    for (const call of calls) {
        expand(call, local);
        stats.replaced += call.outputs.length;
    }
    // Calls and inlined stack observers still need the original reservation.
    let observable = false;
    visit(fn, node => {
        if (node === push || pops.includes(node)) return false;
        if (node[0].startsWith("call") || (node[0].startsWith("global.") && node[1] === sp))
            observable = true;
    });
    if (!observable) {
        stats.removedFrames++;
        for (const node of [push, ...pops]) node.splice(0, node.length, "nop");
    }
    stats.privateFrames++;
    stats.inlined += calls.length;
    stats.fields += fields.size;
    stats.replaced += uses.length;
}

function scalarize(wat) {
    const memories = wat.match(/^ \(memory .*$/gm);
    if (memories?.length !== 1 || !/^ \(memory \$\d+ \d+( \d+)?\)$/.test(memories[0])) {
        throw new Error("Expected one unshared wasm32 memory");
    }
    const stats = { frames: 0, privateFrames: 0, removedFrames: 0, fields: 0, inlined: 0, replaced: 0 };
    const functions = functionsIn(wat);
    const sp = stackPointer(wat, functions);
    if (!sp) return { wat, stats };
    const writers = new Map();
    // Analyze callees first so a chain of small wrappers can collapse.
    // A recursive edge has no summary yet and stays an ordinary call.
    function process(record) {
        if (!record || record.seen) return;
        record.seen = true;
        const { fn } = record;
        visit(fn, node => {
            if (node[0] === "call") process(functions.get(node[1]));
        });
        const locals = [];
        function local(type) {
            const id = "$scalar" + locals.length;
            locals.push(["local", id, type]);
            return id;
        }
        promote(fn, sp, writers, local, stats);
        if (locals.length) {
            fn.splice(bodyStart(fn), 0, ...locals);
            record.changed = true;
        }
        const summary = writer(fn);
        if (summary) writers.set(fn[1], summary);
    }
    for (const record of functions.values()) process(record);
    let end = 0,
        output = "";
    for (const record of functions.values()) {
        if (!record.changed) continue;
        output += wat.slice(end, record.start) + " " + print(record.fn);
        end = record.end;
    }
    return { wat: output + wat.slice(end), stats };
}

export function scalarizeModule(source, dest) {
    const options = { encoding: "utf8", maxBuffer: 128 * 1024 * 1024 };
    const { wat, stats } = scalarize(execFileSync("wasm-dis", [source], options));

    if (!stats.privateFrames) {
        copyFileSync(source, dest);
        return stats;
    }
    const binary = execFileSync("wasm-as", ["-", ...features, "-o", "-"], {
        input: wat,
        maxBuffer: options.maxBuffer,
    });
    execFileSync(
        "wasm-opt",
        [
            "-",
            ...features,
            "--emit-target-features",
            "--simplify-locals",
            "--vacuum",
            "--coalesce-locals",
            "--remove-unused-module-elements",
            "-o",
            dest,
        ],
        { input: binary },
    );
    return stats;
}
