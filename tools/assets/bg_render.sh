#!/usr/bin/env bash
# Builds crates/render/res/bg_render.pack: upstream's main menu background
# video (res/bg_render.webm) as JPEG frames, blurred and shrunk ahead of
# time so the game needs no video decoder.
#
# Upstream draws the video at its natural size (1508x940) behind the main
# menu with `filter: blur(1rem)` at 40% opacity; 1rem is 13.68 px at
# 1280x720, so the frames are blurred by that much and kept at a quarter of
# the size, which the blur leaves nothing to lose at.
#
# The video's frame rate varies (repeated frames were dropped), so each
# frame keeps its time. The pack: "SZBG", u32 frame count, u32 width,
# u32 height, u32 length of the loop in ms, then per frame its u32 time in
# ms, a u32 length and that many bytes of JPEG (all little endian).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
src=${SHAPEZ_UPSTREAM:-$repo/upstream/shapez-community-edition}/res/bg_render.webm
tmp=$(mktemp -d)
trap 'rm -r "$tmp"' EXIT
ffmpeg -v error -i "$src" -vf "gblur=sigma=13.68,scale=377:235:flags=area" \
    -fps_mode passthrough -q:v 4 "$tmp/f%04d.jpg"
ffprobe -v error -select_streams v:0 -show_entries frame=pts_time -of csv=p=0 "$src" \
    > "$tmp/times.txt"
python3 - "$tmp" "$repo/crates/render/res/bg_render.pack" <<'PY'
import os, struct, sys
src, dst = sys.argv[1], sys.argv[2]
frames = sorted(f for f in os.listdir(src) if f.endswith(".jpg"))
times = [round(float(t) * 1000) for t in open(os.path.join(src, "times.txt")).read().split()]
assert len(times) == len(frames), (len(times), len(frames))
# The last frame shows for one 60 Hz frame before the loop restarts.
loop = times[-1] + 17
with open(dst, "wb") as out:
    out.write(b"SZBG" + struct.pack("<IIII", len(frames), 377, 235, loop))
    for t, f in zip(times, frames):
        data = open(os.path.join(src, f), "rb").read()
        out.write(struct.pack("<II", t, len(data)) + data)
print(dst, len(frames), "frames", os.path.getsize(dst), "bytes")
PY
