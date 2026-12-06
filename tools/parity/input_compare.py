"""Compares the state upstream and shapez.rs reached from the same input.

    input_compare.py NAME UPSTREAM.json OURS.json

Buildings, the selection and the shop must match exactly. The camera may
differ a little: inputs land on frame boundaries that differ by a few
milliseconds between a real browser and the replay.
"""

import json
import sys

name, up_path, ours_path = sys.argv[1:4]
with open(up_path) as f:
    up = json.loads(f.read().strip().splitlines()[-1])
with open(ours_path) as f:
    ours = json.load(f)

problems = []
for key in ("selected", "shop", "menu", "stats", "stats_view", "dialogs"):
    if up[key] != ours[key]:
        problems.append(f"{key}: upstream {up[key]!r}, ours {ours[key]!r}")
ue = [tuple(e) for e in up["entities"]]
oe = [tuple(e) for e in ours["entities"]]
if ue != oe:
    only_up = sorted(set(ue) - set(oe))
    only_ours = sorted(set(oe) - set(ue))
    problems.append(f"buildings: only upstream {only_up}, only ours {only_ours}")
if abs(up["zoom"] - ours["zoom"]) > 0.02 * up["zoom"]:
    problems.append(f"zoom: upstream {up['zoom']:.4f}, ours {ours['zoom']:.4f}")
# In screen pixels at upstream's zoom.
dx = (up["center"][0] - ours["center"][0]) * up["zoom"]
dy = (up["center"][1] - ours["center"][1]) * up["zoom"]
if (dx * dx + dy * dy) ** 0.5 > 12:
    problems.append(
        f"camera: upstream {up['center']}, ours {ours['center']} ({dx:.1f}, {dy:.1f} px apart)"
    )

if problems:
    print(f"DIFF {name}")
    for p in problems:
        print(f"  {p}")
    sys.exit(1)
print(f"same {name}  (camera {dx:.1f}, {dy:.1f} px apart, {len(ue)} buildings)")
