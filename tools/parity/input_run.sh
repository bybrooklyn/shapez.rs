#!/usr/bin/env bash
# Feeds the same input scripts to upstream and to shapez.rs on the same
# savegame and compares what came of them: the camera, the selected
# building, the shop and every building on the map.
#
#   UPSTREAM=/path/to/built/shapez-ce xvfb-run -a -s "-screen 0 1600x900x24" \
#       tools/parity/input_run.sh OUTDIR [SCRIPT.txt...]
#
# Scripts default to tools/parity/input/*.txt. PARITY_SCENE picks the
# savegame (a parity_shot scene, `fresh` by default).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
out=${1:?usage: input_run.sh OUTDIR [SCRIPT...]}
shift
scripts=("$@")
[ ${#scripts[@]} -eq 0 ] && scripts=("$here"/input/*.txt)
: "${UPSTREAM:?set UPSTREAM to a built shapez CE checkout}"
mkdir -p "$out"
out=$(cd "$out" && pwd)
cargo build -q --release -p shapez-app --example parity_shot --example input_replay \
    --manifest-path "$repo/Cargo.toml"
shot="$repo/target/release/examples/parity_shot"
replay="$repo/target/release/examples/input_replay"
status=0
for script in "${scripts[@]}"; do
    name=$(basename "$script" .txt)
    dir="$out/$name"
    rm -rf "$dir"
    mkdir -p "$dir/ours/shapez-ce/saves" "$dir/upstream/shapez-ce/saves"
    "$shot" save "${PARITY_SCENE:-fresh}" "$dir/ours/shapez-ce/saves"
    cp "$dir/ours/shapez-ce/saves/"* "$dir/upstream/shapez-ce/saves/"
    SHOT_DIR="$dir/ours" "$replay" "$dir/ours/shapez-ce/saves" "$script" > "$dir/ours.json"
    SHOT_DIR="$dir/upstream" node "$here/upstream_input.mjs" "$dir/upstream" "$script" > "$dir/upstream.json"
    python3 "$here/input_compare.py" "$name" "$dir/upstream.json" "$dir/ours.json" || status=1
done
exit $status
