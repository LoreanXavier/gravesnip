"""Pixel comparison of a capture of ours against a capture of the original.

usage: python -I compare.py ours.png original.png [diff.png] [--ignore x0,y0,x1,y1 ...]

Prints the share of pixels that differ by more than a small tolerance and
writes a diff image (differing pixels in red over a dimmed copy of ours).
Exit code 1 when the share is above --max (default 2%).
The reference captures of the original are never committed (they are
Microsoft's UI); they live in re/parity/.
"""
import sys
from PIL import Image, ImageChops

def main(argv):
    args = [a for a in argv if not a.startswith("--")]
    ignores, max_share, tol = [], 2.0, 24
    it = iter(argv)
    for a in it:
        if a == "--ignore":
            ignores.append(tuple(int(v) for v in next(it).split(",")))
        elif a == "--max":
            max_share = float(next(it))
        elif a == "--tol":
            tol = int(next(it))
    a = Image.open(args[0]).convert("RGB")
    b = Image.open(args[1]).convert("RGB")
    w, h = min(a.width, b.width), min(a.height, b.height)
    a, b = a.crop((0, 0, w, h)), b.crop((0, 0, w, h))
    d = ImageChops.difference(a, b).convert("L")
    px = d.load()
    for (x0, y0, x1, y1) in ignores:
        for y in range(max(0, y0), min(h, y1)):
            for x in range(max(0, x0), min(w, x1)):
                px[x, y] = 0
    mask = d.point(lambda v: 255 if v > tol else 0)
    share = 100.0 * mask.histogram()[255] / (w * h)
    if len(args) > 2:
        out = Image.blend(a, Image.new("RGB", a.size), 0.6)
        out.paste((255, 40, 40), mask=mask)
        out.save(args[2])
    rows = [y for y in range(h) if any(mask.getpixel((x, y)) for x in range(0, w, 2))]
    print(f"size {w}x{h}  differing {share:.2f}%  rows with differences: {len(rows)}")
    return 0 if share <= max_share else 1

if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
