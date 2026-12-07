#!/usr/bin/env python3
"""Measures a running app's process tree: PSS (MB) and CPU (% of one core)."""
import os, sys, time, subprocess, json

HZ = os.sysconf("SC_CLK_TCK")

def children(pid):
    out = [pid]
    try:
        for tid in os.listdir(f"/proc/{pid}/task"):
            with open(f"/proc/{pid}/task/{tid}/children") as f:
                for c in f.read().split():
                    out += children(int(c))
    except FileNotFoundError:
        pass
    return out

def pss(pids):
    total = 0
    for p in pids:
        try:
            with open(f"/proc/{p}/smaps_rollup") as f:
                for line in f:
                    if line.startswith("Pss:"):
                        total += int(line.split()[1])
        except (FileNotFoundError, ProcessLookupError, PermissionError):
            pass
    return total / 1024

def cpu(pids):
    t = 0
    for p in pids:
        try:
            with open(f"/proc/{p}/stat") as f:
                parts = f.read().rsplit(")", 1)[1].split()
                t += int(parts[11]) + int(parts[12])
        except (FileNotFoundError, ProcessLookupError):
            pass
    return t / HZ

def sample(root, seconds):
    """Peak and mean PSS and CPU % over `seconds`."""
    pids = children(root)
    c0, w0 = cpu(pids), time.time()
    peaks, vals = 0, []
    end = w0 + seconds
    while time.time() < end:
        pids = children(root)
        v = pss(pids)
        vals.append(v)
        peaks = max(peaks, v)
        time.sleep(0.5)
    pids = children(root)
    c1, w1 = cpu(pids), time.time()
    return {"pss_mean": sum(vals) / len(vals), "pss_peak": peaks,
            "cpu": 100 * (c1 - c0) / (w1 - w0), "procs": len(pids)}

if __name__ == "__main__":
    print(json.dumps(sample(int(sys.argv[1]), float(sys.argv[2]))))
