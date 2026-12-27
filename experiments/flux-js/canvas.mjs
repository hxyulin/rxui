// Keep the DOM's layout independent of the backing store. A paint binding
// observes the same model reads as a label and is replaced on resize.
export function paint(el, watch, draw) {
    const surface = document.createElement("canvas");
    el.setAttribute("role", "img");
    el.style.position = "relative";
    surface.style.cssText = "position:absolute;inset:0;width:100%;height:100%";
    surface.setAttribute("aria-hidden", "true");
    el.append(surface);
    const ctx = surface.getContext("2d");
    function finish({ r, g, b, a }, width) {
        const css = `rgba(${r},${g},${b},${(a >> 1) / 127})`;
        if (width) {
            ctx.lineWidth = width;
            ctx.strokeStyle = css;
            ctx.stroke();
        } else {
            ctx.fillStyle = css;
            ctx.fill();
        }
    }
    const pen = {
        rectangle([x, y, w, h], radius, color, width) {
            if (w <= 0 || h <= 0) return;
            ctx.beginPath();
            ctx.roundRect(x, y, w, h, Math.max(0, radius));
            finish(color, width);
        },
        round([x, y], radius, color, width) {
            if (radius <= 0) return;
            ctx.beginPath();
            ctx.arc(x, y, radius, 0, Math.PI * 2);
            finish(color, width);
        },
        segment([x, y], [u, v], stroke) {
            ctx.beginPath();
            ctx.moveTo(x, y);
            ctx.lineTo(u, v);
            ctx.lineCap = stroke.flat ? "butt" : "round";
            finish(stroke.color, stroke.width);
        },
    };
    let release, scale;
    function resize() {
        if (!el.isConnected) return;
        const w = surface.clientWidth,
            h = surface.clientHeight;
        if (scale === devicePixelRatio && w === pen.size[0] && h === pen.size[1]) return;
        scale = pen.scale = devicePixelRatio;
        release?.();
        pen.size = [w, h];
        surface.width = Math.round(w * scale);
        surface.height = Math.round(h * scale);
        if (w && h) {
            ctx.scale(surface.width / w, surface.height / h);
            release = watch(v => {
                ctx.clearRect(0, 0, w, h);
                draw(v, pen);
            });
        }
    }
    const observer = new ResizeObserver(resize);
    observer.observe(surface);
    window.addEventListener("resize", resize);
    return () => {
        observer.disconnect();
        window.removeEventListener("resize", resize);
        release?.();
    };
}
