// The builder and all callbacks come from the same compiled Rust module.
// Each part owns the bindings it creates, including nested parts.
import {
    create,
    dimension,
    editEvents,
    row,
    set,
    submitKey,
    text,
} from "../../crates/rxui-core/src/dom/host.js";
import { keyed, reactive } from "./reactive.mjs";

export function mountApp(initial, build, styles) {
    const root = document.querySelector(".rx-root");
    const { watch, run } = reactive(initial);
    let nextId = 0;

    function render(parent, fill, model, scope) {
        let el;
        function style(name) {
            const [css, level] = styles[name];
            el.style.cssText += ";" + css;
            if (level) {
                set(el, "role", "heading");
                set(el, "aria-level", level);
            }
        }
        const ui = {
            view: model,
            node(kind, title) {
                if (kind === "enter") {
                    parent = el;
                } else if (kind === "exit") {
                    el = parent;
                    parent = el.parentElement;
                } else {
                    el = create(parent, nextId++, kind);
                    style(kind);
                    if (title) text(el, title);
                }
            },
            prop(name, value) {
                if (name === "style") style(value);
                else if (name === "align") el.style.alignItems = value;
                else set(el, name, value);
            },
            number(name, value) {
                if (name === "padding" || name === "gap") el.style[name] = value + "px";
                else
                    dimension(
                        el,
                        +name.endsWith("height"),
                        name.startsWith("fill") ? 2 : 1,
                        value,
                        0,
                        Infinity,
                        0,
                    );
            },
            event(kind, action) {
                const target = el;
                if (kind === "click") {
                    target.dataset.click = "";
                    target.onclick = () => {
                        if (target.isConnected) run(action);
                    };
                } else target.rxSubmit = action;
            },
            field(source) {
                const input = el;
                input.dataset.edit = "";
                input.rxEdit = () => {
                    source.value = input.value.toWellFormed();
                };
                scope.push(watch(() => text(input, source.value)));
            },
            read(kind, read) {
                const target = el;
                scope.push(
                    watch(v => {
                        const value = read(v);
                        if (kind === "text") text(target, value);
                        else set(target, kind, value);
                    }),
                );
            },
            each(source, template) {
                const group = el;
                const reconcile = keyed(() => ({ row: row(group, nextId++) }));
                scope.push(
                    watch(v => {
                        const items = source.value;
                        reconcile(
                            items.map(item => template.key(item)),
                            (entry, index) => {
                                const item = items[index];
                                if (entry.dispose && Object.is(entry.item, item)) return;
                                entry.dispose?.();
                                entry.row.replaceChildren();
                                entry.item = item;
                                const children = [];
                                entry.dispose = () => {
                                    for (const dispose of children) dispose();
                                };
                                // A replacement with the same key keeps its wrapper, but
                                // every part needs the new record and event captures.
                                render(
                                    entry.row,
                                    (_, rowUi) => {
                                        for (const part of template.parts) {
                                            rowUi.node("group", "");
                                            rowUi.region(
                                                () => true,
                                                (model, ui) => part(model, item, ui),
                                            );
                                        }
                                    },
                                    v,
                                    children,
                                );
                            },
                        );
                    }),
                    () => reconcile([]),
                );
            },
            region(show, content) {
                const group = el;
                let stop;
                let children = [];
                function clear() {
                    for (const dispose of children) dispose();
                    children = [];
                    group.replaceChildren();
                }
                function close() {
                    stop?.();
                    stop = undefined;
                    clear();
                }
                scope.push(
                    watch(v => {
                        if (show(v)) {
                            stop ??= watch(current => {
                                clear();
                                render(group, content, current, children);
                            });
                        } else close();
                    }),
                    close,
                );
            },
        };
        fill(model, ui);
    }

    // As in RXUI, build runs once. Only registered bindings read again.
    const once = watch(model => render(root, build, model, []));
    once();
    const listen = (type, handler) => root.addEventListener(type, handler);
    editEvents(listen, input => {
        if (input.rxEdit && input.value !== input.model) run(input.rxEdit);
    });
    listen("keydown", event =>
        submitKey(event, input => {
            if (!input.rxSubmit) return false;
            run(input.rxSubmit);
            return true;
        }),
    );
}
