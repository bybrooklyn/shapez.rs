#!/usr/bin/env python3
"""Startup, memory, CPU and frame rate of shapez.rs and shapez CE on the
same saves, at 1280x720 on one X display (see docs/PERFORMANCE.md).

usage: DISPLAY=:99 RS=... CE=... PLAYWRIGHT=... SAVES=... run.py OUT.json

RS is a shapez.rs binary, CE a packaged CE (`shapezio`), PLAYWRIGHT
Playwright's index.mjs, SAVES a folder holding `fresh/` and `bench/`, each
an XDG config folder with `shapez-ce/saves` (the same games for both: CE's
`.bin` files and ours; `parity_shot fresh|bench` writes them)."""
import json, os, subprocess, sys, time, shutil, tempfile
sys.path.insert(0, os.path.dirname(__file__))
from measure import sample

RS = os.environ["RS"]
CE = os.environ["CE"]
PW = os.environ["PLAYWRIGHT"]
SAVES = os.environ["SAVES"]
DRIVE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "ce_drive.mjs")
SETTLE, WINDOW, STARTS = 8, 20, 3

def fresh_copy(save):
    d = tempfile.mkdtemp(prefix="res-")
    shutil.copytree(f"{SAVES}/{save}/config", f"{d}/config")
    return d

def rs_start(save, game):
    times = []
    for _ in range(STARTS):
        d = fresh_copy(save)
        args = [RS, "--saves", f"{d}/config/shapez-ce/saves", "--frames", "1"]
        if game: args.insert(3, "--continue")
        t = time.time(); subprocess.run(args, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
        times.append(time.time() - t); shutil.rmtree(d)
    return sorted(times)[len(times) // 2]

def rs_fps(save, game, frames=240):
    d = fresh_copy(save)
    args = [RS, "--saves", f"{d}/config/shapez-ce/saves", "--frames", str(frames)]
    if game: args.insert(3, "--continue")
    t = time.time(); subprocess.run(args, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
    shutil.rmtree(d)
    return frames / (time.time() - t - rs_start(save, game))

def rs_run(save, game):
    d = fresh_copy(save)
    args = [RS, "--saves", f"{d}/config/shapez-ce/saves"] + (["--continue"] if game else [])
    p = subprocess.Popen(args, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(SETTLE)
    r = sample(p.pid, WINDOW)
    p.terminate(); p.wait(); shutil.rmtree(d)
    return r

def ce_launch(save, game):
    d = fresh_copy(save)
    env = dict(os.environ, EXE=CE, PLAYWRIGHT=PW)
    if game: env["GAME"] = "1"
    p = subprocess.Popen(["node", DRIVE, f"{d}/config"], env=env, stdin=subprocess.PIPE,
                         stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    pid, menu, ingame = None, None, None
    for line in p.stdout:
        k, v = line.split()[:2]
        if k == "PID": pid = int(v)
        if k == "MENU": menu = int(v) / 1000
        if k == "GAME": ingame = int(v) / 1000
        if k == "MENU" and not game or k == "GAME": break
    return p, pid, menu, ingame, d

def ce_fps(p):
    for line in p.stdout:
        if line.startswith("FPS"): return float(line.split()[1])

def ce_close(p, d):
    p.stdin.close(); p.wait(timeout=60); shutil.rmtree(d, ignore_errors=True)

def ce_start(save, game):
    vals = []
    for _ in range(STARTS):
        p, pid, menu, ingame, d = ce_launch(save, game)
        vals.append(menu + (ingame or 0)); ce_close(p, d)
    return sorted(vals)[len(vals) // 2]

def ce_run(save, game):
    p, pid, menu, ingame, d = ce_launch(save, game)
    time.sleep(SETTLE)
    r = sample(pid, WINDOW)
    r["fps"] = ce_fps(p)
    ce_close(p, d)
    return r

out = {}
for save in ["fresh", "bench"]:
    for game in [False, True]:
        key = f"{save}-{'game' if game else 'menu'}"
        if not game and save == "bench":
            continue  # the menu is the same with either save
        out[key] = {
            "rs_start": rs_start(save, game), "rs": rs_run(save, game),
            "rs_fps": rs_fps(save, game),
            "ce_start": ce_start(save, game), "ce": ce_run(save, game),
        }
        print(key, json.dumps(out[key]), flush=True)
json.dump(out, open(sys.argv[1], "w"), indent=1)
