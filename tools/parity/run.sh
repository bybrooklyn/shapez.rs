#!/usr/bin/env bash
# Screenshots scenes in upstream and in shapez.rs from the same savegame and
# diffs them. Run under Xvfb for the upstream side:
#
#   UPSTREAM=/path/to/built/shapez-ce xvfb-run -a -s "-screen 0 1600x900x24" \
#       tools/parity/run.sh OUTDIR [SCENE...]
#
# Scenes: fresh, factory, blueprints, wires (see
# crates/app/examples/parity_shot.rs).
# $PARITY_SETTINGS (id=value,...) gives both games the same app settings;
# $PARITY_OPEN (shop, statistics, signal, viewer:KEY, intro:LEVEL, unlock:LEVEL) opens that dialog in both;
# $PARITY_LAYER=wires shows the wires layer in both; $PARITY_ZOOM
# sets both cameras' zoom level; $PARITY_CAMERA=x,y both cameras' center; $PARITY_PLACE (id or id:variant) picks a
# building for placement in both; $PARITY_REWARDS (reward keys) grants
# rewards in both.
# README.md says how to build upstream for this.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
out=${1:?usage: run.sh OUTDIR [SCENE...]}
shift
scenes=("$@")
[ ${#scenes[@]} -eq 0 ] && scenes=(fresh factory)
: "${UPSTREAM:?set UPSTREAM to a built shapez CE checkout}"
mkdir -p "$out"
out=$(cd "$out" && pwd)
cargo build -q --release -p shapez-app --example parity_shot --manifest-path "$repo/Cargo.toml"
shot="$repo/target/release/examples/parity_shot"
for scene in "${scenes[@]}"; do
    cfg="$out/$scene/config"
    rm -rf "$out/$scene"
    mkdir -p "$cfg/shapez-ce/saves"
    "$shot" save "$scene" "$cfg/shapez-ce/saves"
    "$shot" shot "$cfg/shapez-ce/saves" "$out/$scene/ours.png"
    setup=${SETUP:-}
    case "${PARITY_OPEN:-}" in
        shop) setup="root.hud.parts.shop.show();$setup" ;;
        statistics) setup="root.hud.parts.statistics.show();$setup" ;;
        pause) setup="root.hud.parts.settingsMenu.show();$setup" ;;
        viewer:*) setup="root.hud.signals.viewShapeDetailsRequested.dispatch(root.shapeDefinitionMgr.getShapeFromShortKey('${PARITY_OPEN#viewer:}'));$setup" ;;
        unlock:*) setup="root.hud.parts.unlockNotification.showForLevel(${PARITY_OPEN#unlock:},root.gameMode.getLevelDefinitions()[${PARITY_OPEN#unlock:}-1].reward);$setup" ;;
        intro:*) setup="root.hubGoals.level=${PARITY_OPEN#intro:};root.hud.parts.unlockNotification.requestClose();$setup" ;;
        signal) setup="root.hud.parts.constantSignalEdit.editConstantSignal([...root.entityMgr.entities.values()].find(e=>e.components.ConstantSignal),{deleteOnCancel:false});$setup" ;;
    esac
    if [ "${PARITY_LAYER:-}" = wires ]; then
        setup="root.currentLayer='wires';root.signals.editModeChanged.dispatch('wires');$setup"
    fi
    for reward in ${PARITY_REWARDS:+${PARITY_REWARDS//,/ }}; do
        setup="${setup}root.hubGoals.gainedRewards.add('$reward');"
    done
    if [ -n "${PARITY_PLACE:-}" ]; then
        id=${PARITY_PLACE%%:*}
        variant=default
        [[ "$PARITY_PLACE" == *:* ]] && variant=${PARITY_PLACE#*:}
        place="const p=root.hud.parts.buildingPlacer;p.startSelection(root.hud.parts.buildingsToolbar.buildingHandles['$id'].metaBuilding);p.setVariant('$variant');p.rerenderVariants();"
        setup="$setup$place"
    fi
    if [ -n "${PARITY_CAMERA:-}" ]; then
        setup="root.camera.center.x=${PARITY_CAMERA%%,*};root.camera.center.y=${PARITY_CAMERA#*,};root.camera.desiredCenter=null;$setup"
    fi
    [ -n "${PARITY_ZOOM:-}" ] && setup="root.camera.zoomLevel=$PARITY_ZOOM;root.camera.desiredZoom=null;$setup"
    SETUP="$setup" node "$here/upstream_shot.mjs" "$cfg" "$out/$scene/upstream.png" > "$out/$scene/upstream.json"
    echo "== $scene"
    python3 "$here/compare.py" "$out/$scene/upstream.png" "$out/$scene/ours.png" "$out/$scene/diff"
done
