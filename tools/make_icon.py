"""Builds the gravesnip app icon files from the SVG sources in docs/media/icon/.

usage: python tools/make_icon.py

The icon (our own design) is drawn by hand on a pixel grid, one SVG per size:
gravesnip-16/20/24/32/40/48.svg at their native size, and gravesnip.svg, the
64 px master. Each ICO size is rasterized from its own file:

    16, 20, 24, 32, 40, 48   own file, 1x
    64                       master, 1x
    256                      master, 4x (every edge lands on whole pixels)

Writes:
    crates/gravesnip/res/app.ico      all 8 sizes, PNG-compressed entries
    crates/gravesnip/res/app-256.png  toast icon, embedded by install.rs
    docs/media/icon-256.png           same bytes as app-256.png
    docs/media/icon.svg               byte copy of the master (the README uses it)

Only the standard library is used. The rasterizer reads only the SVG subset
the icon files use, and rejects anything else:
    <svg viewBox="0 0 W H">       square, origin 0 0
    <rect>                        x, y, width, height, rx, fill
    <path>                        d with absolute M, H, V, L, Z; fill; fill-rule="evenodd"
    fill                          #RGB, #RRGGBB, or the keywords white and black

Coverage:
    path   The even-odd region is cut into horizontal bands at every vertex y.
           In a band crossed only by vertical edges the region is a set of
           rectangles, and their pixel coverage is computed exactly. A band
           crossed by a sloped edge (L) is cut into 16 slices per pixel row,
           each exact horizontally.
    rect   Exact on the straight part. The four rx by rx corner boxes are
           supersampled 16x16.
Shapes are composited source-over in document order; output is straight alpha.
"""
import math
import pathlib
import re
import struct
import sys
import xml.etree.ElementTree as ET
import zlib

ROOT = pathlib.Path(__file__).resolve().parent.parent
SRC = ROOT / "docs" / "media" / "icon"
MASTER = "gravesnip.svg"

# ICO size -> source file. The master is drawn on a 64 grid.
SOURCES = {
    16: "gravesnip-16.svg",
    20: "gravesnip-20.svg",
    24: "gravesnip-24.svg",
    32: "gravesnip-32.svg",
    40: "gravesnip-40.svg",
    48: "gravesnip-48.svg",
    64: MASTER,
    256: MASTER,
}

CORNER_SS = 16  # supersampling per axis inside the tile's corner boxes
SLOPE_SLICES = 16  # slices per pixel row in bands with sloped edges

NS = "{http://www.w3.org/2000/svg}"
NAMED = {"white": (255, 255, 255), "black": (0, 0, 0)}


class SvgError(ValueError):
    pass


def parse_colour(s):
    s = s.strip()
    if s in NAMED:
        return tuple(c / 255 for c in NAMED[s])
    m = re.fullmatch(r"#([0-9a-fA-F]{3}|[0-9a-fA-F]{6})", s)
    if not m:
        raise SvgError(f"unsupported fill {s!r}")
    h = m.group(1)
    if len(h) == 3:
        h = "".join(c * 2 for c in h)
    return tuple(int(h[i : i + 2], 16) / 255 for i in (0, 2, 4))


def num(s, what):
    try:
        return float(s)
    except (TypeError, ValueError):
        raise SvgError(f"bad number {s!r} for {what}") from None


def check_attrs(el, allowed, tag):
    extra = set(el.attrib) - allowed
    if extra:
        raise SvgError(f"<{tag}> attribute(s) not supported: {sorted(extra)}")


def parse_path(d):
    """Returns a list of closed polygons (lists of (x, y))."""
    toks = re.findall(r"[A-Za-z]|[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?", d)
    if "".join(toks) != re.sub(r"[\s,]", "", d):
        raise SvgError(f"unparsed characters in path data {d!r}")
    polys, cur, cmd, i = [], None, None, 0
    x = y = 0.0

    def take():
        nonlocal i
        if i >= len(toks) or toks[i].isalpha():
            raise SvgError(f"missing coordinate after {cmd} in {d!r}")
        i += 1
        return float(toks[i - 1])

    while i < len(toks):
        t = toks[i]
        if t.isalpha():
            if t not in "MHVLZ":
                raise SvgError(f"path command {t!r} not supported (absolute M H V L Z only)")
            cmd = t
            i += 1
            if cmd == "Z":
                if cur:
                    polys.append(cur)
                    x, y = cur[0]
                cur = None
                continue
        elif cmd is None or cmd == "Z":
            raise SvgError(f"coordinate without a command in {d!r}")
        if cmd == "M":
            if cur:
                polys.append(cur)
            x, y = take(), take()
            cur = [(x, y)]
            cmd = "L"  # extra pairs after M are line-tos
            continue
        if cur is None:
            cur = [(x, y)]
        if cmd == "H":
            x = take()
        elif cmd == "V":
            y = take()
        elif cmd == "L":
            x, y = take(), take()
        cur.append((x, y))
    if cur:
        polys.append(cur)
    return [p for p in polys if len(p) >= 3]


def parse_svg(path):
    """Returns (viewbox size, [(kind, colour, geometry)])."""
    root = ET.parse(path).getroot()
    if root.tag != NS + "svg":
        raise SvgError(f"{path}: root is not <svg>")
    check_attrs(root, {"viewBox", "width", "height"}, "svg")
    vb = [num(v, "viewBox") for v in root.get("viewBox", "").replace(",", " ").split()]
    if len(vb) != 4 or vb[0] or vb[1] or vb[2] != vb[3] or vb[2] <= 0:
        raise SvgError(f"{path}: need a square viewBox at 0 0, got {root.get('viewBox')!r}")
    shapes = []
    for el in root:
        tag = el.tag[len(NS) :] if el.tag.startswith(NS) else el.tag
        if tag == "rect":
            check_attrs(el, {"x", "y", "width", "height", "rx", "fill"}, tag)
            g = [num(el.get(k, "0"), k) for k in ("x", "y", "width", "height", "rx")]
            shapes.append(("rect", parse_colour(el.get("fill", "#000")), g))
        elif tag == "path":
            check_attrs(el, {"d", "fill", "fill-rule"}, tag)
            if el.get("fill-rule") != "evenodd":
                raise SvgError(f"{path}: <path> needs fill-rule=\"evenodd\"")
            shapes.append(("path", parse_colour(el.get("fill", "#000")), parse_path(el.get("d", ""))))
        else:
            raise SvgError(f"{path}: element <{tag}> not supported")
        if len(el):
            raise SvgError(f"{path}: <{tag}> must not have children")
    return vb[2], shapes


def add_rect_cov(cov, n, x0, y0, x1, y1):
    """Adds the exact area of [x0,x1]x[y0,y1] inside each pixel to cov."""
    x0, y0, x1, y1 = max(x0, 0.0), max(y0, 0.0), min(x1, float(n)), min(y1, float(n))
    if x1 <= x0 or y1 <= y0:
        return
    for py in range(int(math.floor(y0)), int(math.ceil(y1))):
        hy = min(y1, py + 1) - max(y0, py)
        if hy <= 0:
            continue
        row = py * n
        for px in range(int(math.floor(x0)), int(math.ceil(x1))):
            hx = min(x1, px + 1) - max(x0, px)
            if hx > 0:
                cov[row + px] += hx * hy


def path_coverage(polys, s, n):
    edges = []
    ys = set()
    for p in polys:
        pts = [(x * s, y * s) for x, y in p]
        for a, b in zip(pts, pts[1:] + pts[:1]):
            ys.add(a[1])
            if a[1] != b[1]:
                edges.append((a, b))
    cov = [0.0] * (n * n)
    ys = sorted(ys)
    for ya, yb in zip(ys, ys[1:]):
        span = [e for e in edges if min(e[0][1], e[1][1]) <= ya and max(e[0][1], e[1][1]) >= yb]
        if not span:
            continue
        if all(a[0] == b[0] for a, b in span):
            xs = sorted(a[0] for a, _ in span)
            for xa, xb in zip(xs[0::2], xs[1::2]):
                add_rect_cov(cov, n, xa, ya, xb, yb)
            continue
        k = max(1, math.ceil((yb - ya) * SLOPE_SLICES))
        for j in range(k):
            s0 = ya + (yb - ya) * j / k
            s1 = ya + (yb - ya) * (j + 1) / k
            ym = (s0 + s1) / 2
            xs = sorted(a[0] + (b[0] - a[0]) * (ym - a[1]) / (b[1] - a[1]) for a, b in span)
            for xa, xb in zip(xs[0::2], xs[1::2]):
                add_rect_cov(cov, n, xa, s0, xb, s1)
    return [min(c, 1.0) for c in cov]


def rect_coverage(g, s, n):
    x0, y0, w, h, r = (v * s for v in g)
    x1, y1 = x0 + w, y0 + h
    r = max(0.0, min(r, w / 2, h / 2))
    cov = [0.0] * (n * n)
    add_rect_cov(cov, n, x0, y0, x1, y1)
    if r == 0:
        return cov

    def inside(x, y):
        cx = min(max(x, x0 + r), x1 - r)
        cy = min(max(y, y0 + r), y1 - r)
        return (x - cx) ** 2 + (y - cy) ** 2 <= r * r

    boxes = [(x0, y0), (x1 - r, y0), (x0, y1 - r), (x1 - r, y1 - r)]
    done = set()
    for bx, by in boxes:
        for py in range(max(0, math.floor(by)), min(n, math.ceil(by + r))):
            for px in range(max(0, math.floor(bx)), min(n, math.ceil(bx + r))):
                if (px, py) in done:
                    continue
                done.add((px, py))
                hits = 0
                for j in range(CORNER_SS):
                    sy = py + (j + 0.5) / CORNER_SS
                    if not y0 <= sy <= y1:
                        continue
                    for i in range(CORNER_SS):
                        sx = px + (i + 0.5) / CORNER_SS
                        if x0 <= sx <= x1 and inside(sx, sy):
                            hits += 1
                cov[py * n + px] = hits / (CORNER_SS * CORNER_SS)
    return cov


def render(svg, n):
    """Rasterizes svg at n x n pixels. Returns RGBA bytes, straight alpha."""
    size, shapes = parse_svg(svg)
    s = n / size
    canvas = [[0.0, 0.0, 0.0, 0.0] for _ in range(n * n)]  # premultiplied
    for kind, col, g in shapes:
        cov = rect_coverage(g, s, n) if kind == "rect" else path_coverage(g, s, n)
        for px, c in zip(canvas, cov):
            if c <= 0:
                continue
            k = 1 - c
            px[0] = col[0] * c + px[0] * k
            px[1] = col[1] * c + px[1] * k
            px[2] = col[2] * c + px[2] * k
            px[3] = c + px[3] * k
    out = bytearray()
    for r, g, b, a in canvas:
        if a <= 0:
            out += b"\0\0\0\0"
            continue
        out += bytes(min(255, round(v / a * 255)) for v in (r, g, b))
        out.append(round(a * 255))
    return bytes(out)


def png(n, rgba):
    stride = n * 4
    raw = b"".join(b"\x00" + rgba[y * stride : (y + 1) * stride] for y in range(n))

    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", n, n, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def ico(entries):
    """entries: [(size, png bytes)] -> ICO bytes with PNG-compressed images."""
    hdr = struct.pack("<HHH", 0, 1, len(entries))
    off = 6 + 16 * len(entries)
    dirs, data = b"", b""
    for n, im in entries:
        dirs += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(im), off + len(data))
        data += im
    return hdr + dirs + data


def main():
    pngs = {n: png(n, render(SRC / name, n)) for n, name in SOURCES.items()}
    res = ROOT / "crates" / "gravesnip" / "res"
    media = ROOT / "docs" / "media"
    (res / "app.ico").write_bytes(ico(sorted(pngs.items())))
    (res / "app-256.png").write_bytes(pngs[256])
    (media / "icon-256.png").write_bytes(pngs[256])
    (media / "icon.svg").write_bytes((SRC / MASTER).read_bytes())
    for n in sorted(pngs):
        print(f"{n:>3} px  {SOURCES[n]:<18} {len(pngs[n]):>6} bytes")


if __name__ == "__main__":
    try:
        main()
    except SvgError as e:
        sys.exit(f"make_icon: {e}")
