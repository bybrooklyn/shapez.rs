#!/usr/bin/env python3
"""Writes the factory the drawing race looks at, as the original game's
savegame object in plain JSON, which both ports import.

    factory.py OUT.json [COLUMNS ROWS]

Production lines side by side with no gap: a storage of one shape, two
belts into a cutter, a rotator on each half, a stacker, and a belt into a
trash. Nothing is copied from either port's own benchmarks. Belts start
empty; the race runs the game a minute first.
"""
import json
import sys

SHAPES = ["CuRuSuWu", "CuCuCuCu", "RuRuRuRu", "SuCuSuCu",
          "CrRgSbWy", "RpRpRpRp", "CuCuCuCu:RuRuRuRu", "WuWuWuWu"]
BELT, CUTTER, ROTATOR, ROTATOR_CCW, STACKER, TRASH, STORAGE = 1, 9, 11, 12, 14, 20, 21
# The top left corner, clear of the hub.
LEFT, TOP = 30, 20


def main():
    out = sys.argv[1]
    columns = int(sys.argv[2]) if len(sys.argv) > 2 else 120
    rows = int(sys.argv[3]) if len(sys.argv) > 3 else 12
    entities = []

    def place(code, x, y, **parts):
        spot = {"origin": {"x": x, "y": y}, "rotation": 0, "originalRotation": 0, "code": code}
        entities.append({"uid": len(entities) + 1,
                         "components": {"StaticMapEntity": spot, **parts}})

    for row in range(rows):
        for column in range(columns):
            x, y = LEFT + 2 * column, TOP + 25 * row
            shape = SHAPES[(column + 3 * row) % len(SHAPES)]
            place(TRASH, x, y)
            for dy in range(1, 6):
                place(BELT, x, y + dy)
            place(STACKER, x, y + 6)
            for side in (0, 1):
                for dy in (7, 8, 9, 11, 12, 13, *range(15, 23)):
                    place(BELT, x + side, y + dy)
            place(ROTATOR, x, y + 10)
            place(ROTATOR_CCW, x + 1, y + 10)
            place(CUTTER, x, y + 14)
            place(STORAGE, x, y + 23, Storage={
                "storedCount": 4000000000, "storedItem": {"$": "shape", "data": shape}})
    save = {
        "version": 1010,
        "stats": {"failedMam": False, "trashedCount": 0, "usedInverseRotater": False},
        "lastUpdate": 0,
        "mods": [],
        "dump": {
            "camera": {"zoomLevel": 1, "center": {"x": 0, "y": 0}},
            "time": {"timeSeconds": 0, "speed": {"$": "regular", "data": {}}, "realtimeSeconds": 0},
            "map": {"seed": 1},
            "gameMode": {"$": "regularMode", "data": {}},
            "entityMgr": {"nextUid": len(entities) + 1},
            "hubGoals": {"level": 1, "storedShapes": {},
                         "upgradeLevels": {"belt": 0, "miner": 0, "processors": 0, "painting": 0}},
            "pinnedShapes": {"shapes": []},
            "waypoints": {"waypoints": []},
            "entities": entities,
            "beltPaths": [],
            "modExtraData": {},
        },
    }
    with open(out, "w") as f:
        json.dump(save, f, separators=(",", ":"))
    print(f"{len(entities)} buildings")


if __name__ == "__main__":
    main()
