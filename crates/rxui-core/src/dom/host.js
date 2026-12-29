// One delegated listener per event type. The number belongs to the current mount.
const pages = new Set();
let pending = false;

export function wake() {
    if (pending || !pages.size) return;
    pending = true;
    queueMicrotask(() => {
        pending = false;
        for (const page of pages) page.dispatch(0, "flush", "", 0, 0);
    });
}

const css = `
.rx-root { font:14px/1.4 system-ui, sans-serif; -webkit-font-smoothing:antialiased; height:100%; color:var(--rx-ink); accent-color:var(--rx-accent) }
.rx-root :where([data-rx]) {
  box-sizing:border-box; min-width:0; min-height:0; border:0; outline:none;
  font:inherit; color:inherit; margin:0; padding:0; flex:none;
  background-color:var(--rx-bg,transparent);
}
.rx-root [data-rx]:focus-visible, .rx-root label[data-rx]:has(>input:focus-visible) {
  outline:2px solid var(--rx-focus); outline-offset:-2px
}
.rx-root [data-click]:hover { background-color:var(--rx-hover) }
.rx-root [data-click]:active { background-color:var(--rx-down) }
.rx-root [data-rx=checkbox], .rx-root [data-rx=switch] { display:flex; cursor:pointer }
.rx-root label[data-rx] > input {
  box-sizing:border-box; appearance:none; outline:none; flex:none; cursor:inherit;
  margin:0; width:var(--rx-icon); height:var(--rx-icon); background:var(--rx-input);
  box-shadow:inset 0 0 0 1px var(--rx-muted); border-radius:var(--rx-small);
}
.rx-root label[data-rx] > input:is(:checked,:indeterminate) { background:var(--rx-accent); box-shadow:none }
.rx-root [data-rx=checkbox] input:checked::before {
  content:""; display:block; width:50%; height:25%; margin:25% 0 0 19%; transform:rotate(-45deg);
  border:solid var(--rx-on-accent); border-width:0 0 1.5px 1.5px;
}
.rx-root [data-rx=checkbox] input:indeterminate::before {
  content:""; display:block; width:60%; margin:0 auto; border-bottom:2px solid var(--rx-on-accent)
}
.rx-root label[data-rx=switch] input { height:16px; width:28px; padding:2px; border-radius:8px }
.rx-root [data-rx=switch] input::before { display:block; content:""; width:12px; height:12px; background:var(--rx-muted); border-radius:50% }
.rx-root [data-rx=switch] input:checked::before { transform:translateX(12px); background:var(--rx-on-accent) }
.rx-root [data-rx=range] {
  appearance:none; cursor:pointer;
  background:linear-gradient(to right,var(--rx-accent) var(--rx-value),var(--rx-rail) var(--rx-value)) center / 100% 4px no-repeat;
}
.rx-root [data-rx=range]::-webkit-slider-thumb { appearance:none; box-sizing:border-box; width:16px; height:16px; background:var(--rx-on-accent); border:2px solid var(--rx-accent); border-radius:50% }
.rx-root [data-rx=range]:active::-webkit-slider-thumb { border-width:4px }
.rx-root [data-rx=range]::-moz-range-thumb { box-sizing:border-box; width:16px; height:16px; background:var(--rx-on-accent); border:2px solid var(--rx-accent); border-radius:50% }
.rx-root [data-rx=range]::-moz-range-track { background:transparent }
.rx-root [data-rx=column], .rx-root [data-rx=row], .rx-root [data-rx=wrap] { display:flex }
.rx-root [data-rx=column] { flex-direction:column }
.rx-root [data-rx=row], .rx-root [data-rx=wrap] { align-items:start }
.rx-root [data-rx=wrap] { flex-wrap:wrap }
.rx-root [data-rx=group] { display:contents }
.rx-root [data-rx=stack] { display:grid; grid-template:minmax(0,1fr) / minmax(0,1fr) }
.rx-root [data-rx=stack] > * { grid-area:1/1 }
.rx-root [data-rx=spacer] { flex:1 }
.rx-root [data-rx=scroll], .rx-root [data-rx=list] { overflow:auto }
.rx-root [data-rx=list][tabindex] > [data-record]:hover { background:var(--rx-row-hover) }
.rx-root [data-rx=list] > [data-selected] { background:var(--rx-inactive) }
.rx-root [data-rx=list]:focus-within > [data-selected] { background:var(--rx-selected) }
.rx-root [data-record] > [data-rx=row] { height:100% }
.rx-root [data-rx=label] { display:block; white-space:pre; overflow:hidden; text-overflow:ellipsis }
.rx-root button[data-rx] { cursor:pointer }
.rx-root [data-rx=button] { white-space:nowrap; width:fit-content }
.rx-root [data-leading]::before, .rx-root [data-trailing]::after {
  content:""; display:inline-block; vertical-align:middle; width:var(--rx-size); height:var(--rx-size); background:currentColor
}
.rx-root [data-leading]::before { mask:var(--leading) center/contain no-repeat }
.rx-root [data-trailing]::after { mask:var(--trailing) center/contain no-repeat }
.rx-root [data-leading]:not(:empty)::before { margin-right:6px }
.rx-root [data-trailing]:not(:empty)::after { margin-left:6px }
.rx-root [data-rx=input], .rx-root [data-rx=textarea] { width:100%; caret-color:var(--rx-caret); resize:none }
.rx-root [data-rx]::placeholder {color:var(--rx-muted); opacity:1}
.rx-root [data-rx]::selection {color:var(--rx-selected-text); background:var(--rx-selection)}
.rx-root [data-rx=dialog] { margin:auto; max-width:calc(100% - 32px); overflow:visible }
.rx-root [data-rx=dialog]::backdrop { background:var(--rx-scrim) }
.rx-root [data-rx=dialog] > * { max-width:100% }
.rx-root > :is([data-rx=column],[data-rx=row],[data-rx=stack]) { height:100% }
@media (forced-colors:active) {
  .rx-root label[data-rx] > input, .rx-root [data-rx=range] { appearance:auto }
  .rx-root [data-rx]:focus-visible { outline-color:Highlight }
  .rx-root :is(input,textarea,button)[data-rx] { border:1px solid ButtonText }
}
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
    const send = (el, action, data = "") => page.dispatch(el.rxId, action, data, 0, 0);
    listen("click", e => {
        const el = e.target.closest("[data-click]");
        if (el?.box && el.box !== e.target) return;
        if (el) {
            if (!el.disabled && !el.closest("[inert]")) send(el, "click");
            return;
        }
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
                dispatch(0, "resize", "", width(root), 0);
                dispatch(1, "resize", "", height(root), 0);
            } else if (target.space) send(target, "scroll");
            else target.rxViewport?.();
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
    const submit = el => el.rxId && send(el, "submit");
    listen("keydown", e => {
        if (e.target.space && e.target.tabIndex === 0 && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
            e.preventDefault();
            send(e.target, "arrow", e.key);
            return;
        }
        submitKey(e, submit);
    });
    const commit = (el, event) => {
        if (!el.rxId || el.model === undefined) return;
        if (el.hasAttribute("data-edit")) return commitEdit(el, event, page.dispatch);
        if (el.value === el.model) return;
        if (el.disabled || el.readOnly || el.closest("[inert]")) return text(el, el.model);
        send(el, "input", el.value);
    };
    listen("change", e => {
        if (e.target.dataset.rx === "range") send(e.target, "change");
    });
    editEvents(listen, commit, rememberEdit, el => dispatch(el.rxId, "range", "", el.valueAsNumber, 0));
    return root;
}

// Share the same UTF-16 delta and IME rules with standalone document hosts.
export function rememberEdit(el) {
    el.rxSelection = el.value === el.model ? [el.selectionStart, el.selectionEnd] : null;
}
export function commitEdit(el, event, dispatch) {
    const selected = el.rxSelection;
    el.rxSelection = null;
    const value = el.value;
    if (value === el.model || el.model === undefined) return;
    if (el.disabled || el.readOnly || el.closest("[inert]")) return text(el, el.model);
    const [start, end] = changedRange(el.model, value, selected, el.selectionStart, event);
    const inserted = value.slice(start, end + value.length - el.model.length);
    // Scripted selections can split a pair. Keep the DOM and Rust on the same scalars.
    if (inserted.isWellFormed && !inserted.isWellFormed()) {
        text(el, el.model);
        return;
    }
    // A rejected edit or a synchronous application write can immediately overwrite this.
    el.model = value;
    dispatch(el.rxId, "edit", inserted, start, end);
}

// Static pages use the same Enter, IME and caret behavior as a mounted view.
export function submitKey(e, submit) {
    if (e.defaultPrevented || e.isComposing || e.keyCode === 229 || e.key !== "Enter") return;
    const el = e.target;
    if (el.composing || el.closest("[inert]")) return;
    const command = (e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey;
    const plain = !(e.ctrlKey || e.metaKey || e.shiftKey || e.altKey);
    if (el instanceof HTMLTextAreaElement) {
        if (!(command || (plain && el.hasAttribute("data-submit")))) return;
    } else if (!plain) return;
    // Focus can move to a new dialog's button while the Enter key is still held.
    if (e.repeat && el.hasAttribute("data-rx")) {
        e.preventDefault();
        return;
    }
    if (el.disabled) return;
    if (el instanceof HTMLButtonElement) return;
    if (submit(el)) {
        e.preventDefault();
        return;
    }
    const button = el.closest("dialog")?.querySelector("[data-default]");
    if (button && !button.disabled && !button.closest("[inert]")) {
        e.preventDefault();
        if (!e.repeat) button.click();
    }
}

export function editEvents(listen, commit, remember, range) {
    if (remember) {
        listen("beforeinput", e => {
            if (!e.target.composing && !e.isComposing) remember(e.target);
        });
    }
    listen("compositionstart", e => {
        remember?.(e.target);
        e.target.composing = true;
    });
    listen("compositionend", e => {
        const el = e.target;
        el.composing = false;
        if (el.resync) {
            el.resync = false;
            el.rxSelection = null;
            text(el, el.model);
        } else commit(el);
    });
    listen("input", e => {
        if (range && e.target.dataset.rx === "range") return range(e.target);
        const el = e.target;
        if (!el.composing && !e.isComposing) commit(el, e);
    });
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
    "row-button": "button",
    input: "input",
    textarea: "textarea",
    label: "span",
    dialog: "dialog",
};
export function create(parent, id, kind) {
    const el = document.createElement(tags[kind] ?? "div");
    el.dataset.rx = kind === "row-button" ? "row" : kind;
    el.rxId = id;
    if (el instanceof HTMLButtonElement) el.type = "button";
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
// Rows in conditional and keyed parts have transparent group wrappers. Buttons inside
// another control keep their own keyboard behavior.
export function roving(group) {
    const row = group.dataset.rx === "row";
    if (group.matches('[role="menu"],[role="menubar"],[role="toolbar"]'))
        group.setAttribute("aria-orientation", row ? "horizontal" : "vertical");
    const buttons = () => [...group.querySelectorAll("button[data-rx]:not([data-no-tab])")].filter(el => {
        if (el.disabled || el.inert) return false;
        let parent = el.parentElement;
        while (parent !== group && parent.dataset.rx === "group" && !parent.inert) parent = parent.parentElement;
        return parent === group;
    });
    let current;
    const update = focused => {
        const all = buttons();
        if (focused && all.includes(focused)) current = focused;
        else if (!all.includes(current)) current = all[0];
        for (const button of all) {
            const index = button === current ? 0 : -1;
            if (button.tabIndex !== index) button.tabIndex = index;
        }
    };
    update();
    new MutationObserver(() => update()).observe(group, {
        subtree: true, childList: true, attributeFilter: ["disabled", "inert"],
    });
    group.addEventListener("focusin", e => update(e.target));
    group.addEventListener("keydown", e => {
        if (e.defaultPrevented || e.isComposing || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
        const all = buttons(), at = all.indexOf(e.target);
        if (at < 0) return;
        let next;
        if (e.key === "Home") next = 0;
        else if (e.key === "End") next = all.length - 1;
        else if (e.key === (row ? "ArrowLeft" : "ArrowUp")) next = (at + all.length - 1) % all.length;
        else if (e.key === (row ? "ArrowRight" : "ArrowDown")) next = (at + 1) % all.length;
        else return;
        e.preventDefault();
        all[next].focus();
    });
}
export function clear(el) {
    const page = el.closest(".rx-root")?.page;
    for (const area of el.querySelectorAll("[data-rx=list],.rx-editor,[data-rx-parts]"))
        page?.resize.unobserve(area);
    el.replaceChildren();
}
export function set(el, name, value) {
    if (el.box && name.startsWith("aria-")) el = el.box;
    if (el.getAttribute(name) !== value) el.setAttribute(name, value);
}
// Prefer the user's actual selection, even between repeated characters. A browser may
// replace a different range for deletion, autocorrect, drag-and-drop or history.
function changedRange(old, value, selected, caret, event) {
    const delta = value.length - old.length;
    const fits = (a, b) =>
        a >= 0 &&
        b <= old.length &&
        b + delta >= a &&
        value.startsWith(old.slice(0, a)) &&
        value.endsWith(old.slice(b));
    let [start, end] = selected ?? [-1, -1];
    // The usual typing path needs only the selected span and the committed characters.
    const typed =
        event?.isTrusted &&
        event.inputType === "insertText" &&
        event.data != null &&
        start >= 0 &&
        end + delta === caret &&
        caret === start + event.data.length &&
        value.slice(start, caret) === event.data;
    if (!typed && !fits(start, end)) {
        if (delta < 0 && fits(caret, caret - delta)) {
            start = caret;
            end = caret - delta;
        } else {
            start = 0;
            end = old.length;
            while (start < Math.min(end, value.length) && old[start] === value[start]) start++;
            while (end > start && end + delta > start && old[end - 1] === value[end + delta - 1]) end--;
        }
    }
    // Two different scalars can share either half of a surrogate pair.
    const low = i => (old.charCodeAt(i) & 0xfc00) === 0xdc00;
    if (low(start)) start--;
    if (low(end)) end++;
    return [start, end];
}
export function replace(el, start, end, inserted) {
    if (
        el.composing ||
        el.model !== el.value ||
        start > end ||
        end > el.model.length ||
        (el.model.charCodeAt(start) & 0xfc00) === 0xdc00 ||
        (el.model.charCodeAt(end) & 0xfc00) === 0xdc00
    )
        return false;
    el.setRangeText(inserted, start, end, "preserve");
    el.model = el.value;
    return true;
}
export function text(el, value) {
    if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
        if (el.composing) {
            if (el.model !== value) el.resync = true;
            el.model = value;
            return;
        }
        el.model = value;
        const old = el.value;
        if (old === value) return;
        const { selectionStart, selectionEnd, selectionDirection } = el;
        el.value = value;
        if (el !== document.activeElement || selectionStart === null) return;
        const updated = el.value;
        const [start, end] = changedRange(old, updated, null, -1);
        const delta = updated.length - old.length;
        const move = position => {
            if (position < start) return position;
            const offset = position >= end ? position + delta : Math.min(position, end + delta);
            return (updated.charCodeAt(offset) & 0xfc00) === 0xdc00 ? offset - 1 : offset;
        };
        el.setSelectionRange(move(selectionStart), move(selectionEnd), selectionDirection);
    } else if (el.textContent !== value) el.textContent = value;
}
export function modal(el, open) {
    if (open && !el.open) el.showModal();
    if (!open && el.open) el.close();
}

// The parent decides which axis consumes spare space.
const alignments = ["", "start", "center", "end", "baseline"];
export function dimension(el, axis, kind, value, min, max, align) {
    const s = el.style;
    const main = el.parentElement.closest("[data-rx]:not([data-rx=group])")?.dataset.rx;
    const along = axis === 0 ? main === "row" || main === "wrap" : main === "column";
    if (!along && align) {
        if (main === "stack" && axis === 0) s.justifySelf = alignments[align];
        else s.alignSelf = alignments[align];
    }
    const name = axis ? "height" : "width";
    s[name] =
        kind === 1 ? value + "px" : kind === 3 ? value * 100 + "%" : kind === 2 && !along ? "100%" : "";
    if (along && el.dataset.rx !== "spacer") s.flex = kind === 2 ? value + " 1 0px" : "";
    const lower = kind === 0 ? Math.max(min, value) : min;
    s.setProperty("min-" + name, lower ? lower + "px" : "");
    s.setProperty("max-" + name, Number.isFinite(max) ? max + "px" : "");
}
export function sides(el, name, top, right, bottom, left) {
    // RXUI paints borders inside the box without reserving layout space.
    if (name === "border-width") {
        const line = " var(--rx-line)";
        el.style.boxShadow =
            top === left && left === bottom && bottom === right
                ? top
                    ? "inset 0 0 0 " + top + "px" + line
                    : ""
                : ["0 " + top + "px", -right + "px 0", "0 " + -bottom + "px", left + "px 0"]
                      .map(offset => "inset " + offset + line)
                      .join(",");
        return;
    }
    el.style.setProperty(name, top + "px " + right + "px " + bottom + "px " + left + "px");
}
export function flow(el, align, justify, gap, columns, clip) {
    const s = el.style;
    if (align) s.alignItems = alignments[align];
    if (justify) s.justifyContent = ["", "center", "end", "space-between"][justify];
    if (gap) s.gap = gap + "px";
    if (columns) {
        s.display = "grid";
        s.gridTemplateColumns = "repeat(" + columns + ",minmax(0,1fr))";
    }
    if (clip) s.overflow = "hidden";
}
export function palette(el, dark, icon, small) {
    el.style.colorScheme = dark ? "dark" : "light";
    el.style.setProperty("--rx-icon", icon + "px");
    el.style.setProperty("--rx-small", small + "px");
}
export function shadow(el, x, y, blur, spread) {
    el.style.boxShadow +=
        (el.style.boxShadow ? "," : "") +
        [x, y, blur, spread].map(n => n + "px").join(" ") +
        " var(--rx-shadow)";
}
export function icon(el, side, path, filled, size) {
    const name = side ? "trailing" : "leading";
    if (!path && !(name in el.dataset)) return;
    el.toggleAttribute("data-" + name, !!path);
    if (!path) return;
    const pen = filled
        ? 'fill="black"'
        : 'fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"';
    // Relative moves start at the origin of each original path.
    const shapes = path
        .split("|")
        .map(d => '<path d="' + d + '"/>')
        .join("");
    const svg =
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" ' + pen + ">" + shapes + "</svg>";
    el.style.setProperty("--" + name, 'url("data:image/svg+xml,' + encodeURIComponent(svg) + '")');
    el.style.setProperty("--rx-size", size + "px");
}
export function font(el, size, weight, line, wrap, italic, mono, tabular) {
    const s = el.style;
    s.fontSize = size + "px";
    s.fontWeight = weight;
    s.lineHeight = line + "px";
    if (mono)
        s.fontFamily =
            "Menlo, Consolas, Adwaita Mono, Ubuntu Mono, Noto Sans Mono, DejaVu Sans Mono, monospace";
    if (tabular) s.fontVariantNumeric = "tabular-nums";
    if (wrap) {
        s.whiteSpace = "pre-wrap";
        s.overflowWrap = "anywhere";
    }
    if (italic) s.fontStyle = "italic";
}
export function paint(el, property, rgba) {
    // Convert translucent black from RXUI's linear-light compositing to a CSS alpha.
    if (rgba >>> 8 === 0 && rgba > 0 && rgba < 255)
        rgba = Math.round(255 * (1 - (1 - rgba / 255) ** (1 / 2.2)));
    el.style.setProperty(property, "#" + (rgba >>> 0).toString(16).padStart(8, "0"));
}
export function state(el, disabled, inert, opacity) {
    // Native disabled controls stay in the accessibility tree and out of the tab order.
    const field = el.dataset.rx === "input" || el.dataset.rx === "textarea" || el instanceof HTMLButtonElement;
    el.inert = inert || (disabled && !field);
    if ("disabled" in el) el.disabled = disabled;
    if (el.box) el.box.disabled = disabled;
    el.style.opacity = opacity === 1 ? "" : opacity;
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
        else {
            // insertBefore detaches the subtree, including any focused control.
            const focus = document.activeElement;
            parent.insertBefore(el, next);
            if (el.contains(focus) && document.activeElement !== focus) focus.focus({ preventScroll: true });
        }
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
    if (el.type !== "range") return;
    if (el.valueAsNumber !== value) el.valueAsNumber = value;
    const t = (el.valueAsNumber - Number(el.min)) / (Number(el.max) - Number(el.min)) || 0;
    el.style.setProperty("--rx-value", "calc(" + t * 100 + "% + " + (8 - 16 * t) + "px)");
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
export const prefers_dark = () => matchMedia("(prefers-color-scheme: dark)").matches;
export const mac_keys = () => /Mac|iPhone|iPad/.test(navigator.platform);
export const focus = el => (el.box ?? el).focus();
export const blur = () => document.activeElement?.blur();
export const reveal_element = el => el.scrollIntoView({ block: "nearest" });
