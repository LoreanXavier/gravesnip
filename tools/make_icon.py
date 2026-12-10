"""Draws the gravesnip app icon (our own design) and writes a multi-size ICO.

Rounded tile with a blue to teal diagonal gradient, four white corner
brackets (a selection) and a solid rounded block in the middle (the snip).
Only the standard library is used; shapes are supersampled for antialiasing.
"""
import struct, sys, zlib

def lerp(a, b, t):
    return a + (b - a) * t

def inside_rrect(x, y, x0, y0, x1, y1, r):
    if x < x0 or x > x1 or y < y0 or y > y1:
        return False
    cx = min(max(x, x0 + r), x1 - r)
    cy = min(max(y, y0 + r), y1 - r)
    return (x - cx) ** 2 + (y - cy) ** 2 <= r * r

def shape(u, v):
    """u, v in 0..1. Returns (r, g, b, a) in 0..1 for one sample."""
    if not inside_rrect(u, v, 0.03, 0.03, 0.97, 0.97, 0.22):
        return None
    t = (u + v) / 2
    c0, c1 = (0x0F / 255, 0x5C / 255, 0xC9 / 255), (0x1E / 255, 0xC0 / 255, 0xD6 / 255)
    col = tuple(lerp(c0[i], c1[i], t) for i in range(3))
    white = (1.0, 1.0, 1.0)
    # corner brackets
    m0, m1, arm, w = 0.20, 0.80, 0.17, 0.065
    for (cx, cy, sx, sy) in ((m0, m0, 1, 1), (m1, m0, -1, 1), (m0, m1, 1, -1), (m1, m1, -1, -1)):
        hx0, hx1 = sorted((cx, cx + sx * arm)); hy0, hy1 = sorted((cy, cy + sy * w))
        vx0, vx1 = sorted((cx, cx + sx * w)); vy0, vy1 = sorted((cy, cy + sy * arm))
        if inside_rrect(u, v, hx0, hy0, hx1, hy1, 0.02) or inside_rrect(u, v, vx0, vy0, vx1, vy1, 0.02):
            return white + (1.0,)
    if inside_rrect(u, v, 0.36, 0.40, 0.64, 0.60, 0.05):
        return white + (1.0,)
    return col + (1.0,)

def render(n, ss=4):
    rows = []
    for y in range(n):
        row = bytearray()
        for x in range(n):
            acc = [0.0, 0.0, 0.0, 0.0]
            for j in range(ss):
                for i in range(ss):
                    s = shape((x + (i + 0.5) / ss) / n, (y + (j + 0.5) / ss) / n)
                    if s:
                        for k in range(3):
                            acc[k] += s[k] * s[3]
                        acc[3] += s[3]
            a = acc[3] / (ss * ss)
            if a > 0:
                rgb = [acc[k] / acc[3] for k in range(3)]
            else:
                rgb = [0, 0, 0]
            row += bytes([round(rgb[0] * 255), round(rgb[1] * 255), round(rgb[2] * 255), round(a * 255)])
        rows.append(bytes(row))
    return rows

def png(n, rows):
    raw = b"".join(b"\x00" + r for r in rows)
    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", n, n, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))

def main(out_ico, out_png):
    sizes = [16, 20, 24, 32, 40, 48, 64, 256]
    imgs = [png(n, render(n)) for n in sizes]
    hdr = struct.pack("<HHH", 0, 1, len(sizes))
    off = 6 + 16 * len(sizes)
    dirs, data = b"", b""
    for n, im in zip(sizes, imgs):
        dirs += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(im), off + len(data))
        data += im
    open(out_ico, "wb").write(hdr + dirs + data)
    open(out_png, "wb").write(imgs[-1])

if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
