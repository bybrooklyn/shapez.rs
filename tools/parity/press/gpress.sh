#!/usr/bin/env bash
# gpress.sh OUT NAME X Y SCENE  (in game): hover and press frames from both games.
# env: PARITY_OPEN etc. as run.sh (only shop/statistics/pause/viewer/unlock via SETUP here)
export UPSTREAM=/home/claude/shapez-ce PLAYWRIGHT=/home/claude/pw/node_modules/playwright/index.mjs DISPLAY=:99
out=$1; name=$2; x=$3; y=$4; scene=$5
repo=/home/claude/shapez.rs; shot=$repo/target/release/examples/parity_shot
d=$out/$name; rm -rf $d; mkdir -p $d/cfg/shapez-ce/saves
$shot save $scene $d/cfg/shapez-ce/saves > /dev/null
setup=""
case "${PARITY_OPEN:-}" in
  shop) setup="root.hud.parts.shop.show();" ;;
  statistics) setup="root.hud.parts.statistics.show();" ;;
  pause) setup="root.hud.parts.settingsMenu.show();" ;;
  viewer:*) setup="root.hud.signals.viewShapeDetailsRequested.dispatch(root.shapeDefinitionMgr.getShapeFromShortKey('${PARITY_OPEN#viewer:}'));" ;;
  unlock:*) setup="root.hud.parts.unlockNotification.showForLevel(${PARITY_OPEN#unlock:},root.gameMode.getLevelDefinitions()[${PARITY_OPEN#unlock:}-1].reward);" ;;
esac
[ -n "${PARITY_PLACE:-}" ] && setup="$setup;root.hud.parts.buildingPlacer.startSelection(root.hud.parts.buildingsToolbar.buildingHandles['$PARITY_PLACE'].metaBuilding);"
up=(); ours=()
up+=(snap $d/up-0idle.png); ours+=(snap $d/ours-0idle.png)
up+=(move $x $y); ours+=(move $x $y)
prev=0
for t in 0 40 80 120 200; do up+=(at $t $d/up-1hover$t.png); [ $t -gt $prev ] && ours+=(run $((t-prev))); ours+=(snap $d/ours-1hover$t.png); prev=$t; done
up+=(run 300 down $x $y); ours+=(run 300 down $x $y); prev=0
for t in 0 40 80 120; do up+=(at $t $d/up-2press$t.png); [ $t -gt $prev ] && ours+=(run $((t-prev))); ours+=(snap $d/ours-2press$t.png); prev=$t; done
up+=(run 300 snap $d/up-3held.png); ours+=(run 300 snap $d/ours-3held.png)
up+=(move $((${x%.*}+${DRAG:-150})) $y at 0 $d/up-4left0.png run 300 snap $d/up-4left300.png); ours+=(move $((${x%.*}+${DRAG:-150})) $y snap $d/ours-4left0.png run 300 snap $d/ours-4left300.png)
SETUP="$setup" node $repo/tools/parity/upstream_press.mjs $d/cfg "${up[@]}" > $d/up.log 2>&1
PARITY_STEPS="${ours[*]}" $shot shot $d/cfg/shapez-ce/saves $d/ours-last.png > $d/ours.log 2>&1
ls $d | grep -c png
