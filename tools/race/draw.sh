#!/usr/bin/env bash
# Times the drawing of both games on this computer: shapez.rs and the
# rival port (Flyns157/Shapez.rust), one after the other, in their own
# windows, on the same factory and the same nine views, with vsync off.
#
#   tools/race/draw.sh
#
# Everything it downloads, builds and writes stays in target/draw-race of
# this checkout (about 5 GB; delete it whenever). Both games run with a
# home folder of their own in there, so no savegame, setting or cache of
# yours is read or changed. It installs nothing.
#
# RACE_SIZE=2560x1440  the windows' size (a tiling desktop picks its own)
# RACE_ROUNDS=2        runs of each game; the table shows each figure's best
# RACE_MEASURE=3       seconds timed per view, after RACE_SETTLE=1
set -euo pipefail

RIVAL=https://github.com/Flyns157/Shapez.rust
COMMIT=e142bbf35582145a2435c94dc4506d5f7639d9dc
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
work=$repo/target/draw-race
upstream=$repo/upstream/shapez-community-edition
size=${RACE_SIZE:-1920x1080}
rounds=${RACE_ROUNDS:-2}
export RACE_MEASURE=${RACE_MEASURE:-3} RACE_SETTLE=${RACE_SETTLE:-1}

say() { printf '\n== %s\n' "$*"; }
stop() { printf '\n%s\n' "$*" >&2; exit 1; }

# --- What it needs ---------------------------------------------------------
missing=()
for tool in git cargo rustc python3 cc pkg-config; do
    command -v "$tool" >/dev/null || missing+=("$tool")
done
if command -v pkg-config >/dev/null; then
    for lib in alsa libudev wayland-client xkbcommon; do
        pkg-config --exists "$lib" || missing+=("$lib (development files)")
    done
fi
[ ${#missing[@]} -eq 0 ] || stop "Missing: $(IFS=,; echo "${missing[*]}")."
[ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] || stop "Run this from the desktop: it opens windows."
[ "$(printf '%s\n' 1.97.1 "$(rustc --version | cut -d' ' -f2)" | sort -V | head -n 1)" = 1.97.1 ] ||
    stop "The rival needs Rust 1.97.1 or later; this is $(rustc --version)."

mkdir -p "$work"/{home,tmp,logs}

# Runs a command with only what a build or a game needs from this session:
# a home folder of its own, and none of your keys, tokens or settings.
boxed() {
    local keep=() name
    for name in DISPLAY WAYLAND_DISPLAY XAUTHORITY XDG_RUNTIME_DIR XDG_SESSION_TYPE \
        LANG LD_LIBRARY_PATH PKG_CONFIG_PATH VK_ICD_FILENAMES VK_DRIVER_FILES \
        https_proxy HTTPS_PROXY SSL_CERT_FILE RACE_SETTLE RACE_MEASURE RACE_ONLY; do
        [ -z "${!name:-}" ] || keep+=("$name=${!name}")
    done
    local rustup=${RUSTUP_HOME:-$HOME/.rustup}
    if [ -d "$rustup" ]; then
        keep+=("RUSTUP_HOME=$rustup" "RUSTUP_TOOLCHAIN=$toolchain")
    fi
    env -i PATH="$PATH" HOME="$work/home" TMPDIR="$work/tmp" USER=race \
        CARGO_HOME="$work/cargo" CARGO_TARGET_DIR="$work/rival-build" \
        SHAPEZ_JS_ROOT="$upstream" RACE_SIZE="$size" "${keep[@]}" "$@"
}
# The same compiler for both.
toolchain=$(cd "$repo" && { rustup show active-toolchain 2>/dev/null || true; } | cut -d' ' -f1)
toolchain=${toolchain:-stable}

# Runs a step, its output kept in a log and shown only if it fails. (`set -e`
# doesn't reach into a function run this way: they join their steps with &&.)
step() {
    local log=$work/logs/$1.log
    say "$2"
    shift 2
    "$@" >"$log" 2>&1 || { tail -n 25 "$log" >&2; stop "That failed; the whole log is $log"; }
}

# --- Both games ------------------------------------------------------------
if [ ! -e "$upstream/package.json" ]; then
    step upstream "Fetching the original game's files (165 MB)" \
        git -C "$repo" submodule update --init --depth 1 upstream/shapez-community-edition
fi

rival=$work/rival
get_rival() {
    rm -rf "$work/rival.new"
    git init -q "$work/rival.new" &&
        git -C "$work/rival.new" fetch -q --depth 1 "$RIVAL" "$COMMIT" &&
        git -C "$work/rival.new" -c advice.detachedHead=false checkout -q FETCH_HEAD &&
        git -C "$work/rival.new" apply "$here/rival.patch" &&
        mv "$work/rival.new" "$rival"
}
[ -d "$rival" ] || step rival-code "Fetching the rival's code" get_rival
mkdir -p "$rival/crates/shapez_game/src/race"
cmp -s "$here/meter.rs" "$rival/crates/shapez_game/src/race/meter.rs" ||
    cp "$here/meter.rs" "$rival/crates/shapez_game/src/race/meter.rs"

# Its own importer brings the original's pictures in. The community edition
# spells the rotators differently, so they get a second copy under the name
# the rival looks for.
import_pictures() {
    (cd "$rival" && boxed cargo run --release -p xtask -- import-assets) || return 1
    local file
    find "$rival/assets" -name '*rotator*.png' | while read -r file; do
        cp "$file" "$(dirname "$file")/$(basename "$file" | sed 's/rotator/rotater/')"
    done
    touch "$rival/.pictures"
}
[ -e "$rival/.pictures" ] || step rival-pictures "Importing its pictures" import_pictures

build_ours() { (cd "$repo" && cargo build --release -p shapez-app --example draw_race); }
build_rival() { (cd "$rival" && boxed cargo build --release -p shapez_game); }
step build-ours "Building shapez.rs" build_ours
step build-rival "Building the rival (Bevy: the long one, only the first time)" build_rival
ours=${CARGO_TARGET_DIR:-$repo/target}/release/examples/draw_race

factory=$work/factory.json
python3 "$here/factory.py" "$factory" >/dev/null

# --- The race --------------------------------------------------------------
rm -f "$work"/logs/run-*.log "$work/logs/gpu.log"
if command -v nvidia-smi >/dev/null; then
    nvidia-smi --query-gpu=timestamp,utilization.gpu --format=csv,noheader -lms 100 \
        >"$work/logs/gpu.log" 2>/dev/null &
    watcher=$!
    trap 'kill "$watcher" 2>/dev/null || true' EXIT
fi
say "Racing: $((2 * rounds)) windows, about $((2 * rounds)) minutes. Leave the mouse and keyboard alone."
for round in $(seq "$rounds"); do
    step "run-$round-ours" "Round $round: shapez.rs" boxed timeout 300 "$ours" "$factory"
    step "run-$round-rival" "Round $round: the rival" \
        boxed env RACE_FACTORY="$factory" timeout 300 "$work/rival-build/release/shapez_game"
done

# --- The result ------------------------------------------------------------
{
    echo '```'
    echo "Drawing race, $(date +%F), shapez.rs $(git -C "$repo" rev-parse --short HEAD), rival ${COMMIT:0:7}"
    sed -n 's/^model name[^:]*: //p' /proc/cpuinfo | head -n 1
    if command -v nvidia-smi >/dev/null; then
        nvidia-smi --query-gpu=name,driver_version --format=csv,noheader || true
    fi
    echo "Desktop: ${XDG_CURRENT_DESKTOP:-?}, ${XDG_SESSION_TYPE:-?}"
    python3 "$here/table.py" "$work"/logs/run-*.log --gpu "$work/logs/gpu.log"
    echo '```'
} | tee "$work/result.txt"
say "Paste everything between the \`\`\` lines back (it's also in $work/result.txt)."
