// Reuse the WebDom row positioning and scroll geometry. Each projected row
// owns its effects until its key disappears or the underlying item changes.
import { position, reveal, row, viewport } from "../../crates/rxui-core/src/dom/host.js";
import { keyed } from "./reactive.mjs";

function templateRow(template, item, ui) {
    for (const step of template.steps) {
        const { op, value, number, read, action, part } = step;
        if (part) {
            ui.node("group", "");
            ui.region(
                () => true,
                (v, child) => part(v, item, child),
            );
        } else if (read) ui.read(op, v => read(v, item));
        else if (action) ui.event(op, (v, cx) => action(v, item, cx));
        else if (op === "align" || op === "wrap") ui.prop(op, value);
        else if (op === "gap" || op === "fill-width") ui.number(op, number);
        else ui.node(op, value);
    }
}

export function rows(group, source, template, render, watch, run, scope) {
    const height = group.itemHeight ?? 0;
    let start = 0,
        items = [],
        model,
        sequence = 0;
    const reconcile = keyed(
        () => ({ row: row(group, sequence++) }),
        (el, i) => {
            const index = i + start;
            el.rxIndex = index;
            position(el, i, index, height, items.length, !!height && items[index].id === group.selected);
        },
    );
    function paint() {
        let end = items.length;
        if ((typeof RX_LIST === "undefined" || RX_LIST) && height) {
            const top = viewport(group, items.length * height);
            start = Math.max(0, Math.floor(top / height) - 1);
            end = Math.min(end, Math.ceil((top + group.clientHeight) / height) + 1);
        }
        reconcile(
            items.slice(start, end).map(item => template.key(item)),
            (entry, index) => {
                const item = items[start + index];
                if (entry.dispose && Object.is(entry.item, item)) return;
                entry.dispose?.();
                entry.row.replaceChildren();
                entry.item = item;
                const children = [];
                entry.dispose = () => {
                    for (const dispose of children) dispose();
                };
                render(entry.row, (_, ui) => templateRow(template, item, ui), model, children);
            },
        );
    }
    if ((typeof RX_LIST === "undefined" || RX_LIST) && height) {
        group.setAttribute("role", "list");
        group.style.width = "100%";
        group.rxViewport = paint;
        group.onscroll = paint;
        const choose = index => {
            if (!group.selection || !items[index]) return;
            run(() => {
                group.selection.value = items[index].id;
            });
        };
        group.onclick = e => {
            if (e.target.closest("[data-click]") || !group.selection) return;
            const target = e.target.closest("[data-record]");
            if (target) {
                group.focus({ preventScroll: true });
                choose(target.rxIndex);
            }
        };
        group.onkeydown = e => {
            if (e.target !== group || !group.selection || !["ArrowDown", "ArrowUp"].includes(e.key)) return;
            e.preventDefault();
            const current = items.findIndex(item => item.id === group.selected);
            const next =
                current < 0
                    ? 0
                    : Math.min(items.length - 1, Math.max(0, current + (e.key === "ArrowUp" ? -1 : 1)));
            choose(next);
            reveal(group, next * height, height);
        };
    }
    scope.push(
        watch(v => {
            model = v;
            items = source.read ? source.read.value() : source.value;
            paint();
        }),
        () => {
            if ((typeof RX_LIST === "undefined" || RX_LIST) && height) {
                group.closest(".rx-root")?.page?.resize.unobserve(group);
                group.onscroll = group.rxViewport = null;
            }
            reconcile([]);
        },
    );
}
