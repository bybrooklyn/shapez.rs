#!/usr/bin/env bash
# Builds the browser version into target/web: shapez_web.js, its .wasm and
# index.html. Serve that folder over HTTP (any static server, for example
# `python3 -m http.server -d target/web`) and open it.
#
# Needs: rustup target add wasm32-unknown-unknown
#        cargo install wasm-bindgen-cli --version <the wasm-bindgen in Cargo.lock>
#        python3
set -euo pipefail
cd "$(dirname "$0")/../.."
want=$(grep -A1 '^name = "wasm-bindgen"$' Cargo.lock | sed -n 's/^version = "\(.*\)"/\1/p')
have=$(wasm-bindgen --version 2>/dev/null | awk '{print $2}')
if [ "$have" != "$want" ]; then
  echo "need wasm-bindgen-cli $want (have ${have:-none}):" >&2
  echo "  cargo install wasm-bindgen-cli --version $want --locked" >&2
  exit 1
fi
cargo build --profile browser -p shapez-web --target wasm32-unknown-unknown
out=target/web
mkdir -p "$out"
wasm-bindgen --target web --no-typescript --out-dir "$out" \
  target/wasm32-unknown-unknown/browser/shapez_web.wasm
python3 tools/web/shorten_names.py "$out/shapez_web_bg.wasm"
cp tools/web/index.html "$out/index.html"
cp tools/web/favicon.png "$out/favicon.png"
# The music, streamed by the page's audio element (116 MB, so not built
# into the module).
rm -rf target/web/music
cp -r crates/render/assets/res_raw/sounds/music "$out/music"
# What the module leaves out (FETCHED_ON_THE_WEB in
# crates/render/build.rs, which lists the files), fetched by the page once
# the game has started or when it's needed.
rm -rf "$out/res" "$out/res_raw" "$out/translations"
# (Cargo 1.9x moved a package's build folders from build/NAME-HASH to
# build/NAME/HASH.)
list=$(find target/wasm32-unknown-unknown/browser/build/ -path '*shapez-render*/out/web_files.txt' -printf '%T@ %p\n' | sort -rn | head -n 1 | cut -d' ' -f2-)
while IFS=$'\t' read -r name file; do
  mkdir -p "$out/$(dirname "$name")"
  cp "$file" "$out/$name"
done < "$list"
# The Chinese, Japanese and Korean fonts (render/src/fallback.rs), fetched
# by the page when they're needed, with their license.
rm -rf target/web/fonts
mkdir -p target/web/fonts
cp crates/render/assets/fonts/fallback/*.otf crates/render/assets/fonts/fallback/OFL.txt target/web/fonts/
echo "built $out (serve it over HTTP and open index.html)"
