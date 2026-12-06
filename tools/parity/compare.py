#!/usr/bin/env python3
"""Compares two screenshots of the same frame, upstream's and shapez.rs's.

    compare.py UPSTREAM.png OURS.png OUT_PREFIX

Prints how many pixels differ (by more than 8 of 255 on any channel, which
skips the few-levels noise of two anti-aliasers) and the mean difference,
for the whole frame and for a grid of regions, and writes
OUT_PREFIX-side.png (upstream | ours | difference x4).
"""
import sys

import numpy as np
from PIL import Image

THRESHOLD = 8


def load(path):
    return np.asarray(Image.open(path).convert("RGB")).astype(np.int16)


def main():
    up_path, ours_path, prefix = sys.argv[1:4]
    up, ours = load(up_path), load(ours_path)
    if up.shape != ours.shape:
        sys.exit(f"sizes differ: {up.shape} vs {ours.shape}")
    diff = np.abs(up - ours).max(axis=2)
    bad = diff > THRESHOLD
    h, w = diff.shape
    print(f"whole frame: {bad.mean() * 100:.2f}% of pixels differ, mean {diff.mean():.2f}")
    rows, cols = 3, 4
    for r in range(rows):
        cells = []
        for c in range(cols):
            y0, y1 = r * h // rows, (r + 1) * h // rows
            x0, x1 = c * w // cols, (c + 1) * w // cols
            cells.append(f"{bad[y0:y1, x0:x1].mean() * 100:6.2f}%")
        print("  " + " ".join(cells))
    heat = np.clip(diff * 4, 0, 255).astype(np.uint8)
    heat = np.stack([heat, heat // 3, heat // 3], axis=2)
    side = np.concatenate([up.astype(np.uint8), ours.astype(np.uint8), heat], axis=1)
    Image.fromarray(side).save(f"{prefix}-side.png")


if __name__ == "__main__":
    main()
