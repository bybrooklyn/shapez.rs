"""Writes savegame files the way shapez CE writes them, for the shapez-save
tests: tests/fixtures/savegame_ce.bin (a game: the last dump of the
busy_processors scenario in save_oracle.json) and
tests/fixtures/savegames_ce.bin (a savegame list, version 1001, to test the
migration).

The data is encoded with an independent msgpack implementation (the one
vendored in pip) and compressed by Node's CompressionStream("gzip"), the
same web API upstream's compression worker uses.

Run: python3 tools/oracle/gen_savegame_files.py
"""

import json
import subprocess
from pathlib import Path

from pip._vendor import msgpack

ROOT = Path(__file__).resolve().parents[2]
MAX_SAFE = 2**53 - 1

GZIP = """
const chunks = [];
for await (const c of process.stdin) chunks.push(c);
const out = new Response(new Blob([Buffer.concat(chunks)]).stream()
    .pipeThrough(new CompressionStream("gzip")));
process.stdout.write(Buffer.from(await out.arrayBuffer()));
"""


def js(v):
    if isinstance(v, float) and v.is_integer() and abs(v) <= MAX_SAFE:
        return int(v)
    if isinstance(v, list):
        return [js(x) for x in v]
    if isinstance(v, dict):
        return {k: js(x) for k, x in v.items()}
    return v


def gzip_like_upstream(data):
    return subprocess.run(
        ["node", "--input-type=module", "-e", GZIP],
        input=data, capture_output=True, check=True,
    ).stdout


doc = json.loads((ROOT / "tests/fixtures/save_oracle.json").read_text())
scenario = next(s for s in doc["scenarios"] if s["name"] == "busy_processors")
dump = [op["result"] for op in scenario["ops"] if op["op"] == "save"][-1]

# Key order as Savegame.updateData builds shadowData.
game = {"dump": js(dump), "lastUpdate": 1764950400000, "version": 1010, "mods": []}
listing = {
    "version": 1001,
    "savegames": [
        {"lastUpdate": 1764950400000, "version": 1010,
         "internalId": "3b1f9f5e-5d0c-4a57-9a43-5d0f2d1c0e11", "level": 14},
        {"lastUpdate": 1764864000000, "version": 1010,
         "internalId": "a7c2e0d4-1111-4f00-8e22-0123456789ab", "level": 3},
    ],
}
for name, value in [("savegame_ce.bin", game), ("savegames_ce.bin", listing)]:
    data = gzip_like_upstream(msgpack.packb(value, use_bin_type=True))
    (ROOT / "tests/fixtures" / name).write_bytes(data)
    print(name, len(data), "bytes")
