// A read subscribes the current binding. An action can write many fields,
// but each affected binding runs only once, with the final values.
import { checked, editEvents, state, submitKey, text } from "../../crates/rxui-core/src/dom/host.js";
import { fieldError } from "./runtime.mjs";

export function reactive(initial) {
    const fields = new Map();
    const vectors = new WeakMap();
    const pending = new Set();
    const arrays = new WeakMap();
    let active;

    function read(key) {
        if (!active) return;
        const readers = Array.isArray(key) ? vectors : fields;
        if (!readers.has(key)) readers.set(key, new Set());
        const set = readers.get(key);
        set.add(active);
        active.sources.add(set);
    }
    function write(target, key, value) {
        if (active) throw new Error("a view binding cannot edit its model");
        if (Object.is(target[key], value)) return true;
        target[key] = value;
        const readers = Array.isArray(target) ? vectors.get(target) : fields.get(key);
        for (const effect of readers ?? []) pending.add(effect);
        return true;
    }
    const model = new Proxy(initial, {
        get(target, key) {
            read(key);
            const value = target[key];
            if (!Array.isArray(value)) return value;
            // Vector methods update indices and length in place.
            read(value);
            if (!arrays.has(value))
                arrays.set(
                    value,
                    new Proxy(value, {
                        set: write,
                        deleteProperty(target, key) {
                            if (active) throw new Error("a view binding cannot edit its model");
                            return Reflect.deleteProperty(target, key);
                        },
                    }),
                );
            return arrays.get(value);
        },
        set: write,
    });

    function watch(render) {
        function unsubscribe() {
            for (const set of effect.sources) set.delete(effect);
            effect.sources.clear();
        }
        function effect() {
            unsubscribe();
            active = effect;
            try {
                render(model);
            } catch (error) {
                unsubscribe();
                throw error;
            } finally {
                active = null;
            }
        }
        effect.sources = new Set();
        effect();
    }
    function run(action, ...args) {
        try {
            action(model, ...args);
        } finally {
            const effects = [...pending];
            pending.clear();
            for (const effect of effects) effect();
        }
    }
    return { watch, run };
}

export function mount(initial, bindings) {
    const { watch, run } = reactive(initial);
    const root = document.querySelector(".rx-root");
    const nodes = new Map(
        Array.from(root.querySelectorAll("[data-bind]"), el => [el, bindings[el.dataset.bind]]),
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
