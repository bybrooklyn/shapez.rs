# crop.py UP OURS OUT x y w h [zoom]: CE / ours / amplified diff, side by side, zoomed.
import sys
import numpy as np
from PIL import Image
up, ours, out = sys.argv[1:4]
x, y, w, h = map(int, sys.argv[4:8])
z = int(sys.argv[8]) if len(sys.argv) > 8 else 2
a = np.asarray(Image.open(up).convert("RGB"), dtype=np.int16)[y:y+h, x:x+w]
b = np.asarray(Image.open(ours).convert("RGB"), dtype=np.int16)[y:y+h, x:x+w]
d = np.clip(np.abs(a - b).max(axis=2) * 4, 0, 255).astype(np.uint8)
dd = np.stack([d, d // 4, d // 4], axis=2)
row = np.concatenate([a.astype(np.uint8), np.full((h, 4, 3), 255, np.uint8), b.astype(np.uint8), np.full((h, 4, 3), 255, np.uint8), dd], axis=1)
im = Image.fromarray(row)
im = im.resize((im.width * z, im.height * z), Image.NEAREST)
im.save(out)
