// One delegated listener per event type. The number belongs to the current mount.
const pages = new Set();
let pending = false;

export function wake() {
    if (pending || !pages.size) return;
    pending = true;
    queueMicrotask(() => {
        pending = false;
        for (const page of pages) page.dispatch(0, "flush", "", 0);
    });
}

const css = `
.rx-root { font: 14px/1.4 system-ui, sans-serif; height:100%; }
.rx-root :where([data-rx]) {
  box-sizing:border-box; min-width:0; min-height:0; border:0 solid transparent;
  font:inherit; color:inherit; margin:0; padding:0; flex:none;
  background-color:var(--rx-bg,transparent);
}
.rx-root [data-rx]:focus-visible { outline:2px solid var(--rx-focus); outline-offset:2px }
.rx-root [data-rx][inert] { opacity:.5 }
.rx-root [data-rx=checkbox], .rx-root [data-rx=switch] { display:flex; align-self:start; cursor:pointer }
.rx-root [data-rx=checkbox] input, .rx-root [data-rx=switch] input { margin:0; width:16px; height:16px }
.rx-root [data-rx=switch] input { appearance:none; height:18px; width:32px; padding:3px; border-radius:20px; background:#808792 }
.rx-root [data-rx=switch] input:checked { background:var(--rx-accent) }
.rx-root [data-rx=switch] input::before { display:block; content:""; width:12px; height:12px; background:white; border-radius:50% }
.rx-root [data-rx=switch] input:checked::before { transform:translateX(14px) }
.rx-root [data-rx=column], .rx-root [data-rx=row], .rx-root [data-rx=wrap] { display:flex }
.rx-root [data-rx=column] { flex-direction:column }
.rx-root [data-rx=row], .rx-root [data-rx=wrap] { align-items:center }
.rx-root [data-rx=wrap] { flex-wrap:wrap }
.rx-root [data-rx=group] { display:contents }
.rx-root [data-rx=stack] { display:grid }
.rx-root [data-rx=stack] > * { grid-area:1/1 }
.rx-root [data-rx=spacer] { flex:1 }
.rx-root [data-rx=scroll], .rx-root [data-rx=list] { overflow:auto }
.rx-root [data-selected] { background:color-mix(in srgb, var(--rx-focus) 12%,transparent) }
.rx-root [data-record] > [data-rx=row] { height:100% }
.rx-root [data-rx=label] { display:block; white-space:pre; overflow:hidden; text-overflow:ellipsis }
.rx-root [data-rx=button] { cursor:pointer; white-space:nowrap }
.rx-root [data-rx=button]:hover { background-color:var(--rx-hover,var(--rx-bg)) }
.rx-root [data-rx=button]:active { background-color:var(--rx-down,var(--rx-bg)) }
.rx-root [data-rx=input], .rx-root [data-rx=textarea] { width:100% }
.rx-root [data-rx=dialog] { margin:auto; max-width:calc(100% - 32px); border-radius:12px; box-shadow:0 12px 60px #0003 }
.rx-root [data-rx=dialog]::backdrop { background:var(--rx-scrim,#11182766) }
.rx-root [data-rx=dialog] > * { max-width:100% }
.rx-root > [data-rx=column] { height:100% }
`;

export function mount(id, dispatch) {
    const target = document.getElementById(id);
    if (!target || target.children.length || target.textContent.trim())
        throw new Error("WebDom needs an empty mount element");
    const root = document.createElement("div");
    root.className = "rx-root";
    const style = document.createElement("style");
    style.textContent = css;
    target.append(style, root);
    const controller = new AbortController();
    const page = { dispatch, style, controller };
    const listen = (type, handler, capture = false) =>
        root.addEventListener(type, handler, { capture, signal: controller.signal });
    pages.add(page);
    root.page = page;
    const send = (el, action, data = "") => dispatch(el.rxId, action, data, 0);
    listen("click", e => {
        const el = e.target.closest("[data-click]");
        if (el?.box && el.box !== e.target) return;
        if (el && !el.closest("[inert]")) return send(el, "click");
        const row = e.target.closest("[data-record]");
        if (row && row.parentNode.tabIndex === 0) {
            row.parentNode.focus({ preventScroll: true });
            send(row.parentNode, "select", row.dataset.record);
        }
    });
    listen(
        "scroll",
        e => {
            if (e.target.space) send(e.target, "scroll");
        },
        true,
    );
    page.resize = new ResizeObserver(entries => {
        for (const { target } of entries) {
            if (!target.isConnected) continue;
            if (target === root) {
                dispatch(0, "resize", "", width(root));
                dispatch(1, "resize", "", height(root));
            } else if (target.space) send(target, "scroll");
        }
    });
    page.resize.observe(root);
    listen(
        "cancel",
        e => {
            if (e.target.rxId) {
                e.preventDefault();
                send(e.target, "cancel");
            }
        },
        true,
    );
    listen("keydown", e => {
        if (e.target.space && e.target.tabIndex === 0 && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
            e.preventDefault();
            send(e.target, "arrow", e.key);
            return;
        }
        if (e.isComposing || e.keyCode === 229 || e.key !== "Enter") return;
        const el = e.target;
        if (el instanceof HTMLButtonElement) return;
        if (
            el instanceof HTMLTextAreaElement &&
            !(e.ctrlKey || e.metaKey || el.hasAttribute("data-submit"))
        )
            return;
        if (el.rxId && send(el, "submit")) {
            e.preventDefault();
            return;
        }
        const button = el.closest("dialog")?.querySelector("[data-default]");
        if (button && !e.repeat && !button.closest("[inert]")) {
            e.preventDefault();
            button.click();
        }
    });
    listen("compositionstart", e => {
        e.target.composing = true;
    });
    listen("compositionend", e => {
        const el = e.target;
        el.composing = false;
        if (el.rxId && el.value !== el.model) send(el, "input", el.value);
    });
    listen("change", e => {
        if (e.target.dataset.rx === "range") send(e.target, "change");
    });
    listen("input", e => {
        if (e.target.dataset.rx === "range")
            return dispatch(e.target.rxId, "range", "", e.target.valueAsNumber);
        const el = e.target;
        if (el.rxId && !el.composing && !e.isComposing && el.value !== el.model) {
            send(el, "input", el.value);
        }
    });
    return root;
}
export function unmount(root) {
    pages.delete(root.page);
    root.page.resize.disconnect();
    root.page.controller.abort();
    if (!pages.size) {
        clearTimeout(timer);
        due = Infinity;
    }
    root.page.style.remove();
    delete root.page;
    root.remove();
}
export const width = el => el.clientWidth;
export const height = el => el.clientHeight;
export const scale = () => devicePixelRatio;
const tags = {
    range: "input",
    checkbox: "label",
    switch: "label",
    button: "button",
    input: "input",
    textarea: "textarea",
    label: "span",
    dialog: "dialog",
};
export function create(parent, id, kind) {
    const el = document.createElement(tags[kind] ?? "div");
    el.dataset.rx = kind;
    el.rxId = id;
    if (kind === "button") el.type = "button";
    if (kind === "range") el.type = "range";
    if (kind === "checkbox" || kind === "switch") {
        const box = document.createElement("input");
        box.type = "checkbox";
        if (kind === "switch") box.setAttribute("role", "switch");
        el.append(box);
        el.box = box;
    }
    parent.append(el);
    if (kind === "list") el.closest(".rx-root").page.resize.observe(el);
    return el;
}
export function clear(el) {
    const page = el.closest(".rx-root")?.page;
    for (const list of el.querySelectorAll("[data-rx=list]")) page?.resize.unobserve(list);
    el.replaceChildren();
}
export function set(el, name, value) {
    if (el.box && name.startsWith("aria-")) el = el.box;
    if (el.getAttribute(name) !== value) el.setAttribute(name, value);
}
export function text(el, value) {
    if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
        el.model = value;
        if (!el.composing && el.value !== value) {
            const pos = el.selectionStart;
            const shift = value.length - el.value.length;
            el.value = value;
            if (el === document.activeElement && pos !== null) {
                const caret = Math.max(0, pos + shift);
                el.setSelectionRange(caret, caret);
            }
        }
    } else if (el.textContent !== value) el.textContent = value;
}
export function modal(el, open) {
    if (open && !el.open) el.showModal();
    if (!open && el.open) el.close();
}

// The parent decides which axis consumes spare space.
export function dimension(el, axis, kind, value, min, max) {
    const s = el.style;
    const main = el.parentElement.closest("[data-rx]:not([data-rx=group])")?.dataset.rx;
    const along = axis === 0 ? main === "row" || main === "wrap" : main === "column";
    const name = axis ? "height" : "width";
    s[name] =
        kind === 1 ? value + "px" : kind === 3 ? value * 100 + "%" : kind === 2 && !along ? "100%" : "";
    if (along && el.dataset.rx !== "spacer") s.flex = kind === 2 ? value + " 1 0px" : "";
    const lower = kind === 0 ? Math.max(min, value) : min;
    s.setProperty("min-" + name, lower ? lower + "px" : "");
    s.setProperty("max-" + name, Number.isFinite(max) ? max + "px" : "");
}
export function sides(el, name, top, right, bottom, left) {
    el.style.setProperty(name, top + "px " + right + "px " + bottom + "px " + left + "px");
}
export function flow(el, align, justify, gap, columns, clip) {
    const s = el.style;
    if (align) s.alignItems = ["", "start", "center", "end", "baseline"][align];
    if (justify) s.justifyContent = ["", "center", "end", "space-between"][justify];
    if (gap) s.gap = gap + "px";
    if (columns) {
        s.display = "grid";
        s.gridTemplateColumns = "repeat(" + columns + ",minmax(0,1fr))";
    }
    if (clip) s.overflow = "hidden";
}
export function font(el, size, weight, line, wrap, italic) {
    const s = el.style;
    s.fontSize = size + "px";
    s.fontWeight = weight;
    s.lineHeight = line;
    if (wrap) s.whiteSpace = "pre-wrap";
    if (italic) s.fontStyle = "italic";
}
export function paint(el, property, rgba) {
    el.style.setProperty(property, "#" + (rgba >>> 0).toString(16).padStart(8, "0"));
}
export function state(el, disabled, inert, opacity) {
    el.inert = disabled || inert;
    if ("disabled" in el) el.disabled = disabled;
    if (el.box) el.box.disabled = disabled;
    el.style.opacity = disabled ? opacity * 0.5 : opacity === 1 ? "" : opacity;
}

export function viewport(list, total) {
    if (!list.space) {
        list.style.position = "relative";
        list.space = document.createElement("div");
        list.space.setAttribute("aria-hidden", "true");
        list.append(list.space);
    }
    list.space.style.height = total + "px";
    return Math.min(list.scrollTop, Math.max(0, total - list.clientHeight));
}
export function reveal(list, top, size) {
    if (top < list.scrollTop) list.scrollTop = top;
    if (top + size > list.scrollTop + list.clientHeight) list.scrollTop = top + size - list.clientHeight;
}
export function row(list, record) {
    const el = document.createElement("div");
    el.dataset.record = record;
    list.append(el);
    return el;
}
export function position(el, pulled, index, size, total, selected) {
    if (size > 0) {
        el.setAttribute("role", "listitem");
        if (el.index !== index || el.size !== size) {
            el.style.cssText =
                "position:absolute;inset-inline:0;top:" + index * size + "px;height:" + size + "px";
            el.index = index;
            el.size = size;
        }
        set(el, "aria-posinset", index + 1 + "");
        set(el, "aria-setsize", total + "");
        el.toggleAttribute("data-selected", selected);
        if (selected) set(el, "aria-current", "true");
        else el.removeAttribute("aria-current");
    } else el.style.display = "contents";
    const parent = el.parentElement;
    const at = pulled + (size > 0 ? 1 : 0);
    const next = parent.children[at] ?? null;
    if (next !== el) {
        if (parent.moveBefore) parent.moveBefore(el, next);
        else parent.insertBefore(el, next);
    }
}
export function discard(el) {
    clear(el);
    el.remove();
}

export function range(el, min, max, step) {
    el.min = min;
    el.max = max;
    el.step = step > 0 ? step : "any";
}
export function number(el, value) {
    if (el.type === "range" && el.valueAsNumber !== value) el.valueAsNumber = value;
}
export function checked(el, value, mixed) {
    if (el.box) {
        el.box.checked = value;
        el.box.indeterminate = mixed;
    }
}
let nextId = 0;
export function connect(el, label) {
    if (!label.id) {
        let id;
        do {
            id = "rx-label-" + ++nextId;
        } while (document.getElementById(id));
        label.id = id;
    }
    set(el.box ?? el, "aria-labelledby", label.id);
}

let timer,
    due = Infinity;
export function schedule(at) {
    if (at >= due) return;
    clearTimeout(timer);
    due = at;
    timer = setTimeout(
        () => {
            due = Infinity;
            wake();
        },
        Math.min(2147483647, Math.ceil(at - clock())),
    );
}
export const clock = () => performance.now();
export const mac_keys = () => /Mac|iPhone|iPad/.test(navigator.platform);
export const focus = el => (el.box ?? el).focus();
export const blur = () => document.activeElement?.blur();
export const reveal_element = el => el.scrollIntoView({ block: "nearest" });
