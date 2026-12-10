"""Checks tools/make_icon.py against Chrome's rendering of the same SVGs.

usage: python tools/verify_icon.py [--chrome PATH] [--keep DIR]

Every ICO size is rendered twice: by make_icon.render, and by headless Chrome
(an <img> of the same SVG file at the same pixel size, device scale 1, sRGB).
Both are composited over a dark and a light background and compared per
channel. The tile's corner boxes (ceil(rx) square at each corner, at the
rendered scale) are reported apart, since the two antialias the curve
differently. Fails if the mean channel difference outside the corners is 2
or more at any size on either background.

Needs Chrome and Pillow. --keep DIR leaves the page and screenshot there.
"""
import argparse
import math
import pathlib
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import make_icon  # noqa: E402

from PIL import Image  # noqa: E402

CHROME = r"C:\Program Files\Google\Chrome\Application\chrome.exe"
BACKGROUNDS = [(32, 32, 32), (243, 243, 243)]
LIMIT = 2.0
PAD = 8


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--chrome", default=CHROME)
    ap.add_argument("--keep")
    a = ap.parse_args()
    work = pathlib.Path(a.keep or tempfile.mkdtemp(prefix="gravesnip-icon-"))
    work.mkdir(parents=True, exist_ok=True)

    # One column per size, one row per background, at fixed pixel offsets.
    cells, x = [], PAD
    for n, name in make_icon.SOURCES.items():
        cells.append((n, name, x))
        x += n + PAD
    width = x
    row_h = max(make_icon.SOURCES) + PAD
    height = PAD + row_h * len(BACKGROUNDS)
    divs = []
    for r, bg in enumerate(BACKGROUNDS):
        y = PAD + r * row_h
        divs.append(
            f'<div style="position:absolute;left:0;top:{y - PAD // 2}px;width:{width}px;'
            f'height:{row_h}px;background:rgb{bg}"></div>'
        )
        for n, name, cx in cells:
            uri = (make_icon.SRC / name).as_uri()
            divs.append(
                f'<img src="{uri}" width="{n}" height="{n}" '
                f'style="position:absolute;left:{cx}px;top:{y}px;display:block">'
            )
    page = work / "icon-check.html"
    page.write_text(
        f'<html><body style="margin:0;background:#808080">{"".join(divs)}</body></html>', encoding="utf-8"
    )
    shot = work / "icon-check.png"
    shot.unlink(missing_ok=True)
    subprocess.run(
        [
            a.chrome,
            "--headless=new",
            "--disable-gpu",
            "--hide-scrollbars",
            "--force-device-scale-factor=1",
            "--force-color-profile=srgb",
            f"--user-data-dir={work / 'chrome-profile'}",
            f"--screenshot={shot}",
            f"--window-size={width},{height}",
            page.as_uri(),
        ],
        capture_output=True,
        timeout=120,
    )
    if not shot.exists():
        sys.exit("verify_icon: Chrome wrote no screenshot")
    img = Image.open(shot).convert("RGB")

    print(f"{'size':>4} {'source':<18} {'bg':<5} {'mean':>6} {'max':>4}   {'corner mean':>11} {'max':>4}   {'all mean':>8}")
    ok = True
    for n, name, cx in cells:
        ours = make_icon.render(make_icon.SRC / name, n)
        vb, shapes = make_icon.parse_svg(make_icon.SRC / name)
        rx = max(g[4] for kind, _, g in shapes if kind == "rect") * n / vb
        c = math.ceil(rx)
        for r, bg in enumerate(BACKGROUNDS):
            y0 = PAD + r * row_h
            theirs = img.crop((cx, y0, cx + n, y0 + n)).tobytes()
            body, corner = [], []
            for i in range(n * n):
                px, py = i % n, i // n
                al = ours[i * 4 + 3] / 255
                d = [
                    abs(round(ours[i * 4 + k] * al + bg[k] * (1 - al)) - theirs[i * 3 + k])
                    for k in range(3)
                ]
                in_corner = (px < c or px >= n - c) and (py < c or py >= n - c)
                (corner if in_corner else body).extend(d)
            mean = sum(body) / len(body)
            cmean = sum(corner) / len(corner) if corner else 0.0
            allm = (sum(body) + sum(corner)) / (len(body) + len(corner))
            tag = "dark" if r == 0 else "light"
            print(
                f"{n:>4} {name:<18} {tag:<5} {mean:>6.3f} {max(body):>4}   "
                f"{cmean:>11.3f} {max(corner, default=0):>4}   {allm:>8.3f}"
            )
            ok &= mean < LIMIT
    print(f"screenshot: {shot}")
    if not ok:
        sys.exit(f"verify_icon: mean channel difference outside the corners is {LIMIT} or more")
    print(f"ok: mean channel difference outside the corners is under {LIMIT} at every size")


if __name__ == "__main__":
    main()
