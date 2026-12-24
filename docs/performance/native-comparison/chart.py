"""Draws results.csv as docs/images/comparison-light.svg and comparison-dark.svg."""
import csv, pathlib

here = pathlib.Path(__file__).parent
rows = list(csv.DictReader(open(here / "results.csv")))
work = {(r["mode"], r["app"]): float(r["million_instructions_per_frame"]) for r in rows}
memory = {(r["mode"], r["app"]): float(r["footprint_mb"]) for r in rows}

APPS = [("rxui", "RXUI"), ("gpui", "GPUI"), ("rune", "Rune"), ("appkit", "AppKit"), ("swiftui", "SwiftUI")]
# A program that only clears its window with Metal: the least memory of an app that draws itself.
MEMORY_APPS = APPS + [("metal", "Metal alone")]
CHARTS = [
    ("Millions of CPU instructions per frame", [
        ("One of 400 labels changes", [work["one", a] for a, _ in APPS]),
        ("All 400 labels change", [work["all", a] for a, _ in APPS]),
        ("All 400 labels change and resize", [work["all-resize", a] for a, _ in APPS]),
    ], APPS, lambda value: f"{value:.1f}" if value < 100 else f"{value:.0f}"),
    ("Memory in MB", [
        ("Idle", [memory["idle", a] for a, _ in MEMORY_APPS]),
        ("All 400 labels change", [memory["all", a] for a, _ in MEMORY_APPS]),
    ], MEMORY_APPS, lambda value: f"{value:.0f}"),
]
THEMES = {
    "light": {"text": "#1f2328", "muted": "#59636e", "line": "#d1d9e0", "rxui": "#0969da", "other": "#818b98"},
    "dark": {"text": "#f0f6fc", "muted": "#9198a1", "line": "#3d444d", "rxui": "#4493f8", "other": "#656c76"},
}
WIDTH, COLUMN, LABEL, BAR, ROW = 840, 440, 84, 250, 24
GROUP = 40 + len(MEMORY_APPS) * ROW
HEIGHT = 32 + 3 * GROUP - ROW

for theme, color in THEMES.items():
    out = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {WIDTH} {HEIGHT}" width="{WIDTH}" height="{HEIGHT}" '
        'font-family="-apple-system, BlinkMacSystemFont, Segoe UI, Noto Sans, Helvetica, Arial, sans-serif" font-size="13">'
    ]
    text = lambda x, y, fill, content, extra="": out.append(
        f'<text x="{x}" y="{y}" fill="{color[fill]}"{extra}>{content}</text>'
    )
    for index, (title, groups, apps, show) in enumerate(CHARTS):
        left = index * COLUMN
        text(left, 16, "text", title, ' font-size="15" font-weight="600"')
        for number, (name, values) in enumerate(groups):
            top, most = 32 + number * GROUP, max(values)
            text(left, top + 14, "muted", name)
            out.append(f'<path d="M{left + LABEL} {top + 22}v{len(apps) * ROW + 4}" stroke="{color["line"]}"/>')
            for row, ((app, label), value) in enumerate(zip(apps, values)):
                y, length = top + 28 + row * ROW, value / most * BAR
                strong = ' font-weight="600"' if app == "rxui" else ""
                text(left, y + 12, "text", label, strong)
                out.append(
                    f'<path d="M{left + LABEL} {y}h{length - 4:.1f}a4 4 0 0 1 4 4v8a4 4 0 0 1-4 4h-{length - 4:.1f}z" '
                    f'fill="{color["rxui" if app == "rxui" else "other"]}"/>'
                )
                text(round(left + LABEL + length + 8, 1), y + 12, "text", show(value), strong)
    out.append("</svg>\n")
    (here.parents[1] / "images" / f"comparison-{theme}.svg").write_text("\n".join(out))
