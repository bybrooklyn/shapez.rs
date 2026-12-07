#!/usr/bin/env bash
# press.sh OUT NAME X Y  (main menu): hover and press frames from both games.
# env: SAVES=dir (savegames for both), CLICKS (CE selectors first), PRE (ours steps first)
export UPSTREAM=/home/claude/shapez-ce PLAYWRIGHT=/home/claude/pw/node_modules/playwright/index.mjs DISPLAY=:99
out=$1; name=$2; x=$3; y=$4
d=$out/$name; rm -rf $d; mkdir -p $d/cfg/shapez-ce/saves $d/saves
[ -n "${SAVES:-}" ] && cp -r $SAVES/. $d/cfg/shapez-ce/saves/ && cp -r $SAVES/. $d/saves/
repo=/home/claude/shapez.rs
up=(); ours=(run 3000 ${PRE:-})
[ -n "${PRE:-}" ] && ours+=(move 1278 718 run 1500)
up+=(snap $d/up-0idle.png); ours+=(snap $d/ours-0idle.png)
up+=(move $x $y); ours+=(move $x $y)
prev=0
for t in 0 40 80 120 200; do up+=(at $t $d/up-1hover$t.png); [ $t -gt $prev ] && ours+=(run $((t-prev))); ours+=(snap $d/ours-1hover$t.png); prev=$t; done
up+=(run 300 down $x $y); ours+=(run 300 down $x $y); prev=0
for t in 0 40 80 120; do up+=(at $t $d/up-2press$t.png); [ $t -gt $prev ] && ours+=(run $((t-prev))); ours+=(snap $d/ours-2press$t.png); prev=$t; done
up+=(run 300 snap $d/up-3held.png); ours+=(run 300 snap $d/ours-3held.png)
# drag off while held: the press cancels
up+=(move $((${x%.*}+150)) $y at 0 $d/up-4left0.png run 300 snap $d/up-4left300.png); ours+=(move $((${x%.*}+150)) $y snap $d/ours-4left0.png run 300 snap $d/ours-4left300.png)
MAIN_MENU=1 node $repo/tools/parity/upstream_press.mjs $d/cfg "${up[@]}" > $d/up.log 2>&1
$repo/target/release/examples/menu_shot $d/saves $d/ours-last.png 0 1280 720 "${ours[@]}" > $d/ours.log 2>&1
