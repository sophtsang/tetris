#!/usr/bin/env python3
"""Summarizes Part 5 results: one row per run in results/summary.csv, plus
graphs in results/plots/ comparing every mode across N.

Usage: gce/analyze.py [results-dir]      (default: results)

Each run directory is results/<mode>-n<N>/ as written by run-test.sh.
"""

import csv
import io
import math
import re
import sys
import tarfile
from collections import defaultdict
from pathlib import Path


def percentile(values, p):
    if not values:
        return math.nan
    values = sorted(values)
    k = (len(values) - 1) * p / 100
    lo, hi = math.floor(k), math.ceil(k)
    return values[lo] + (values[hi] - values[lo]) * (k - lo)


def mean(values):
    return sum(values) / len(values) if values else math.nan


def server_files(run):
    """Yields (relative path, text) for every file in server.tgz."""
    tgz = run / "server.tgz"
    if not tgz.exists():
        return
    with tarfile.open(tgz) as tar:
        for member in tar.getmembers():
            if member.isfile():
                name = member.name.split("/", 2)[-1]  # drop results/<run>/
                yield name, tar.extractfile(member).read().decode()


def cpu_per_second(text, command="tetris-server"):
    """Total %CPU of all `command` processes for each pidstat sample."""
    totals = defaultdict(float)
    columns = None
    for line in text.splitlines():
        if line.startswith("#"):
            columns = line[1:].split()
            continue
        fields = line.split()
        if columns and len(fields) == len(columns) and fields[-1] == command:
            row = dict(zip(columns, fields))
            totals[row["Time"]] += float(row["%CPU"])
    return list(totals.values())


def summarize(run):
    mode, n = re.fullmatch(r"(.+)-n(\d+)", run.name).groups()
    intervals, lateness, games = [], [], 0
    queue_ms, fun = [], []
    rss_mb, pss_mb, threads, procs = [], [], [], []
    cpu = []
    for name, text in server_files(run):
        if name.startswith("ticks/"):
            games += 1
            for line in text.splitlines():
                _, interval, late = line.split()
                intervals.append(int(interval) / 1000)
                lateness.append(int(late) / 1000)
        elif name == "match-stats.csv":
            for row in csv.reader(io.StringIO(text)):
                queue_ms += [int(row[1]) / 1000, int(row[2]) / 1000]
                fun.append(float(row[3]))
        elif name == "memory.csv":
            for row in csv.DictReader(io.StringIO(text)):
                if int(row["processes"]) == 0:
                    continue
                procs.append(int(row["processes"]))
                threads.append(int(row["threads"]))
                rss_mb.append(int(row["rss_kb"]) / 1024)
                pss_mb.append(int(row["pss_kb"]) / 1024)
        elif name == "cpu.txt":
            cpu = cpu_per_second(text)

    client_cpu = []
    for path in run.glob("load-c*-cpu.txt"):
        client_cpu += cpu_per_second(path.read_text(), "load-generator")

    active, errors, bot_games = [], 0, 0
    for path in sorted(run.glob("load-c*.csv")):
        rows = list(csv.DictReader(path.open()))
        # the first row is still ramping up; the tail after the deadline drains
        busy = [float(r["active_pct"]) for r in rows[1:] if int(r["queued"]) + int(r["playing"]) > 0]
        active += busy
        if rows:
            errors += int(rows[-1]["errors"])
            bot_games += int(rows[-1]["bot_games"])

    return {
        "mode": mode,
        "n": int(n),
        "games": games,
        "interval_p50_ms": percentile(intervals, 50),
        "interval_p99_ms": percentile(intervals, 99),
        "interval_max_ms": max(intervals, default=math.nan),
        "lateness_p50_ms": percentile(lateness, 50),
        "lateness_p99_ms": percentile(lateness, 99),
        "lateness_max_ms": max(lateness, default=math.nan),
        "late_1ms_pct": 100 * sum(l > 1 for l in lateness) / len(lateness) if lateness else math.nan,
        "late_tick_pct": 100 * sum(l > 1000 / 60 for l in lateness) / len(lateness) if lateness else math.nan,
        "queue_p50_ms": percentile(queue_ms, 50),
        "queue_p99_ms": percentile(queue_ms, 99),
        "fun_mean": mean(fun),
        "rss_peak_mb": max(rss_mb, default=math.nan),
        "pss_peak_mb": max(pss_mb, default=math.nan),
        "threads_peak": max(threads, default=0),
        "processes_peak": max(procs, default=0),
        "cpu_mean_pct": mean(cpu),
        "cpu_peak_pct": max(cpu, default=math.nan),
        "client_cpu_mean_pct": mean(client_cpu),
        "client_cpu_peak_pct": max(client_cpu, default=math.nan),
        "active_mean_pct": mean(active),
        "bot_games": bot_games,
        "client_errors": errors,
    }


def plot(rows, out):
    import matplotlib

    matplotlib.use("Agg")
    import matplotlib.pyplot as plt

    out.mkdir(exist_ok=True)
    graphs = [
        ("lateness_p99_ms", "p99 tick lateness (ms)"),
        ("interval_p99_ms", "p99 tick interval (ms)"),
        ("pss_peak_mb", "peak memory, summed PSS (MB)"),
        ("cpu_mean_pct", "mean CPU (%, 200 = both vCPUs)"),
        ("queue_p99_ms", "p99 queue time (ms)"),
        ("fun_mean", "mean fun score"),
        ("client_cpu_mean_pct", "mean client VM load-generator CPU (%, per VM summed)"),
    ]
    by_mode = defaultdict(list)
    for row in rows:
        by_mode[row["mode"]].append(row)
    for key, label in graphs:
        fig, ax = plt.subplots(figsize=(6, 4))
        for mode, runs in sorted(by_mode.items()):
            runs.sort(key=lambda r: r["n"])
            ax.plot([r["n"] for r in runs], [r[key] for r in runs], marker="o", label=mode)
        ax.set_xscale("log")
        ax.set_xlabel("N (bots)")
        ax.set_ylabel(label)
        ax.grid(True, alpha=0.3)
        ax.legend()
        fig.tight_layout()
        fig.savefig(out / f"{key}.png", dpi=150)
        plt.close(fig)


def main():
    results = Path(sys.argv[1] if len(sys.argv) > 1 else "results")
    runs = [d for d in results.iterdir() if d.is_dir() and re.fullmatch(r".+-n\d+", d.name)]
    if not runs:
        sys.exit(f"no <mode>-n<N> runs in {results}")
    rows = sorted((summarize(run) for run in runs), key=lambda r: (r["mode"], r["n"]))

    with (results / "summary.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=list(rows[0]))
        writer.writeheader()
        for row in rows:
            writer.writerow({k: f"{v:.3f}" if isinstance(v, float) else v for k, v in row.items()})

    keys = ["mode", "n", "games", "lateness_p99_ms", "pss_peak_mb", "cpu_mean_pct",
            "queue_p99_ms", "fun_mean", "client_cpu_mean_pct", "active_mean_pct",
            "client_errors"]
    print("  ".join(f"{k:>15}" for k in keys))
    for row in rows:
        print("  ".join(f"{row[k]:>15.2f}" if isinstance(row[k], float) else f"{row[k]:>15}" for k in keys))

    plot(rows, results / "plots")
    print(f"\nWrote {results / 'summary.csv'} and {results / 'plots'}/")


if __name__ == "__main__":
    main()
