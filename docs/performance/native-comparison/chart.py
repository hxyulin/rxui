"""Draws results.csv as docs/images/comparison-light.svg and comparison-dark.svg."""
import csv, pathlib

here = pathlib.Path(__file__).parent
rows = list(csv.DictReader(open(here / "results.csv")))
cpu = {(r["mode"], r["app"]): float(r["million_instructions_per_second"]) for r in rows}
memory = {(r["mode"], r["app"]): float(r["footprint_mb"]) for r in rows}

APPS = [("appkit", "AppKit"), ("swiftui", "SwiftUI"), ("rxui", "RXUI")]
CHARTS = [
    ("CPU work, compared with AppKit", [
        ("One of 400 labels changes", [cpu["one", a] / cpu["one", "appkit"] for a, _ in APPS]),
        ("All 400 labels change", [cpu["all", a] / cpu["all", "appkit"] for a, _ in APPS]),
    ], lambda value: f"{value:.1f}×"),
    ("Memory in MB", [
        ("Idle", [memory["idle", a] for a, _ in APPS]),
        ("All 400 labels change", [memory["all", a] for a, _ in APPS]),
    ], lambda value: f"{value:.0f}"),
]
THEMES = {
    "light": {"text": "#1f2328", "muted": "#59636e", "line": "#d1d9e0", "rxui": "#0969da", "other": "#818b98"},
    "dark": {"text": "#f0f6fc", "muted": "#9198a1", "line": "#3d444d", "rxui": "#4493f8", "other": "#656c76"},
}
WIDTH, HEIGHT, COLUMN, LABEL, BAR = 840, 256, 440, 64, 270

for theme, color in THEMES.items():
    out = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {WIDTH} {HEIGHT}" width="{WIDTH}" height="{HEIGHT}" '
        'font-family="-apple-system, BlinkMacSystemFont, Segoe UI, Noto Sans, Helvetica, Arial, sans-serif" font-size="13">'
    ]
    text = lambda x, y, fill, content, extra="": out.append(
        f'<text x="{x}" y="{y}" fill="{color[fill]}"{extra}>{content}</text>'
    )
    for index, (title, groups, show) in enumerate(CHARTS):
        left = index * COLUMN
        most = max(max(values) for _, values in groups)
        text(left, 16, "text", title, ' font-size="15" font-weight="600"')
        for number, (name, values) in enumerate(groups):
            top = 32 + number * 112
            text(left, top + 14, "muted", name)
            out.append(f'<path d="M{left + LABEL} {top + 22}v76" stroke="{color["line"]}"/>')
            for row, ((app, label), value) in enumerate(zip(APPS, values)):
                y, length = top + 28 + row * 24, value / most * BAR
                strong = ' font-weight="600"' if app == "rxui" else ""
                text(left, y + 12, "text", label, strong)
                out.append(
                    f'<path d="M{left + LABEL} {y}h{length - 4:.1f}a4 4 0 0 1 4 4v8a4 4 0 0 1-4 4h-{length - 4:.1f}z" '
                    f'fill="{color["rxui" if app == "rxui" else "other"]}"/>'
                )
                text(round(left + LABEL + length + 8, 1), y + 12, "text", show(value), strong)
    out.append("</svg>\n")
    (here.parents[1] / "images" / f"comparison-{theme}.svg").write_text("\n".join(out))
