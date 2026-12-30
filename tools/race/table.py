#!/usr/bin/env python3
"""Reads the race's logs and prints the result to paste back.

    table.py LOG... [--gpu GPU_LOG]

Every log holds `@race|...` lines from `meter.rs` (several runs of both
games); each figure is the best run's, as the disturbances of a desktop
only ever add time. GPU_LOG is `nvidia-smi`'s load over time.
"""
import collections
import datetime
import sys


def gpu_log(path):
    """[(seconds since 1970, percent busy)]"""
    out = []
    try:
        lines = open(path).read().splitlines()
    except OSError:
        return out
    for line in lines:
        try:
            when, busy = line.split(",")[:2]
            t = datetime.datetime.strptime(when.strip(), "%Y/%m/%d %H:%M:%S.%f").timestamp()
            out.append((t, float(busy.strip().rstrip("%").strip())))
        except ValueError:
            continue
    return out


def main():
    args = sys.argv[1:]
    gpu = []
    if "--gpu" in args:
        i = args.index("--gpu")
        gpu = gpu_log(args[i + 1])
        del args[i:i + 2]
    runs = collections.defaultdict(list)
    views, sizes = [], set()
    for path in args:
        for line in open(path, errors="replace"):
            if not line.startswith("@race|"):
                continue
            f = line.strip().split("|")
            game, view = f[1], f[2]
            mean, median, p99, worst, cpu, main_cpu, software, start, length = map(float, f[5:14])
            if view not in views:
                views.append(view)
            sizes.add((game, f[3]))
            load = [b for t, b in gpu if start + 0.3 <= t <= start + length]
            runs[game, view].append({
                "mean": mean, "median": median, "p99": p99, "cpu": cpu, "software": software,
                "gpu": sum(load) / len(load) / 100 * mean if load else None})

    def best(game, view, key):
        values = [r[key] for r in runs[game, view] if r[key] is not None]
        return min(values) if values else None

    software = any(r["software"] > 0.01 for rs in runs.values() for r in rs)
    print("Windows: " + ", ".join(f"{g} {s}" for g, s in sorted(sizes)))
    counts = {len(r) for r in runs.values()}
    print(f"Runs of each: {'/'.join(map(str, sorted(counts)))}. Milliseconds a frame, less is better;")
    print("shapez.rs / the rival, vsync off.")
    if software:
        print("NO GRAPHICS CARD: the frames were drawn in software, so 'whole frame' is mostly that.")
    third = "software gfx" if software else "graphics card"
    columns = [("whole frame", "median"), ("slowest 1%", "p99"), ("processor", "cpu"),
               (third, "software" if software else "gpu")]
    print()
    print(f"{'view':24}" + "".join(f"{name:>19}" for name, _ in columns) + "  faster by")
    for view in views:
        row = f"{view:24}"
        for _, key in columns:
            a, b = best("shapez.rs", view, key), best("rival", view, key)
            show = lambda v: "-" if v is None else f"{v:.2f}"
            row += f"{show(a) + ' / ' + show(b):>19}"
        a, b = best("shapez.rs", view, "median"), best("rival", view, "median")
        if a and b:
            row += f"  {b / a:.1f}x" if a <= b else f"  BEHIND {a / b:.1f}x"
        print(row)


if __name__ == "__main__":
    main()
