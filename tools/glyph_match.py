"""Finds the Segoe Fluent Icons glyphs that look most like an icon crop.

usage: python -I glyph_match.py <image.png> <x0,y0,x1,y1> [more boxes...] [--size 16] [--out sheet.png]

Each box is cropped from the image (icon on a plain background), turned
into an ink mask, and compared with every glyph of the installed font
rendered at the same size (masks aligned by their bounding boxes, score =
intersection over union). Prints the five best code points per box and can
write a sheet showing the crop next to the candidates.
"""
import sys
from PIL import Image, ImageDraw, ImageFont, ImageOps

FONT = r"C:\Windows\Fonts\SegoeIcons.ttf"

def mask_of(img, thresh=None):
    g = ImageOps.grayscale(img)
    px = list(g.getdata())
    bg = sorted(px)[len(px) // 2] if thresh is None else thresh
    # ink = pixels far from the median (background) value
    m = Image.new("L", g.size)
    m.putdata([255 if abs(v - bg) > 40 else 0 for v in px])
    bb = m.getbbox()
    return m.crop(bb) if bb else None

def norm(m, n=24):
    return m.resize((n, n), Image.BILINEAR).point(lambda v: 255 if v > 100 else 0)

def iou(a, b):
    pa, pb = a.getdata(), b.getdata()
    inter = sum(1 for x, y in zip(pa, pb) if x and y)
    union = sum(1 for x, y in zip(pa, pb) if x or y)
    return inter / union if union else 0

def glyphs(size):
    f = ImageFont.truetype(FONT, size * 4)
    out = []
    for cp in list(range(0xE700, 0xF8FF)):
        if f.getmask(chr(cp)).getbbox() is None:
            continue
        im = Image.new("L", (size * 6, size * 6), 0)
        ImageDraw.Draw(im).text((size, size), chr(cp), font=f, fill=255)
        bb = im.getbbox()
        if not bb:
            continue
        g = im.crop(bb)
        out.append((cp, g, (bb[2] - bb[0]) / max(1, bb[3] - bb[1])))
    return out

def main(argv):
    size, out_path, boxes = 16, None, []
    it = iter(argv[1:])
    for a in it:
        if a == "--size": size = int(next(it))
        elif a == "--out": out_path = next(it)
        else: boxes.append(tuple(int(v) for v in a.split(",")))
    img = Image.open(argv[0]).convert("RGB")
    cands = glyphs(size)
    normed = [(cp, norm(g), r) for cp, g, r in cands]
    rows = []
    for box in boxes:
        m = mask_of(img.crop(box))
        if m is None:
            print(box, "no ink"); continue
        ar = m.width / max(1, m.height)
        nm = norm(m)
        scored = sorted(((iou(nm, g) - 0.3 * abs(r - ar) / max(r, ar), cp) for cp, g, r in normed), reverse=True)[:5]
        print(box, " ".join(f"U+{cp:04X}:{s:.2f}" for s, cp in scored))
        rows.append((img.crop(box), [cp for _, cp in scored]))
    if out_path and rows:
        f = ImageFont.truetype(FONT, 32)
        sheet = Image.new("RGB", (60 * 6, 60 * len(rows)), (32, 32, 32))
        d = ImageDraw.Draw(sheet)
        for i, (crop, cps) in enumerate(rows):
            sheet.paste(crop.resize((48, int(48 * crop.height / crop.width))), (6, i * 60 + 6))
            for j, cp in enumerate(cps):
                d.text((66 + j * 60, i * 60 + 8), chr(cp), font=f, fill=(255, 255, 255))
                d.text((66 + j * 60, i * 60 + 46), f"{cp:04X}", fill=(180, 180, 180))
        sheet.save(out_path)

if __name__ == "__main__":
    main(sys.argv[1:])
