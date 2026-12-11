"""Draws docs/benchmark.svg from docs/benchmarks.json.

Same layout as the benchmark chart in LoreanXavier/WinCompositorGuard:
dark panel, white bars for gravesnip, grey bars for Snipping Tool, the
ratio on the right of each row. Metrics without a measured value for both
apps are left out (and listed on stderr), so the chart never shows a
number that was not measured.

usage: python -I tools/bench_chart.py [docs/benchmarks.json] [docs/benchmark.svg]
"""
import json
import sys

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt  # noqa: E402
from matplotlib.patches import FancyBboxPatch, Rectangle  # noqa: E402

BG = "#0a0c10"
EDGE = "#222730"
TRACK = "#12161d"
OURS = "#f0f4f8"
THEIRS = "#2b313c"
TEXT = "#e8edf2"
MUTED = "#8b949e"
DIM = "#5c6570"
SANS = ["Segoe UI", "DejaVu Sans"]
SEMI = ["Segoe UI Semibold", "Segoe UI", "DejaVu Sans"]
MONO = ["Consolas", "DejaVu Sans Mono"]


def fmt(v, unit):
    s = f"{v:.1f}" if v < 100 else f"{v:.0f}"
    return f"{s} {unit}"


def ratio(m):
    o, t = m["ours"], m["theirs"]
    if m["better"] == "lower":
        x = t / o
        if x >= 10:
            return f"{x:.0f}x"
        return f"{x:.1f}x" if x >= 1.5 else f"-{(1 - o / t) * 100:.0f}%"
    x = o / t
    return f"{x:.1f}x" if x >= 1.5 else f"+{(x - 1) * 100:.0f}%"


def main(src, dst):
    data = json.load(open(src, encoding="utf-8"))
    rows = [m for m in data["metrics"] if m.get("ours") is not None and m.get("theirs") is not None]
    for m in data["metrics"]:
        if m not in rows:
            print(f"skipped (not measured for both): {m['id']}", file=sys.stderr)
    plt.rcParams["svg.fonttype"] = "none"  # text stays text: no font outlines in the repo
    # Geometry in points, measured from the WinCompositorGuard chart
    # (691.2 x 374.4 pt for three rows, 91.7 pt per row).
    pitch = 91.7
    W, H = 691.2, 374.4 - (3 - len(rows)) * pitch
    fig = plt.figure(figsize=(W / 72, H / 72), dpi=72)
    fig.patch.set_facecolor(BG)
    ax = fig.add_axes([0, 0, 1, 1])
    ax.set_xlim(0, W)
    ax.set_ylim(H, 0)
    ax.axis("off")
    ax.add_patch(FancyBboxPatch((4.15, 3.0), W - 8.3, H - 6.0, boxstyle="round,pad=0,rounding_size=12.4",
                                facecolor=BG, edgecolor=EDGE, linewidth=0.8))
    L, R = 31.1, 660.0
    bar_l, bar_r, val_x = 31.1, 487.3, 502.5
    ax.text(L, 31.0, data["title"], color=OURS, fontsize=13.5, family=SANS, fontweight="bold", va="center")
    ax.text(216.0, 31.5, data["subtitle"], color=MUTED, fontsize=9.5, family=SANS, va="center")
    ax.add_patch(Rectangle((476.9, 27.7), 15.2, 8.2, facecolor=OURS, edgecolor="none"))
    ax.text(498.0, 31.5, data["ours"], color=MUTED, fontsize=8, family=SANS, va="center")
    ax.add_patch(Rectangle((566.8, 27.7), 15.2, 8.2, facecolor=THEIRS, edgecolor="none"))
    ax.text(588.0, 31.5, data["theirs"], color=MUTED, fontsize=8, family=SANS, va="center")
    ax.plot([L, R], [53.0, 53.0], color=EDGE, linewidth=0.8)
    for i, m in enumerate(rows):
        y = 83.0 + i * pitch
        ax.text(L, y, m["label"], color=TEXT, fontsize=10, family=SANS, va="center")
        ax.text(228.0, y, m["desc"], color=DIM, fontsize=7, family=SANS, va="center")
        ax.text(R, y, ratio(m), color=OURS, fontsize=8.5, family=MONO, fontweight="bold", va="center", ha="right")
        top = max(m["ours"], m["theirs"])
        for k, (v, c, tc, bold) in enumerate([(m["ours"], OURS, OURS, True), (m["theirs"], THEIRS, MUTED, False)]):
            by = y + 14.0 + k * 21.7
            ax.add_patch(Rectangle((bar_l, by), bar_r - bar_l, 15.7, facecolor=TRACK, edgecolor="none"))
            ax.add_patch(Rectangle((bar_l, by), max(1.5, (bar_r - bar_l) * v / top), 15.7, facecolor=c, edgecolor="none"))
            ax.text(val_x, by + 7.9, fmt(v, m["unit"]), color=tc, fontsize=8, family=MONO,
                    fontweight="bold" if bold else "normal", va="center")
    y = 83.0 + (len(rows) - 1) * pitch + 14.0 + 21.7 + 15.7 + 18.2
    ax.plot([L, R], [y, y], color=EDGE, linewidth=0.8)
    ax.text(L, y + 17.0, data["footer"], color=DIM, fontsize=7, family=MONO, va="center")
    fig.savefig(dst, format="svg", facecolor=BG, metadata={"Date": None})
    print(f"wrote {dst} with {len(rows)} metrics")


if __name__ == "__main__":
    a = sys.argv[1:]
    main(a[0] if a else "docs/benchmarks.json", a[1] if len(a) > 1 else "docs/benchmark.svg")
