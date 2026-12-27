// A read subscribes the current binding. An action can write many fields,
// but each affected binding runs only once, with the final values.
import {
    checked,
    editEvents,
    position,
    set,
    state,
    submitKey,
    text,
} from "../../crates/rxui-core/src/dom/host.js";
import { fieldError } from "./runtime.mjs";

export function reactive(initial) {
    // Index subscriptions by object identity and property. Indexing by property
    // alone conflates, for example, every item's "done" field in every list.
    const subscriptions = new WeakMap();
    const proxies = new WeakMap();
    const raw = new WeakMap();
    const pending = new Set();
    let active;
    let next = 0;

    function read(target, key) {
        if (!active) return;
        let keys = subscriptions.get(target);
        if (!keys) subscriptions.set(target, (keys = new Map()));
        let readers = keys.get(key);
        if (!readers) keys.set(key, (readers = new Set()));
        readers.add(active);
        active.sources.add(readers);
    }
    function changed(target, key) {
        for (const f of subscriptions.get(target)?.get(key) ?? []) pending.add(f);
    }
    function writing() {
        if (active) throw new Error("a view binding cannot edit its model");
    }
    const handler = {
        get(target, key) {
            read(target, key);
            return observe(target[key]);
        },
        has(target, key) {
            read(target, key);
            return key in target;
        },
        set(target, key, value) {
            writing();
            // Array moves may write a previously read proxy back into its array.
            value = raw.get(value) ?? value;
            if (Object.hasOwn(target, key) && Object.is(target[key], value)) return true;
            const length = Array.isArray(target) && target.length;
            target[key] = value;
            changed(target, key);
            if (length !== false && target.length !== length) {
                // push writes the new slot before setting length. Conversely, a
                // truncation removes slots without calling deleteProperty.
                changed(target, "length");
                if (target.length < length) {
                    for (const i of subscriptions.get(target)?.keys() ?? []) {
                        if (typeof i === "string" && +i >= target.length && +i < length) changed(target, i);
                    }
                }
            }
            return true;
        },
        deleteProperty(target, key) {
            writing();
            if (!Object.hasOwn(target, key)) return true;
            if (!Reflect.deleteProperty(target, key)) return false;
            changed(target, key);
            return true;
        },
    };
    // Map and Set require their real receiver. Rust keys are primitives.
    // A lookup tracks one key, iteration tracks the whole collection.
    function collection(target, key, proxy) {
        const all = Symbol.iterator;
        if (key === "get" || key === "has")
            return k => {
                read(target, k);
                return observe(target[key](k));
            };
        if (key === "set" || key === "add" || key === "delete" || key === "clear")
            return (k, value) => {
                writing();
                value = raw.get(value) ?? value;
                if (key === "clear") {
                    for (const k of target.keys()) changed(target, k);
                    if (target.size) changed(target, all);
                    return target.clear();
                }
                const had = target.has(k);
                if (key === "delete" && !had) return false;
                if (had && (key === "add" || (key === "set" && Object.is(target.get(k), value))))
                    return proxy;
                target[key](k, value);
                changed(target, k);
                changed(target, all);
                return key === "delete" ? true : proxy;
            };
        read(target, all);
        if (key === "size") return target.size;
        if (key === "keys" || key === "values" || key === "entries" || key === all)
            return function* () {
                for (const x of target[key]()) yield observe(x);
            };
        return target[key];
    }
    function observe(value) {
        if (!value || typeof value !== "object" || raw.has(value)) return value;
        if (!proxies.has(value)) {
            const isCollection =
                (typeof RX_MAPS === "undefined" || RX_MAPS) && (value instanceof Map || value instanceof Set);
            const proxy = new Proxy(value, isCollection ? { get: collection } : handler);
            proxies.set(value, proxy);
            raw.set(proxy, value);
        }
        return proxies.get(value);
    }
    const model = observe(typeof initial === "function" ? initial(observe) : initial);
    function watch(render) {
        function unsubscribe() {
            for (const set of effect.sources) set.delete(effect);
            effect.sources.clear();
        }
        function effect() {
            if (effect.stopped) return;
            unsubscribe();
            const previous = active;
            active = effect;
            try {
                render(model);
            } catch (error) {
                unsubscribe();
                throw error;
            } finally {
                active = previous;
            }
        }
        effect.order = next++;
        effect.sources = new Set();
        effect();
        return () => {
            effect.stopped = true;
            unsubscribe();
        };
    }
    function run(action, ...args) {
        writing();
        try {
            action(model, ...args);
        } finally {
            // Run structural parents first, even if an action wrote a child's
            // dependency first. Disposed descendants must not read removed rows.
            const effects = [...pending].sort((a, b) => a.order - b.order);
            pending.clear();
            for (const effect of effects) effect();
        }
    }
    return { watch, run };
}

// Each list owns its keys. Move surviving nodes without recreating their
// bindings. Reject duplicate keys before changing the DOM.
export function keyed(create, place = position) {
    const rows = new Map();
    return (keys, update) => {
        const wanted = new Set(keys);
        if (wanted.size !== keys.length) throw new Error("duplicate row key");
        for (const [key, entry] of rows) {
            if (wanted.has(key)) continue;
            entry.dispose?.();
            entry.row.remove();
            rows.delete(key);
        }
        keys.forEach((key, index) => {
            if (!rows.has(key)) rows.set(key, create(key));
            const entry = rows.get(key);
            place(entry.row, index, index, 0, keys.length, false);
            update(entry, index);
        });
    };
}

// One effect reads the keys and all row properties. A removed key therefore
// leaves no subscribers or event targets in the mount.
function repeated(group, bindings, run) {
    const sample = group.firstElementChild;
    sample.remove();
    let record = 0;
    function create(key) {
        const row = sample.cloneNode(true);
        row.dataset.record = record++;
        const fields = [];
        for (const el of row.querySelectorAll("[data-bind]")) {
            const b = bindings[el.dataset.bind];
            if (b.row_click) {
                el.onclick = () => {
                    if (row.isConnected) run(b.row_click, key);
                };
            }
            if (b.row_text) fields.push(model => text(el, b.row_text(model, key)));
            if (b.row_label) set(el, "aria-label", b.row_label(key));
        }
        group.append(row);
        return { row, fields };
    }
    const reconcile = keyed(create);
    return (model, keys) =>
        reconcile(keys, ({ fields }) => {
            for (const render of fields) render(model);
        });
}

export function mount(initial, bindings) {
    const { watch, run } = reactive(initial);
    const root = document.querySelector(".rx-root");
    const nodes = new Map(
        [...root.querySelectorAll("[data-bind]")]
            .filter(el => !el.closest("[data-record]"))
            .map(el => [el, bindings[el.dataset.bind]]),
    );
    const template = document.querySelector("#error");
    // Resolve ancestors before any conditional subtree is detached.
    const effects = [];
    for (const [el, b] of nodes) {
        const guards = [];
        for (let p = el.parentElement; p; p = p.parentElement) {
            if (nodes.get(p)?.when) guards.unshift(nodes.get(p).when);
        }
        function bind(read, apply) {
            if (!read) return;
            effects.push(model => {
                if (guards.every(show => show(model))) apply(read(model));
            });
        }
        if (b.each) {
            const render = repeated(el, bindings, run);
            effects.push(model => render(model, guards.every(show => show(model)) ? b.each(model) : []));
        }
        if (b.when) {
            const children = [...el.childNodes];
            bind(b.when, visible => {
                if (visible !== el.hasChildNodes()) el.replaceChildren(...(visible ? children : []));
            });
        }
        bind(b.text, value => text(el, value));
        if (b.checked) {
            el.box = el.querySelector('input[type="checkbox"]');
            bind(b.checked, value => checked(el, (el.model = value), false));
            el.box.onchange = () => {
                run(b.toggle, el.box.checked);
                checked(el, el.model, false);
            };
        }
        if (b.error) bind(b.error, fieldError(el, template));
        if (b.disabled) {
            const opacity = Number(el.style.opacity || 1);
            bind(b.disabled, off => state(el, off, false, off ? opacity : 1));
        }
        if (b.click) el.onclick = () => run(b.click);
    }
    effects.forEach(watch);
    root.hidden = false;
    const listen = (type, handler) => root.addEventListener(type, handler);
    editEvents(listen, el => {
        const edit = nodes.get(el)?.edit;
        if (!edit || el.value === el.model) return;
        run(edit, el.value.toWellFormed());
        if (el.value !== el.model) text(el, el.model);
    });
    listen("keydown", e =>
        submitKey(e, el => {
            const action = nodes.get(el)?.submit;
            if (!action) return false;
            run(action);
            return true;
        }),
    );
}
