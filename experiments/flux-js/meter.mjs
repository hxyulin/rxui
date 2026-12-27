export function meter(el, emit) {
    const bar = document.createElement("progress");
    bar.setAttribute("aria-label", "Progress");
    bar.max = 100;
    bar.value = 0;
    el.append(bar);
    return {
        command(action, step) {
            if (action === "step") {
                bar.value += Number(step);
                emit("changed", bar.value + "%");
            }
        },
    };
}
