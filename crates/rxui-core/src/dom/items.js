// A separate layer keeps a canvas, SVG or other application-owned subtree intact.
export function begin_parts(el) {
    if (!el.rxParts) {
        const page = el.closest(".rx-root").page;
        const layer = document.createElement("div");
        layer.style.cssText = "position:absolute;inset:0;z-index:1;overflow:hidden;pointer-events:none";
        el.style.position ||= "relative";
        el.append(layer);
        el.rxParts = { layer, nodes: new Map() };
        el.dataset.rxParts = "";
        el.rxViewport = () => page.dispatch(el.rxId, "parts", "", 0, 0);
        page.resize.observe(el);
    }
    el.rxParts.next = new Map();
}

export function part(el, key, role, label, value, rect, selected, active, pressable) {
    const { layer, nodes, next } = el.rxParts;
    if (next.has(key)) return;
    let node = nodes.get(key);
    const tag = pressable ? "BUTTON" : "SPAN";
    if (node?.tagName !== tag) {
        node = document.createElement(tag);
        node.style.cssText = "position:absolute;padding:0;border:0;background:transparent;overflow:hidden";
        if (pressable) {
            node.type = "button";
            // Keyboard and accessibility activation target this button directly.
            // Pointer input must reach the application's drawing underneath.
            node.style.pointerEvents = "none";
            node.style.outlineOffset = "-2px";
            node.onclick = event => {
                event.stopPropagation();
                if (node.isConnected && !node.closest("[inert]"))
                    el.closest(".rx-root").page.dispatch(el.rxId, "press", "", 0, key);
            };
        } else node.style.opacity = "0";
    }
    const [x, y, w, h] = rect;
    Object.assign(node.style, { left: x + "px", top: y + "px", width: w + "px", height: h + "px" });
    const attr = (name, v) => (v == null ? node.removeAttribute(name) : node.setAttribute(name, v));
    attr("role", role || null);
    attr("aria-label", role ? label : null);
    attr("aria-description", value || null);
    attr("aria-level", role === "heading" ? 2 : null);
    attr("aria-current", active ? true : null);
    attr("aria-pressed", role === "button" ? selected : null);
    attr("aria-checked", ["checkbox", "radio", "switch"].includes(role) ? (selected ?? false) : null);
    const text = role ? "" : label;
    if (node.textContent !== text) node.textContent = text;
    next.set(key, node);
}

export function end_parts(el) {
    const parts = el.rxParts;
    for (const [key, node] of parts.nodes) {
        if (parts.next.get(key) !== node) node.remove();
    }
    // Leave unchanged nodes in place so updates preserve keyboard focus.
    let cursor = parts.layer.firstChild;
    for (const node of parts.next.values()) {
        if (cursor !== node) parts.layer.insertBefore(node, cursor);
        cursor = node.nextSibling;
    }
    parts.nodes = parts.next;
}
