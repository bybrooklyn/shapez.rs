# sheet.py DIR OUT x y w h [zoom]: one row per frame (up-*.png / ours-*.png): CE | ours | diff x4, labelled.
import sys, glob, os
import numpy as np
from PIL import Image, ImageDraw
d, out = sys.argv[1:3]
x, y, w, h = map(int, sys.argv[3:7])
z = int(sys.argv[7]) if len(sys.argv) > 7 else 2
rows = []
import re
key = lambda f: [int(t) if t.isdigit() else t for t in re.split(r"(\d+)", os.path.basename(f))]
for up in sorted(glob.glob(os.path.join(d, "up-*.png")), key=key):
    tag = os.path.basename(up)[3:-4]
    ours = os.path.join(d, "ours-" + tag + ".png")
    if not os.path.exists(ours):
        continue
    a = np.asarray(Image.open(up).convert("RGB"), dtype=np.int16)[y:y+h, x:x+w]
    b = np.asarray(Image.open(ours).convert("RGB"), dtype=np.int16)[y:y+h, x:x+w]
    diff = np.abs(a - b).max(axis=2)
    dd = np.clip(diff * 4, 0, 255).astype(np.uint8)
    dd = np.stack([dd, dd // 4, dd // 4], axis=2)
    gap = np.full((h, 4, 3), 255, np.uint8)
    row = np.concatenate([a.astype(np.uint8), gap, b.astype(np.uint8), gap, dd], axis=1)
    im = Image.fromarray(row).resize((row.shape[1] * z, h * z), Image.NEAREST)
    lab = Image.new("RGB", (im.width, 18), (30, 30, 30))
    pct = (diff > 8).mean() * 100
    ImageDraw.Draw(lab).text((4, 3), f"{tag}   CE | ours | diff   {pct:.1f}% of pixels differ by >8/255", fill=(230, 230, 230))
    rows += [np.asarray(lab), np.asarray(im)]
Image.fromarray(np.concatenate(rows, axis=0)).save(out)
