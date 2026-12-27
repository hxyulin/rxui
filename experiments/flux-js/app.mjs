// The builder and all callbacks come from the same compiled Rust module.
// Each part owns the bindings it creates, including nested parts.
import {
    create,
    dimension,
    editEvents,
    checked,
    connect,
    font,
    modal,
    state,
    set,
    submitKey,
    text,
} from "../../crates/rxui-core/src/dom/host.js";
import { paint } from "./canvas.mjs";
import { hosts } from "./hosts.mjs";
import { rows } from "./rows.mjs";
import { fieldError } from "./runtime.mjs";
import { pick, download } from "../../crates/rxui-core/src/dom/files.js";
import { reactive } from "./reactive.mjs";

// Bun defines RX_* from the reachable builder calls. When the host is
// imported directly (for example by the component tests), enable all controls.
export function mountApp(initial, build, styles, components) {
    const root = document.querySelector(".rx-root");
    if (typeof RX_LIST === "undefined" || RX_LIST || RX_ATTACH)
        root.page = {
            resize: new ResizeObserver(entries => {
                for (const { target } of entries) if (target.isConnected) target.rxViewport?.();
            }),
        };
    const adapters =
        (typeof RX_ATTACH === "undefined" || RX_ATTACH) && components ? hosts(root, components) : null;
    const { watch: track, run: mutate } = reactive(
        build
            ? initial
            : observe => {
                  const { rx_init, rx_build } = initial(
                      observe,
                      typeof RX_FILES === "undefined" || RX_FILES ? download : null,
                      adapters?.send,
                  );
                  build = rx_build;
                  return rx_init();
              },
    );
    const targets = typeof RX_REFS === "undefined" || RX_REFS ? new WeakMap() : null;
    let nextId = 0;
    const lifetime = [];
    const controller = new AbortController();
    const { signal } = controller;

    // A control uses a separate model for its events and readers, while its
    // root element is still the target of modifiers chained after ui.add().
    function render(parent, fill, model, scope, onRoot) {
        const container = parent;
        function selected(node) {
            el = node;
            if (parent === container) onRoot?.(node);
        }
        const watch = fn => track(() => fn(model));
        const run = (fn, ...args) => mutate(() => fn(model, ...args));
        const cx =
            typeof RX_FILES === "undefined" || RX_FILES
                ? {
                      pick(accept, done) {
                          pick(accept, (name, text, failed) => {
                              if (root.isConnected && !signal.aborted)
                                  run(
                                      done,
                                      failed
                                          ? [1, "Could not read the file as UTF-8."]
                                          : [0, name ? { name, text } : null],
                                      cx,
                                  );
                          });
                      },
                  }
                : {};

        if (typeof RX_REFS === "undefined" || RX_REFS)
            cx.request = (action, target) => {
                // An action can focus an element its own writes create.
                queueMicrotask(() => {
                    if (signal.aborted) return;
                    if (action === "blur") {
                        if (root.contains(document.activeElement)) document.activeElement.blur();
                        return;
                    }
                    const node = targets.get(target);
                    if (!node?.isConnected) return;
                    if (action === "focus") (node.box ?? node).focus();
                    else node.scrollIntoView({ block: "nearest", inline: "nearest" });
                });
            };
        let el;
        function style(name) {
            if (
                (typeof RX_ICONS === "undefined" || RX_ICONS) &&
                name === "primary" &&
                el.dataset.icon !== undefined
            )
                name = "icon-primary";
            const [css, level] = styles[name];
            if ((typeof RX_ICONS === "undefined" || RX_ICONS) && name === "icon-button")
                el.style.cssText = css;
            else el.style.cssText += ";" + css;
            if (level) {
                set(el, "role", "heading");
                set(el, "aria-level", level);
            }
        }
        const ui = {
            view: model,
            reference(target) {
                if (typeof RX_REFS === "undefined" || RX_REFS) {
                    const node = el;
                    targets.set(target, node);
                    scope.push(() => {
                        if (targets.get(target) === node) targets.delete(target);
                    });
                }
            },
            paint(draw) {
                if (typeof RX_CANVAS === "undefined" || RX_CANVAS) scope.push(paint(el, watch, draw));
            },
            hook(leaving, action) {
                if (typeof RX_HOOK === "undefined" || RX_HOOK) {
                    // Effects must finish mounting or disposing the subtree before
                    // a lifecycle callback can safely change its model.
                    let mounted = false,
                        disposed = false;
                    queueMicrotask(() => {
                        if (disposed) return;
                        mounted = true;
                        // Let the host components finish attaching first.
                        if (!leaving)
                            queueMicrotask(() => {
                                if (!disposed) run(action, cx);
                            });
                    });
                    scope.push(() => {
                        disposed = true;
                        if (leaving && mounted) queueMicrotask(() => run(action, cx));
                    });
                }
            },
            attach(slot, name, action) {
                if (typeof RX_ATTACH === "undefined" || RX_ATTACH)
                    adapters.attach(el, slot, name, (key, value) => run(action, key, value, cx), scope);
            },
            child(value) {
                return render(parent, null, value, scope, selected);
            },
            node(kind, title) {
                if (kind === "enter") {
                    parent = el;
                } else if (kind === "exit") {
                    el = parent;
                    parent = el.parentElement;
                } else {
                    if ((typeof RX_FIELD === "undefined" || RX_FIELD) && kind === "field") {
                        ui.node("column", "");
                        el.style.gap = "4px";
                        const caption = create(el, nextId++, "label");
                        caption.style.cssText = styles.field[0];
                        text(caption, title);
                        return;
                    }
                    selected(create(parent, nextId++, kind));
                    style(kind === "list" ? "scroll" : kind);
                    if (kind === "spacer" && parent.dataset.rx === "row") {
                        el.style.width = "";
                        el.style.height = "100%";
                    }
                    if (kind === "input" || kind === "textarea") el.placeholder = "";
                    if ((typeof RX_CHECK === "undefined" || RX_CHECK) && kind === "checkbox") {
                        el.style.alignSelf = parent.style.alignItems || "start";
                        const label = create(el, nextId++, "label");
                        label.style.cssText = styles.label[0];
                        text(label, title);
                    } else if (title) text(el, title);
                }
            },
            prop(name, value) {
                if (name === "style") {
                    if ((typeof RX_ICONS === "undefined" || RX_ICONS) && value === "icon-button")
                        el.dataset.icon = "";
                    if (value === "quiet") el.dataset.quiet = "";
                    style(value);
                } else if ((typeof RX_BACKGROUND === "undefined" || RX_BACKGROUND) && name === "background") {
                    el.style.setProperty("--rx-bg", styles.palette[value]);
                } else if (name === "align") el.style.alignItems = value;
                else if (name === "justify") el.style.justifyContent = value;
                else if ((typeof RX_COLOR === "undefined" || RX_COLOR) && name === "color") {
                    el.style.color = styles.palette[value];
                } else if ((typeof RX_ICON === "undefined" || RX_ICON) && name === "icon") {
                    el.dataset.leading = "";
                    el.style.setProperty("--leading", styles[value][0]);
                    el.style.setProperty("--rx-size", styles[value][1]);
                } else if (name === "wrap") {
                    el.style.whiteSpace = "pre-wrap";
                    el.style.overflowWrap = "anywhere";
                } else if ((typeof RX_MONO === "undefined" || RX_MONO) && name === "font")
                    font(el, 13, 400, 18, false, false, true, false);
                else if (name !== "backdrop") set(el, name, value);
            },
            number(name, value) {
                if (name === "item-height") el.itemHeight = value;
                else if (name === "padding_x") el.style.paddingInline = value + "px";
                else if (name === "margin_bottom") el.style.marginBottom = value + "px";
                else if ((typeof RX_WEIGHT === "undefined" || RX_WEIGHT) && name === "weight")
                    el.style.fontWeight = value;
                else if ((typeof RX_PADDING_Y === "undefined" || RX_PADDING_Y) && name === "padding_y")
                    el.style.paddingBlock = value + "px";
                else if (name === "font_size") {
                    el.style.fontSize = value + "px";
                    el.style.lineHeight = Math.round(value * 1.4) + "px";
                } else if (name === "line_height")
                    el.style.lineHeight = Math.round(parseFloat(el.style.fontSize) * value) + "px";
                else if (name === "radius") el.style.borderRadius = value + "px";
                else if (name === "border")
                    el.style.boxShadow = value ? "inset 0 0 0 " + value + "px var(--rx-line)" : "";
                else if (name === "padding" || name === "gap") el.style[name] = value + "px";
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
                        if (target.isConnected) run(action, cx);
                    };
                } else if (kind === "cancel")
                    target.oncancel = e => {
                        e.preventDefault();
                        run(action, cx);
                    };
                else target.rxSubmit = () => run(action, cx);
            },
            propose(f) {
                if (typeof RX_INPUT === "undefined" || RX_INPUT) {
                    const input = el;
                    input.rxEdit = () => run(f, input.value.toWellFormed());
                }
            },
            error(read) {
                if (typeof RX_FIELD === "undefined" || RX_FIELD) {
                    const input = el.querySelector("input,textarea");
                    connect(input, el.firstElementChild);
                    create(el, nextId++, "group");
                    const show = fieldError(input, document.querySelector("#error"));
                    scope.push(watch(() => show(read())));
                }
            },
            check(control) {
                if (typeof RX_CHECK === "undefined" || RX_CHECK) {
                    const target = el;
                    target.dataset.click = "";
                    scope.push(watch(() => checked(target, control.state.read.value(), false)));
                    target.box.onchange = () => {
                        if (control.action) run(control.action, target.box.checked);
                        checked(target, control.state.read.value(), false);
                    };
                }
            },
            disable(read) {
                if (typeof RX_DISABLE === "undefined" || RX_DISABLE) {
                    const target = el;
                    scope.push(
                        watch(() => {
                            const off = read();
                            state(
                                target,
                                off,
                                false,
                                off ? (target.dataset.quiet !== undefined ? 0.4 : 0.72) : 1,
                            );
                        }),
                    );
                }
            },
            field(source) {
                if (typeof RX_INPUT === "undefined" || RX_INPUT) {
                    const input = el;
                    input.dataset.edit = "";
                    input.rxEdit = () =>
                        run(() => {
                            source.value = input.value.toWellFormed();
                        });
                    scope.push(watch(() => text(input, source.value)));
                }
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
                if (typeof RX_ROWS === "undefined" || RX_ROWS) {
                    rows(el, source, template, render, watch, run, scope);
                }
            },
            select(slot) {
                if (typeof RX_LIST === "undefined" || RX_LIST) {
                    const list = el;
                    list.selection = slot;
                    list.tabIndex = 0;
                    scope.push(
                        watch(() => {
                            list.selected = slot.value;
                            list.rxViewport();
                        }),
                    );
                }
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
                    if ((typeof RX_DIALOG === "undefined" || RX_DIALOG) && group.tagName === "DIALOG")
                        modal(group, false);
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
                                if (
                                    (typeof RX_DIALOG === "undefined" || RX_DIALOG) &&
                                    group.tagName === "DIALOG"
                                )
                                    modal(group, true);
                            });
                        } else close();
                    }),
                    close,
                );
            },
        };
        if (fill) fill(model, ui);
        return ui;
    }

    // As in RXUI, build runs once. Only registered bindings read again.
    const once = track(model => render(root, build, model, lifetime));
    once();
    if (typeof RX_INPUT === "undefined" || RX_INPUT || RX_ATTACH) {
        const listen = (type, handler) => root.addEventListener(type, handler, { signal });
        editEvents(
            listen,
            (input, event) => {
                if (adapters?.commit(input, event)) return;
                if (input.rxEdit && input.value !== input.model) {
                    input.rxEdit();
                    if (input.value !== input.model) text(input, input.model);
                }
            },
            adapters?.remember,
        );
        listen("keydown", event =>
            submitKey(event, input => {
                if (!input.rxSubmit) return false;
                input.rxSubmit();
                return true;
            }),
        );
    }
    return () => {
        if (signal.aborted) return;
        controller.abort();
        for (const dispose of lifetime) dispose();
        root.page?.resize.disconnect();
        delete root.page;
        root.replaceChildren();
    };
}
