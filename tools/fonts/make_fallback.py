#!/usr/bin/env python3
"""Builds crates/render/assets/fonts/ShapezArrows.ttf, the fallback font for
the few characters upstream's UI shows that Barlow lacks (arrows and the key
symbols of `getStringForKeyCode`). A browser falls back to a system font for
them; this is a subset of DejaVu Sans, renamed as the Bitstream Vera license
asks for modified fonts (its license text stays in the name table).

    make_fallback.py [/path/to/DejaVuSans.ttf]
"""
import sys
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

CHARS = [
    0x2190, 0x2191, 0x2192, 0x2193,  # ← ↑ → ↓ (shop, hints)
    0x21EA,  # ⇪ Shift
    0x232B,  # ⌫ Backspace
    0x23CE,  # ⏎ Enter
    0x2B05, 0x2B06, 0x27A1, 0x2B07,  # ⬅ ⬆ ➡ ⬇ arrow keys
]
NAME = "Shapez Arrows"

src = sys.argv[1] if len(sys.argv) > 1 else "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"
out = Path(__file__).resolve().parents[2] / "crates/render/assets/fonts/ShapezArrows.ttf"
font = TTFont(src)
options = subset.Options()
options.name_IDs = ["*"]
options.name_languages = ["*"]
options.layout_features = []
options.notdef_outline = True
sub = subset.Subsetter(options)
sub.populate(unicodes=CHARS)
sub.subset(font)
for rec in font["name"].names:
    if rec.nameID in (1, 4, 16):
        rec.string = NAME
    elif rec.nameID == 6:
        rec.string = NAME.replace(" ", "")
    elif rec.nameID == 3:
        rec.string = NAME + ": subset of DejaVu Sans"
font.save(out)
print(f"wrote {out}: {len(CHARS)} characters")
