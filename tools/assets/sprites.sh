#!/usr/bin/env bash
# Builds crates/render/res/sprites.pack from CE's sprites
# (crates/render/assets, or $SHAPEZ_UPSTREAM): every static sprite of the
# atlas at the size the game draws it, in one lossless WebP
# (crates/render/src/sprite_pack.rs has the format). Run it after changing
# a sprite or how sprites are shrunk; a test compares the pack with the
# files. Needs cwebp (the webp package).
set -euo pipefail
cd "$(dirname "$0")/../.."
tmp=$(mktemp -d)
trap 'rm -r "$tmp"' EXIT
pack=crates/render/res/sprites.pack
# The program won't build without a pack: an empty one will do here.
[ -e "$pack" ] || printf 'SZSP\0\0\0\0' > "$pack"
cargo run --release -p shapez-render --example sprite_sheet -- "$tmp"
# -exact keeps the pixels as they are where alpha is 0.
cwebp -quiet -lossless -exact -z 9 -m 6 -q 100 "$tmp/sheet.png" -o "$tmp/sheet.webp"
cat "$tmp/head.bin" "$tmp/sheet.webp" > "$pack"
echo "$pack: $(stat -c %s "$pack") bytes"
