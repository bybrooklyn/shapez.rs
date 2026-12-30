#!/usr/bin/env python3
"""shorten_names.py MODULE.wasm: shortens the function names kept in the
module for error reports (its "name" section), in place: without the
crates' hashes, and cut to what tells functions apart. A visitor downloads
them with the game; whole, they were a tenth of it."""
import re, sys

LONGEST = 72


def leb(data, at):
    value = shift = 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 0x7F) << shift
        shift += 7
        if byte < 0x80:
            return value, at


def to_leb(value):
    out = bytearray()
    while True:
        byte = value & 0x7F
        value >>= 7
        out.append(byte | (0x80 if value else 0))
        if not value:
            return bytes(out)


def shorten(name):
    name = re.sub(r"\[[0-9a-f]{8,}\]", "", name.decode("utf-8", "replace"))
    name = name.replace("core::", "").replace("alloc::", "")
    return name.encode()[:LONGEST].decode("utf-8", "ignore").encode()


def names(section):
    """The section with its function names (subsection 1) shortened and its
    other subsections (locals, types, ...) left out."""
    at, out = 0, bytearray()
    while at < len(section):
        kind = section[at]
        size, at = leb(section, at + 1)
        body, at = section[at : at + size], at + size
        if kind != 1:
            continue
        count, i = leb(body, 0)
        new = bytearray(to_leb(count))
        for _ in range(count):
            index, i = leb(body, i)
            size, i = leb(body, i)
            name = shorten(body[i : i + size])
            i += size
            new += to_leb(index) + to_leb(len(name)) + name
        out += bytes([kind]) + to_leb(len(new)) + new
    return bytes(out)


path = sys.argv[1]
data = open(path, "rb").read()
assert data[:4] == b"\0asm", f"{path} is not a wasm module"
out, at = bytearray(data[:8]), 8
while at < len(data):
    start, kind = at, data[at]
    size, at = leb(data, at + 1)
    body, at = data[at : at + size], at + size
    if kind == 0:
        length, i = leb(body, 0)
        if body[i : i + length] == b"name":
            new = body[: i + length] + names(body[i + length :])
            out += b"\0" + to_leb(len(new)) + new
            continue
    out += data[start:at]
open(path, "wb").write(out)
