// Optional fixed-height, windowed text controls. The same input survives every update.
const css = `
    .rx-root .rx-editor { position:relative; display:block; overflow:auto; overflow-anchor:none;
        background:var(--rx-paper, var(--rx-input)); --gutter:68px; }
    .rx-editor .track { position:relative; width:100% }
    .rx-editor .window { position:absolute; width:100%; overflow:hidden }
    .rx-editor pre, .rx-root .rx-editor textarea {
        position:absolute; top:0; left:var(--gutter); width:calc(100% - var(--gutter));
        height:100%; margin:0; padding:0; border:none; overflow:hidden; white-space:pre;
        font:var(--editor-size)/var(--line) var(--editor-font); font-variant-ligatures:none; tab-size:4;
        box-sizing:border-box; background:transparent !important; color:var(--rx-ink);
    }
    .rx-editor pre { pointer-events:none; user-select:none }
    .rx-editor .numbers {
        left:0; width:var(--gutter); padding-right:16px; text-align:right; color:var(--rx-muted);
    }
    .rx-editor .active { color:var(--rx-accent); font-weight:bold }
    .rx-root .rx-editor.colored:not(.composing) textarea { color:transparent !important; caret-color:var(--rx-ink) }
    .rx-root .rx-editor textarea::selection { color:HighlightText; background:Highlight }
    .rx-editor.composing .syntax { visibility:hidden }
    .rx-root .rx-editor textarea:focus-visible { outline:none }
    .rx-editor:focus-within { box-shadow:inset 2px 0 var(--rx-accent) }
    @media (forced-colors:active) {
        .rx-editor .syntax { display:none }
        .rx-root .rx-editor.colored:not(.composing) textarea { color:CanvasText !important; caret-color:CanvasText }
        .rx-root .rx-editor textarea:focus-visible { outline:2px solid Highlight }
    }
`;
export function watch(el, viewportChanged) {
    el.wrap = "off";
    const frame = el.parentElement;
    if (el.frame) throw new Error("A text area can have only one viewport");
    frame.classList.add("rx-editor");
    const sheet = document.createElement("style");
    sheet.textContent = css;
    frame.append(sheet);
    const track = document.createElement("div");
    const block = document.createElement("div");
    const numbers = document.createElement("pre");
    const code = document.createElement("pre");
    track.className = "track";
    block.className = "window";
    numbers.className = "numbers";
    code.className = "syntax";
    numbers.setAttribute("aria-hidden", "true");
    code.setAttribute("aria-hidden", "true");
    frame.append(track);
    track.append(block);
    block.append(numbers, code, el);
    const style = getComputedStyle(el);
    const line = parseFloat(style.lineHeight);
    frame.style.setProperty("--editor-size", style.fontSize);
    frame.style.setProperty("--line", line + "px");
    frame.style.setProperty("--editor-font", style.fontFamily);
    Object.assign(el, { frame, track, block, numbers, code, line });
    const viewport = () => {
        if (el.composing) return;
        const top = Math.max(0, Math.floor((frame.scrollTop - 14) / line));
        const rows = Math.ceil(frame.clientHeight / line) + 1;
        if (top !== el.top || rows !== el.viewRows) {
            Object.assign(el, { top, viewRows: rows });
            viewportChanged(top, rows);
        }
    };
    frame.addEventListener("scroll", viewport, { passive: true });
    frame.rxViewport = viewport;
    el.closest(".rx-root").page.resize.observe(frame);
    el.addEventListener("compositionstart", () => frame.classList.add("composing"));
    el.addEventListener("compositionend", () => {
        frame.classList.remove("composing");
        queueMicrotask(viewport);
    });
    el.addEventListener("scroll", () => {
        code.scrollLeft = el.scrollLeft;
        if (el.scrollTop) el.scrollTop = 0;
    });
    el.addEventListener(
        "wheel",
        event => {
            const dx = event.deltaX || (event.shiftKey ? event.deltaY : 0);
            if (dx && el.scrollWidth > el.clientWidth) {
                el.scrollLeft += dx;
                event.preventDefault();
            }
        },
        { passive: false },
    );
}

export function position(el, first, end, lines, current, anchor, head, reveal, labels) {
    if (!el.frame) throw new Error("Call TextArea::watch_window after mounting the field");
    const { frame, track, block, line, numbers } = el;
    el.virtual = first > 0 || end < lines || labels.length > 0;
    const resized = el.lines !== lines;
    if (resized) {
        track.style.height = lines * line + 28 + "px";
        el.lines = lines;
    }
    const relabel =
        labels.length !== (el.labelsShown?.length ?? 0) ||
        labels.some((label, i) => label !== el.labelsShown[i]);
    if (resized || el.first !== first || el.end !== end || relabel) {
        el.labelsShown = labels.slice();
        block.style.top = first * line + 14 + "px";
        block.style.height = (end - first) * line + "px";
        el.top = null;
        if (el.virtual) el.setAttribute("aria-description", `Rows ${first + 1} to ${end} of ${lines}`);
        else el.removeAttribute("aria-description");
        const rows = [];
        for (let n = first; n < end; n++) {
            const row = document.createElement("span");
            row.textContent = labels.length ? labels[n - first] || "↳" : n + 1;
            rows.push(row, "\n");
        }
        numbers.replaceChildren(...rows);
        el.first = first;
        el.end = end;
    }
    if (el.active) el.active.className = "";
    el.active = numbers.children[current - first];
    if (el.active) el.active.className = "active";
    if (reveal) {
        el.focus({ preventScroll: true });
        if (document.querySelector("dialog[open]")) queueMicrotask(() => el.focus({ preventScroll: true }));
    }
    const start = Math.min(anchor, head);
    const finish = Math.max(anchor, head);
    const direction = anchor > head ? "backward" : "forward";
    if (
        el.selectionStart !== start ||
        el.selectionEnd !== finish ||
        (start !== finish && direction !== el.selectionDirection)
    ) {
        el.setSelectionRange(start, finish, direction);
    }
    if (reveal) {
        // setSelectionRange does not consistently reveal a distant column.
        // Measure the prefix using the input's font and tab stops.
        if (el.scrollWidth > el.clientWidth) {
            const measure = document.createElement("pre");
            measure.style.cssText = "width:max-content;visibility:hidden";
            measure.textContent = el.value.slice(head ? el.value.lastIndexOf("\n", head - 1) + 1 : 0, head);
            block.append(measure);
            const x = measure.getBoundingClientRect().width;
            measure.remove();
            if (x < el.scrollLeft || x >= el.scrollLeft + el.clientWidth - 2)
                el.scrollLeft = Math.max(0, x - el.clientWidth / 2);
        }
        const y = current * line + 14;
        if (y < frame.scrollTop) frame.scrollTop = y - 14;
        else if (y + line > frame.scrollTop + frame.clientHeight)
            frame.scrollTop = y + line + 14 - frame.clientHeight;
    }
}

// The color layer shares the input's text metrics. User text never becomes markup.
export function highlight(el, spans) {
    if (!el.code) throw new Error("Call TextArea::watch_window after mounting the field");
    const { code } = el;
    const value = el.value;
    const nodes = document.createDocumentFragment();
    let at = 0;
    if (spans.length) {
        for (let i = 0; i < spans.length; i += 3) {
            const start = spans[i];
            if (start > at) nodes.append(value.slice(at, start));
            const span = document.createElement("span");
            span.style.color = "#" + spans[i + 2].toString(16).padStart(6, "0");
            at = spans[i + 1];
            span.textContent = value.slice(start, at);
            nodes.append(span);
        }
        if (at < value.length) nodes.append(value.slice(at));
    }
    code.replaceChildren(nodes);
    code.scrollLeft = el.scrollLeft;
    el.frame.classList.toggle("colored", spans.length > 0);
}
