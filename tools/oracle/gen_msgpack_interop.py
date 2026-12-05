"""Writes tests/fixtures/save_msgpack_interop.bin: the last savegame dump of
every scenario in save_oracle.json, encoded by an independent msgpack
implementation (the one vendored in pip), so the Rust encoder's bytes can be
checked against another encoder's, not only against itself.

msgpack-python follows the same rules as upstream's @msgpack/msgpack for
JSON-like data: the smallest integer encoding, float64 for other numbers,
fixstr/str8/str16/str32, fixarray/array16/array32 and fixmap/map16/map32.
JavaScript numbers that are safe integers encode as integers there, so they
are turned into Python ints here.

File format: for each scenario, a u32 (little endian) byte count, then the
bytes.

Run: python3 tools/oracle/gen_msgpack_interop.py
"""

import json
import struct
from pathlib import Path

from pip._vendor import msgpack

ROOT = Path(__file__).resolve().parents[2]
MAX_SAFE = 2**53 - 1


def js(v):
    if isinstance(v, float) and v.is_integer() and abs(v) <= MAX_SAFE:
        return int(v)
    if isinstance(v, list):
        return [js(x) for x in v]
    if isinstance(v, dict):
        return {k: js(x) for k, x in v.items()}
    return v


doc = json.loads((ROOT / "tests/fixtures/save_oracle.json").read_text())
out = bytearray()
for scenario in doc["scenarios"]:
    dumps = [op["result"] for op in scenario["ops"] if op["op"] == "save"]
    data = msgpack.packb(js(dumps[-1]), use_bin_type=True)
    out += struct.pack("<I", len(data)) + data
(ROOT / "tests/fixtures/save_msgpack_interop.bin").write_bytes(out)
print(len(doc["scenarios"]), "dumps,", len(out), "bytes")
