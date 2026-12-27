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
    if (!replaceFields(fields, uses, local)) return;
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

function replaceFields(fields, uses, local) {
    let end = 0;
    for (const offset of [...fields.keys()].sort((a, b) => a - b)) {
        if (offset < end) return false;
        end = offset + fields.get(offset).bytes;
    }
    for (const entry of fields.values()) entry.slot = local(entry.type);
    for (const { node, access, entry } of uses) {
        const replacement = access.load ? read(entry.slot, access) : ["local.set", entry.slot, node.at(-1)];
        node.splice(0, node.length, ...replacement);
    }
    return true;
}

// Binaryen prints the Rust function map just before discarding names. Its
// indices include imports, while wasm-dis numbers defined functions from 0.
function heapCalls(wat, functions, symbols) {
    const imports = [...wat.matchAll(/^ \(import .* \(func /gm)].length;
    const names = new Map();
    for (const [, index, name] of symbols.matchAll(/^(\d+):(.+)$/gm)) {
        names.set("$" + (Number(index) - imports), name);
    }
    const boxes = new Map(),
        drops = new Map();
    const dealloc = id =>
        /^(?:__rustc\[[\da-f]+\]::__rust_dealloc|_RNvCs\w+_7___rustc14___rust_dealloc)$/.test(names.get(id));
    for (const [id, name] of names) {
        const fn = functions.get(id)?.fn;
        if (!fn) continue;
        if (
            /^(?:alloc\[[\da-f]+\]::boxed::box_new_uninit|_RNvNtCs\w+_5alloc5boxed14box_new_uninit(?:_\d+)?)$/.test(
                name,
            )
        ) {
            const layout = boxLayout(fn, names);
            if (layout) boxes.set(id, layout);
        }
        // A destructor may have arbitrary effects. Accept a forwarding
        // wrapper only if its entire body is the release of this pointer.
        const call = fn[3];
        if (
            fn.length === 4 &&
            fn[2][0] === "param" &&
            call[0] === "call" &&
            dealloc(call[1]) &&
            call[2]?.[0] === "local.get" &&
            call[2][1] === fn[2][1]
        )
            drops.set(id, call);
    }
    return { boxes, drops, dealloc };
}

// The infallible helper passes (align, size) to handle_alloc_error. This
// survives specialization even when one or both parameters disappear.
function boxLayout(fn, names) {
    const check = fn.at(-2),
        result = fn.at(-1);
    const body = fn.slice(bodyStart(fn), -2);
    if (
        body.length &&
        !(
            body.length === 1 &&
            body[0].length === 2 &&
            body[0][0] === "call" &&
            /::__rust_no_alloc_shim_is_unstable_v2$/.test(names.get(body[0][1]))
        )
    )
        return;
    if (check[0] !== "if" || check.length !== 3 || check[1][0] !== "i32.eqz") return;
    const tee = check[1][1],
        failure = check[2][1];
    if (
        tee[0] !== "local.tee" ||
        tee[2][0] !== "call" ||
        result[0] !== "local.get" ||
        tee[1] !== result[1] ||
        check[2].length !== 3 ||
        check[2][2][0] !== "unreachable" ||
        failure[0] !== "call" ||
        failure.length !== 4 ||
        !/^(?:alloc\[[\da-f]+\]::alloc::|_RNvNtCs\w+_5alloc5alloc18)handle_alloc_error$/.test(
            names.get(failure[1]),
        )
    )
        return;
    const target = names.get(tee[2][1]);
    if (
        !/^(?:__rustc\[[\da-f]+\]::__rust_alloc|_RNvCs\w+_7___rustc12___rust_alloc|_RNv\w+_8dlmalloc8dlmalloc\w+6mallocCs\w+_3std|_RNv\w+_5alloc5allocNtB5_6Global18alloc_impl_runtime(?:_\d+)?)$/.test(
            target,
        )
    )
        return;
    const layout = failure.slice(2);
    const simple = arg =>
        arg[0] === "i32.const" ||
        (arg[0] === "local.get" && fn[2 + Number(arg[1].slice(1))]?.[0] === "param" && arg[1] !== tee[1]);
    if (layout.every(simple) && tee[2].slice(2).every(simple)) return layout;
}

// LLVM may pack two adjacent u32s into one i64 store. A masked index can
// only select the low or high word. No address or dynamic lookup is needed.
function pairRead(a, ptr, fields) {
    const [add, base, shift] = a.ptr;
    if (
        !a.load ||
        a.type !== "i32" ||
        a.bytes !== 4 ||
        add !== "i32.add" ||
        base[0] !== "local.get" ||
        base[1] !== ptr ||
        shift[0] !== "i32.shl" ||
        shift[2][0] !== "i32.const" ||
        shift[2][1] !== "2"
    )
        return;
    const bit = shift[1];
    if (
        bit[0] !== "i32.and" ||
        bit[1][0] !== "local.get" ||
        bit[1][1] === ptr ||
        bit[2][0] !== "i32.const" ||
        bit[2][1] !== "1"
    )
        return;
    const lo = fields.get(a.offset),
        hi = fields.get(a.offset + 4);
    if (lo?.bytes === 8) {
        return () => [
            "i32.wrap_i64",
            ["i64.shr_u", ["local.get", lo.slot], ["i64.extend_i32_u", ["i32.shl", bit, ["i32.const", "5"]]]],
        ];
    }
    if (lo?.bytes === 4 && lo.type === "i32" && hi?.bytes === 4 && hi.type === "i32") {
        return () => ["select", ["local.get", hi.slot], ["local.get", lo.slot], bit];
    }
}

// One allocation and one matching drop at function scope. Only direct
// stores establish initialization. Branches can update initialized slots.
// Reject aliases and uses of the address outside its lifetime.
function promoteBoxes(fn, heap, local, stats) {
    if (!heap.boxes.size) return;
    const start = bodyStart(fn);
    if (start < 0) return;
    for (let i = start; i < fn.length; i++) {
        const first = fn[i],
            access = memory(first);
        const bind = first[0] === "local.set" ? first : access && !access.load && access.ptr;
        if (!bind || (bind !== first && bind[0] !== "local.tee")) continue;
        const [, ptr, alloc] = bind;
        if (alloc[0] !== "call" || !heap.boxes.has(alloc[1])) continue;
        stats.boxCandidates++;
        if (alloc.slice(2).some(arg => arg[0] !== "i32.const")) continue;
        const [align, size] = heap.boxes.get(alloc[1]).map(arg => {
            if (arg[0] === "i32.const") return Number(arg[1]);
            return Number(alloc[2 + Number(arg[1].slice(1))]?.[1]);
        });
        if (!(size > 0 && align > 0)) continue;
        const fields = new Map(),
            uses = [],
            pairs = [];
        let release,
            invalid = false,
            live = false;
        function check(node) {
            const [op, id] = node;
            if (op.startsWith("local.") && id === ptr) invalid = true;
            if (invalid || !live) return;
            if (op.startsWith("return") || op === "unreachable") invalid = true;
            const a = memory(node);
            if (!a) return;
            if (a.ptr !== bind && !(a.ptr[0] === "local.get" && a.ptr[1] === ptr)) {
                const read = pairRead(a, ptr, fields);
                if (!read) return;
                pairs.push({ node, read });
                return false;
            }
            if (!a.load) visit(node.at(-1), check);
            const field = fields.get(a.offset);
            if (
                (!field && (a.load || !fn.includes(node))) ||
                (field && (field.type !== a.type || field.bytes !== a.bytes)) ||
                a.offset + a.bytes > size
            )
                invalid = true;
            if (!field) fields.set(a.offset, { type: a.type, bytes: a.bytes });
            uses.push({ node, access: a, entry: fields.get(a.offset) });
            return false;
        }
        for (let j = start; j < fn.length && !invalid; j++) {
            const node = fn[j];
            if (j === i) {
                live = true;
                if (bind === first) continue;
            }
            if (live && node[0] === "call" && node[2]?.[0] === "local.get" && node[2][1] === ptr) {
                const drop = node.length === 3 ? heap.drops.get(node[1]) : node;
                if (
                    drop?.length === 5 &&
                    heap.dealloc(drop[1]) &&
                    drop[3][0] === "i32.const" &&
                    Number(drop[3][1]) === size &&
                    drop[4][0] === "i32.const" &&
                    Number(drop[4][1]) === align
                ) {
                    release = node;
                    live = false;
                    continue;
                }
            }
            visit(node, check);
        }
        if (invalid || !release || !fields.size || !replaceFields(fields, uses, local)) continue;
        for (const { node, read } of pairs) node.splice(0, node.length, ...read());
        if (bind === first) first.splice(0, first.length, "nop");
        release.splice(0, release.length, "nop");
        stats.elidedBoxes++;
        stats.boxBytes += size;
    }
}

function scalarize(wat, symbols) {
    const memories = wat.match(/^ \(memory .*$/gm);
    if (memories?.length !== 1 || !/^ \(memory \$\d+ \d+( \d+)?\)$/.test(memories[0])) {
        throw new Error("Expected one unshared wasm32 memory");
    }
    const stats = {
        frames: 0,
        privateFrames: 0,
        removedFrames: 0,
        fields: 0,
        inlined: 0,
        replaced: 0,
        boxCandidates: 0,
        elidedBoxes: 0,
        boxBytes: 0,
    };
    const functions = functionsIn(wat);
    const sp = stackPointer(wat, functions);
    const heap = heapCalls(wat, functions, symbols);
    if (!sp && !heap.boxes.size) return { wat, stats };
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
        promoteBoxes(fn, heap, local, stats);
        if (sp) promote(fn, sp, writers, local, stats);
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

export function scalarizeModule(source, dest, symbols = "") {
    const options = { encoding: "utf8", maxBuffer: 128 * 1024 * 1024 };
    const { wat, stats } = scalarize(execFileSync("wasm-dis", [source], options), symbols);

    if (!stats.privateFrames && !stats.elidedBoxes) {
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
