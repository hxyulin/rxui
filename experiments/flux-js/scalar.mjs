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

// Summarize one borrowed parameter at a time. A pointer can be forwarded
// through several small helpers, but every use must end in a typed access.
// Keep the original function for escaping callers and indirect calls.
function borrowed(fn, helpers, heap) {
    const start = bodyStart(fn);
    if (start < 0) return;
    let size = 0;
    visit(fn, n => {
        if (n[0].startsWith("return")) size = Infinity;
        size++;
    });
    if (size > 128) return;

    const params = new Map();
    for (let index = 2; fn[index]?.[0] === "param"; index++) {
        if (fn[index][2] !== "i32") continue;
        const ptr = fn[index][1],
            accesses = [],
            nested = [];
        let cost = size,
            release;
        function check(node) {
            if (cost > 128) return false;
            const [op, id] = node;
            if (op.startsWith("local.") && id === ptr) cost = Infinity;
            if (release) return;
            const drop = dropLayout(node, ptr, heap);
            if (drop && fn.includes(node)) {
                release = drop;
                return false;
            }
            const a = memory(node);
            if (a && a.ptr[0] === "local.get" && a.ptr[1] === ptr) {
                if (!a.load) {
                    // A conditional write cannot initialize a caller's field.
                    if (!fn.includes(node)) cost = Infinity;
                    visit(node.at(-1), check);
                }
                accesses.push({ node, access: a });
                return false;
            }
            const call = borrowCall(node, ptr, helpers);
            if (!call) return;
            cost += call.helper.release ? Infinity : call.helper.cost;
            for (let i = 2; i < node.length; i++) if (i !== call.helper.index) visit(node[i], check);
            if (cost > 128) return false;
            const first = accesses.length;
            for (const { access } of call.helper.accesses) {
                if (!access.load && !fn.includes(node)) cost = Infinity;
                accesses.push({ access: { ...access, offset: access.offset + call.offset } });
            }
            nested.push({ ...call, first });
            return false;
        }
        for (let i = start; i < fn.length && cost <= 128; i++) visit(fn[i], check);
        if (cost <= 128 && accesses.length) params.set(index, { fn, index, accesses, nested, cost, release });
    }
    if (params.size) helpers.set(fn[1], params);
}

function borrowCall(node, base, helpers) {
    if (node[0] !== "call") return;
    const params = helpers.get(node[1]);
    if (!params) return;
    for (const [index, helper] of params) {
        const offset = address(node[index], base);
        if (offset !== undefined) return { node, helper, offset };
    }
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

// Evaluate arguments once in order. Callee locals must be zeroed again
// when the call site executes on the next iteration of a caller's loop.
function instantiate(fn, call, local, { skip, replacements = new Map(), ids = new Map() } = {}) {
    const start = bodyStart(fn),
        init = [];
    for (let i = 2; i < start; i++) {
        const [kind, id, type] = fn[i];
        if (kind === "result" || i === skip || ids.has(id)) continue;
        const name = local(type);
        ids.set(id, name);
        init.push(["local.set", name, kind === "param" ? call[i] : [type + ".const", "0"]]);
    }
    function copy(expr) {
        if (!Array.isArray(expr)) return expr;
        if (replacements.has(expr)) return replacements.get(expr)(copy);
        const clone = expr.map(copy);
        if (clone[0].startsWith("local.")) clone[1] = ids.get(clone[1]);
        return clone;
    }
    return [...init, ...fn.slice(start).map(copy)];
}

function expand({ node, helper, slots }, local) {
    const { fn, index, accesses, nested } = helper;
    const replacements = new Map();
    if (helper.release) replacements.set(helper.release.node, () => ["nop"]);
    accesses.forEach(({ node, access }, i) => {
        if (node)
            replacements.set(node, copy =>
                access.load ? read(slots[i].slot, access) : ["local.set", slots[i].slot, copy(node.at(-1))],
            );
    });
    for (const call of nested) {
        replacements.set(call.node, copy => {
            const args = call.node.map((arg, i) => (i === call.helper.index ? null : copy(arg)));
            expand({ ...call, node: args, slots: slots.slice(call.first) }, local);
            return args;
        });
    }
    const body = instantiate(fn, node, local, { skip: index, replacements });
    const result = fn.find(n => n[0] === "result");
    node.splice(0, node.length, "block", ...(result ? [result] : []), ...body);
}

// A private Rust frame cannot alias existing pointers. Reject the whole
// frame if a derived address is stored, returned or passed to unknown code.
function promote(fn, sp, helpers, local, stats) {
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

        const call = borrowCall(node, base, helpers);
        if (call) {
            const { helper, offset } = call;
            if (helper.release) {
                escapes = true;
                return;
            }
            for (let i = 2; i < node.length; i++)
                if (i !== helper.index) analyze(node[i], initialized, node, i);
            const slots = helper.accesses.map(({ access }) => {
                const entry = field(offset + access.offset, access);
                if (access.load && !initialized.has(entry)) escapes = true;
                if (!access.load) initialized.add(entry);
                return entry;
            });
            calls.push({ ...call, slots });
            return;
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
        stats.replaced += call.slots.length;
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
    return { boxes, drops, dealloc, factories: new Map() };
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

// Prove the byte offsets of a short counted traversal. Only one back edge
// is allowed, with the increment in the branch condition itself. A select
// reads locals without changing the order or number of loop iterations.
function countedWords(body, index) {
    const loop = body[index],
        branch = loop.at(-1);
    if (loop[0] !== "loop" || branch[0] !== "br_if" || branch.length !== 3 || branch[1] !== loop[1]) return;
    const [comparison, update, limit] = branch[2];
    if (comparison !== "i32.ne" || update[0] !== "local.tee" || limit[0] !== "i32.const") return;
    const counter = update[1],
        bytes = Number(limit[1]);
    if (bytes < 8 || bytes > 32 || bytes % 4 || address(update[2], counter) !== 4) return;
    for (let j = index - 1; j >= 0; j--) {
        const [op, id, value] = body[j];
        if (op !== "local.set" || value[0] !== "i32.const") return;
        if (id !== counter) continue;
        if (value[1] !== "0") return;
        let safe = true;
        visit(loop, n => {
            if (n === branch) return false;
            if (n[0].startsWith("br") || (["local.set", "local.tee"].includes(n[0]) && n[1] === counter))
                safe = false;
        });
        if (safe) return { counter, bytes };
        return;
    }
}

function indexedRead(a, ptr, fields, range) {
    if (!range || !a.load || a.type !== "i32" || a.bytes !== 4 || a.ptr[0] !== "i32.add") return;
    const [, left, right] = a.ptr;
    if (
        left[0] !== "local.get" ||
        right[0] !== "local.get" ||
        ptr === range.counter ||
        ![left[1], right[1]].includes(ptr) ||
        ![left[1], right[1]].includes(range.counter)
    )
        return;
    const words = [];
    for (let i = 0; i < range.bytes; i += 4) {
        const field = fields.get(a.offset + i);
        if (field?.type !== "i32" || field.bytes !== 4) return;
        words.push(field);
    }
    return () =>
        words.reduce((value, word, i) => {
            const get = ["local.get", word.slot];
            return i === 0
                ? get
                : [
                      "select",
                      get,
                      value,
                      ["i32.eq", ["local.get", range.counter], ["i32.const", String(i * 4)]],
                  ];
        }, null);
}

function dropLayout(node, ptr, heap) {
    if (node[0] !== "call" || node[2]?.[0] !== "local.get" || node[2][1] !== ptr) return;
    const drop = node.length === 3 ? heap.drops.get(node[1]) : node;
    if (
        drop?.length === 5 &&
        heap.dealloc(drop[1]) &&
        drop[3][0] === "i32.const" &&
        drop[4][0] === "i32.const"
    )
        return { node, size: Number(drop[3][1]), align: Number(drop[4][1]) };
}

// Follow cheap factories that return a fresh allocation. The only transfer
// of ownership is the final result. Verify each consumer independently.
function binding(node) {
    // Only descend through the first evaluated operand. Hoisting argument
    // evaluation through a condition or a preceding side effect is unsafe.
    if (node[0] === "local.set" && node[2][0] === "call") return node;
    let expr = node[0] === "local.set" ? node[2] : node;
    for (let access; (access = memory(expr));) expr = access.ptr;
    if (expr[0] === "local.tee" && expr[2][0] === "call") return expr;
}

function factory(fn, heap) {
    const start = bodyStart(fn);
    if (start < 0 || !fn.some(n => n[0] === "result" && n[1] === "i32")) return;
    const first = fn[start],
        last = fn.at(-1);
    const forward = first === last && first[0] === "call";
    const bind = binding(first);
    if (
        !forward &&
        (!bind ||
            last[0] !== "local.get" ||
            last[1] !== bind[1] ||
            !fn.some(n => n[0] === "local" && n[1] === bind[1]))
    )
        return;
    const call = forward ? first : bind[2];
    const parent = heap.factories.get(call[1]);
    if (!parent && !heap.boxes.has(call[1])) return;
    let cost = parent?.cost ?? 0;
    visit(fn, n => {
        cost++;
        if (n[0].startsWith("return")) cost = Infinity;
    });
    if (cost <= 128) heap.factories.set(fn[1], { fn, forward, ptr: bind?.[1], cost });
}

// A local used as an argument can be reused for the returned pointer.
// Capture arguments before its new lifetime begins, then analyze the
// constructor's writes together with all later operations on that pointer.
function construct(call, ptr, heap, local) {
    const factory = heap.factories.get(call[1]);
    if (!factory) return { alloc: call, init: [], stores: [] };
    const { fn, forward } = factory;
    const ids = forward ? new Map() : new Map([[factory.ptr, ptr]]);
    const body = instantiate(fn, call, local, { ids });
    const init = body.splice(0, body.length - (fn.length - bodyStart(fn)));
    const bind = binding(body[0]);
    const result = construct(forward ? body[0] : bind[2], ptr, heap, local);
    result.init.unshift(...init);
    if (!forward) {
        body.pop();
        if (bind === body[0]) body.shift();
        else bind.splice(0, bind.length, "local.get", ptr);
        result.stores.push(...body);
    }
    return result;
}

// A successful call site can be scalarized even when the factory or a
// borrowing helper is also used elsewhere with escaping allocations.
function promoteBoxes(fn, heap, helpers, local, locals, stats) {
    if (!heap.boxes.size) return;
    const start = bodyStart(fn);
    if (start < 0) return;
    for (let i = start; i < fn.length; i++) {
        const first = fn[i];
        const bind = binding(first);
        // In consume(make(x), y) the first argument is evaluated before
        // all others. A synthetic name lets the same ownership proof apply.
        const direct = first[0] === "local.set" ? first[2] : first;
        const consumes =
            direct[0] === "call" &&
            direct[2]?.[0] === "call" &&
            (helpers.get(direct[1])?.get(2)?.release || heap.drops.has(direct[1]));
        const call = consumes ? direct[2] : bind?.[2];
        if (!call || (!heap.boxes.has(call[1]) && !heap.factories.has(call[1]))) continue;
        const ptr = consumes ? "$temporary" : bind[1];
        const checkpoint = locals.length;
        const { init, alloc, stores } = construct(call, ptr, heap, local);
        if (!heap.factories.has(call[1])) stats.boxCandidates++;
        else stats.factoryCalls++;
        if (consumes) {
            const consumer = structuredClone(first);
            const invocation = first === direct ? consumer : consumer[2];
            invocation[2] = ["local.get", ptr];
            stores.push(consumer);
        } else if (bind !== first) {
            const initial = structuredClone(first);
            const tee = binding(initial);
            tee.splice(0, tee.length, "local.get", ptr);
            stores.push(initial);
        }
        const size = promoteLifetime(
            [...stores, ...fn.slice(i + 1)],
            ptr,
            alloc,
            heap,
            helpers,
            local,
            stats,
        );
        if (!size) {
            locals.length = checkpoint;
            continue;
        }
        fn.splice(i, 1, ...init, ...stores);
        i += init.length + stores.length - 1;
        stats.elidedBoxes++;
        if (heap.factories.has(call[1])) stats.elidedFactoryCalls++;
        stats.boxBytes += size;
    }
}

function promoteLifetime(body, ptr, alloc, heap, helpers, local, stats) {
    if (alloc.slice(2).some(arg => arg[0] !== "i32.const")) return;
    const [align, size] = heap.boxes.get(alloc[1]).map(arg => {
        if (arg[0] === "i32.const") return Number(arg[1]);
        return Number(alloc[2 + Number(arg[1].slice(1))]?.[1]);
    });
    if (!(size > 0 && align > 0)) return;
    const fields = new Map(),
        uses = [],
        pairs = [],
        calls = [];
    let release,
        invalid = false,
        top,
        range;
    function slot(offset, a, direct) {
        const field = fields.get(offset);
        if (
            (!field && (a.load || !direct)) ||
            (field && (field.type !== a.type || field.bytes !== a.bytes)) ||
            offset + a.bytes > size
        )
            invalid = true;
        if (!field) fields.set(offset, { type: a.type, bytes: a.bytes });
        return fields.get(offset);
    }
    function check(node) {
        const [op, id] = node;
        if (op.startsWith("local.") && id === ptr) invalid = true;
        if (invalid || release) return;
        if (op.startsWith("return") || op === "unreachable") invalid = true;
        const call = borrowCall(node, ptr, helpers);
        if (call) {
            const { helper, offset } = call;
            for (let i = 2; i < node.length; i++) if (i !== helper.index) visit(node[i], check);
            const slots = helper.accesses.map(({ access }) =>
                slot(offset + access.offset, access, node === top),
            );
            if (helper.release) {
                const direct = node === top || (top[0] === "local.set" && top[1] !== ptr && top[2] === node);
                if (!direct || offset || helper.release.size !== size || helper.release.align !== align)
                    invalid = true;
                release = helper.release;
            }
            calls.push({ ...call, slots });
            return false;
        }
        const a = memory(node);
        if (!a) return;
        if (a.ptr[0] !== "local.get" || a.ptr[1] !== ptr) {
            const read = pairRead(a, ptr, fields) ?? indexedRead(a, ptr, fields, range);
            if (!read) return;
            pairs.push({ node, read });
            return false;
        }
        if (!a.load) visit(node.at(-1), check);
        uses.push({ node, access: a, entry: slot(a.offset, a, node === top) });
        return false;
    }
    for (let i = 0; i < body.length; i++) {
        const node = body[i];
        top = node;
        range = node[0] === "loop" ? countedWords(body, i) : undefined;
        const drop = dropLayout(node, ptr, heap);
        if (!release && drop && drop.size === size && drop.align === align) {
            release = drop;
            continue;
        }
        visit(node, check);
        if (invalid) return;
    }
    if (!release || !fields.size || !replaceFields(fields, uses, local)) return;
    for (const { node, read } of pairs) node.splice(0, node.length, ...read());
    for (const call of calls) expand(call, local);
    stats.inlined += calls.length;
    if (body.includes(release.node)) release.node.splice(0, release.node.length, "nop");
    return size;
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
        factoryCalls: 0,
        elidedFactoryCalls: 0,
        elidedBoxes: 0,
        boxBytes: 0,
    };
    const functions = functionsIn(wat);
    const sp = stackPointer(wat, functions);
    const heap = heapCalls(wat, functions, symbols);
    if (!sp && !heap.boxes.size) return { wat, stats };
    const helpers = new Map();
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
        promoteBoxes(fn, heap, helpers, local, locals, stats);
        if (sp) promote(fn, sp, helpers, local, stats);
        if (locals.length) {
            fn.splice(bodyStart(fn), 0, ...locals);
            record.changed = true;
        }
        borrowed(fn, helpers, heap);
        factory(fn, heap);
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
