// Browser code. Bun only includes the bindings used by the current page.
import { editEvents, modal, submitKey, text } from "../../crates/rxui-core/src/dom/host.js";

export function counter(actions) {
    const label = document.querySelector("[data-rx=label]");
    const count = { value: Number(label.textContent) };
    for (const button of document.querySelectorAll("button")) {
        const update = actions[button.textContent];
        button.onclick = () => {
            update(count);
            label.textContent = count.value;
        };
    }
}

export function fieldError(input, error) {
    const slot = input.nextElementSibling;
    const border = input.style.getPropertyValue("--rx-line");
    let previous = null;
    return message => {
        if (message !== previous) {
            previous = message;
            const invalid = message !== null;
            input.setAttribute("aria-invalid", invalid);
            input.setAttribute("aria-description", message ?? "");
            input.style.setProperty("--rx-line", invalid ? error.dataset.line : border);
            slot.replaceChildren();
            if (invalid) {
                const label = error.content.firstElementChild.cloneNode(true);
                text(label, message);
                slot.append(label);
            }
        }
        return message === null;
    };
}

// A single submit action reveals all mistakes. Later edits update their own
// field, without replacing the input or re-announcing unchanged messages.
export function form(rules, echo) {
    const root = document.querySelector(".rx-root");
    const dialog = root.querySelector("dialog");
    const error = document.querySelector("#error");
    const success = document.querySelector("#success");
    const fields = new Map();
    let checked = false;
    const inputs = [...root.querySelectorAll("[data-rx=input]")];
    inputs.forEach((input, i) => {
        const [accept, check] = rules[i];
        input.model = input.value;
        const show = fieldError(input, error);
        const validate = () => show(check(input.model));
        fields.set(input, { accept, validate });
    });

    const listen = (type, handler) => root.addEventListener(type, handler);
    editEvents(listen, input => {
        if (!fields.has(input) || input.value === input.model) return;
        const { accept, validate } = fields.get(input);
        for (const c of input.value) {
            if (!accept(c.codePointAt(0))) return text(input, input.model);
        }
        input.model = input.value;
        if (checked) validate();
    });
    function close() {
        modal(dialog, false);
        dialog.replaceChildren();
    }
    function submit() {
        checked = true;
        let valid = true;
        for (const field of fields.values()) if (!field.validate()) valid = false;
        if (!valid || dialog.open) return;
        const body = success.content.cloneNode(true);
        const label = body.querySelector("[data-prefix]");
        text(label, label.dataset.prefix + inputs[echo].model + label.dataset.suffix);
        body.querySelector("[data-default]").onclick = close;
        dialog.append(body);
        modal(dialog, true);
    }
    root.querySelector("button").onclick = submit;
    listen("keydown", e =>
        submitKey(e, el => {
            if (!fields.has(el)) return false;
            submit();
            return true;
        }),
    );
    dialog.oncancel = e => {
        e.preventDefault();
        close();
    };
}
