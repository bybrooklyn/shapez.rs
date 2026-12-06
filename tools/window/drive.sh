#!/bin/bash
# Plays the real game window for a few seconds with xdotool under a virtual
# display and saves screenshots: tools/window/drive.sh OUTDIR
# Needs Xvfb (xvfb-run), xdotool and ImageMagick's `import`. Run it as
#   xvfb-run -a -s "-screen 0 1280x720x24" tools/window/drive.sh OUTDIR
set -eu
OUT=${1:?usage: drive.sh OUTDIR}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
BIN=$ROOT/target/debug/shapez
mkdir -p "$OUT"
SAVES=$(mktemp -d)
"$BIN" --saves "$SAVES" --new > "$OUT/log.txt" 2>&1 & G=$!
sleep 6
WID=$(xdotool search --name shapez.rs | head -1)
xdotool windowfocus --sync "$WID"
import -window root "$OUT/1-start.png"
# '1' and a drag: a line of belts.
xdotool key 1; sleep 0.5
xdotool mousemove 800 150; sleep 0.3
xdotool mousedown 1; sleep 0.2
for x in 840 880 920 960 1000 1040; do xdotool mousemove $x 150; sleep 0.15; done
xdotool mouseup 1; sleep 0.5
xdotool mousemove 1040 250; sleep 0.5
import -window root "$OUT/2-belts.png"
# Escape, then a right click deletes one; W moves the camera.
xdotool key Escape; sleep 0.3
xdotool mousemove 880 150 click 3; sleep 0.5
xdotool keydown w; sleep 1; xdotool keyup w; sleep 0.5
import -window root "$OUT/3-deleted-moved.png"
xdotool key f; sleep 1
import -window root "$OUT/4-shop.png"
xdotool key Escape; sleep 0.5
xdotool mousemove 640 360 click --repeat 3 --delay 100 5; sleep 1
import -window root "$OUT/5-zoomed-out.png"
# Closing saves; opening again continues the game.
xdotool windowclose "$WID" 2>/dev/null || kill $G
wait $G || true
"$BIN" --saves "$SAVES" >> "$OUT/log.txt" 2>&1 & G=$!
sleep 5
import -window root "$OUT/6-reopened.png"
kill $G
rm -rf "$SAVES"
echo "screenshots in $OUT"
