// A component owns its element until the enclosing part is disposed. Hooks
// run after layout properties have been applied and outside the build reader.
import { commitEdit, rememberEdit } from "../../crates/rxui-core/src/dom/host.js";

export function hosts(root, components) {
    const handles = new WeakMap();
    const editors = new Map();
    root.page.dispatch = (id, action, value, start, end) => {
        if (action === "edit") editors.get(id)?.edit(start, end, value);
    };
    return {
        remember(input) {
            if (editors.has(input.rxId)) rememberEdit(input);
        },
        commit(input, event) {
            if (!editors.has(input.rxId)) return false;
            commitEdit(input, event, root.page.dispatch);
            return true;
        },
        send(handle, action, args) {
            const component = handles.get(handle);
            if (!component) throw new Error("component is not mounted");
            component.command(action, ...args);
        },
        attach(el, handle, name, emit, scope) {
            if (!Object.hasOwn(components, name) || typeof components[name] !== "function")
                throw new Error("missing host component " + name);
            const controller = new AbortController();
            const { signal } = controller;
            let instance;
            scope.push(() => {
                controller.abort();
                if (!instance) return;
                editors.delete(el.rxId);
                handles.delete(handle);
                if (el.frame) root.page.resize.unobserve(el.frame);
                instance.destroy?.();
            });
            queueMicrotask(() => {
                if (signal.aborted || !el.isConnected) return;
                if (handles.has(handle)) throw new Error("component handle is already mounted");
                instance = components[name](
                    el,
                    (key, value = "") => {
                        const notify = () => {
                            if (!signal.aborted && el.isConnected) emit(key, String(value));
                        };
                        // A constructor can publish before its handle is registered.
                        if (instance) notify();
                        else queueMicrotask(notify);
                    },
                    signal,
                );
                handles.set(handle, instance);
                if (instance.edit) {
                    editors.set(el.rxId, instance);
                    el.dataset.edit = "";
                }
                instance.start?.();
            });
        },
    };
}
