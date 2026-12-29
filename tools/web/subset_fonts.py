#!/usr/bin/env python3
"""Makes the fallback fonts the browser build draws with.

A page can't use the computer's own fonts the way the desktop build does
(render/src/fallback.rs), so the text that Barlow lacks (Cyrillic, Greek,
Arabic, Hebrew, Chinese, Japanese and Korean, and a few symbols) would show
as boxes. This cuts Google's Noto fonts (SIL Open Font License 1.1) down to
the characters the game's translations and language names use, into
crates/render/assets/fonts/fallback/. The Latin, Arabic, Hebrew and symbol
ones are
built into the module; the four CJK ones (each ~630 kB) are copied next to
the page and fetched once the game has started.

Run it again after the translations change. Needs fontTools
(pip install fonttools) and the Noto fonts (Debian/Ubuntu: fonts-noto-core
and fonts-noto-cjk); the paths below are where those packages put them.
"""
import glob
import os

from fontTools import subset
from fontTools.ttLib import TTCollection, TTFont

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
ASSETS = os.path.join(ROOT, "crates", "render", "assets")
OUT = os.path.join(ASSETS, "fonts", "fallback")
NOTO = "/usr/share/fonts/truetype/noto/"
NOTO_CJK = "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"


def cut(font, chars, out):
    """Keeps `chars` (those the font has) with their shaping rules."""
    cmap = font.getBestCmap()
    keep = sorted(ord(c) for c in chars if ord(c) in cmap)
    options = subset.Options()
    options.layout_features = ["*"]
    options.name_IDs = ["*"]
    options.notdef_outline = True
    options.hinting = False
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes=keep)
    subsetter.subset(font)
    font.save(os.path.join(OUT, out))
    print(f"{out}: {len(keep)} characters, {os.path.getsize(os.path.join(OUT, out))} bytes")
    return {chr(u) for u in keep}


def main():
    text = ""
    for path in sorted(glob.glob(os.path.join(ASSETS, "translations", "*.yaml"))):
        with open(path, encoding="utf-8") as f:
            text += f.read()
    # The language chooser's names.
    with open(os.path.join(ROOT, "crates", "render", "src", "translations.rs"), encoding="utf-8") as f:
        text += f.read()
    # Much of the interface is shown in capitals (CSS text-transform).
    text += text.upper() + text.lower()
    barlow = TTFont(os.path.join(ASSETS, "fonts", "Barlow-Regular.ttf")).getBestCmap()
    need = {c for c in set(text) if ord(c) > 32 and ord(c) not in barlow}
    os.makedirs(OUT, exist_ok=True)
    need -= cut(TTFont(NOTO + "NotoSans-Regular.ttf"), need, "NotoSans-subset.ttf")
    need -= cut(TTFont(NOTO + "NotoSansArabic-Regular.ttf"), need, "NotoSansArabic-subset.ttf")
    need -= cut(TTFont(NOTO + "NotoSansHebrew-Regular.ttf"), need, "NotoSansHebrew-subset.ttf")
    # Symbols none of those has (the rotate arrows).
    arrows = TTFont(os.path.join(ASSETS, "fonts", "ShapezArrows.ttf")).getBestCmap()
    need = {c for c in need if ord(c) not in arrows}
    math = TTFont(NOTO + "NotoSansMath-Regular.ttf")
    symbols = {c for c in need if ord(c) in math.getBestCmap() and ord(c) < 0x2E80}
    need -= cut(math, symbols, "NotoSansMath-subset.ttf")
    # Each language draws Han characters the way its region writes them,
    # so each region's face gets every CJK character.
    for index, region in enumerate(["JP", "KR", "SC", "TC"]):
        font = TTCollection(NOTO_CJK).fonts[index]
        cut(font, need, f"NotoSansCJK{region}-subset.otf")


if __name__ == "__main__":
    main()
