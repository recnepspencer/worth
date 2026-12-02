#!/usr/bin/env python3
"""Repeatable --release head-to-head of a WORTH Directory Home against SQLite WAL.

    python scripts/bench_sqlite_parity.py [--worth-bin PATH] [--json-out PATH]

Builds the opt-in `worth_sqlite_parity_probe` testkit binary (cargo build --release)
unless --worth-bin is given, then runs every workload configuration in
alternating passes (WORTH, SQLite, WORTH, SQLite, ...) inside one temporary
directory on the same local disk. SQLite is Python's stdlib C library in WAL
mode (page_size 4096, busy_timeout 5000, cached prepared statements, explicit
BEGIN IMMEDIATE ... COMMIT). synchronous=FULL pairs with WORTH StrictFullSync
and BarrierSync, synchronous=NORMAL with CheckpointSync. Both engines hold the
logical table (id INTEGER PRIMARY KEY, balance INTEGER NOT NULL, label TEXT NOT
NULL) and execute the same statement sequence; every pass verifies both engines
reach the same final-state checksum. SQLite timings include the Python call
overhead of each statement (a few microseconds), which only penalises SQLite.
"""
import argparse
import json
import os
import platform
import shutil
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
QUERY_WORKSPACE = ROOT / "workspaces" / "worth-query"
PROBE = "worth_sqlite_parity_probe"
FNV_OFFSET, FNV_PRIME, MASK = 0xCBF29CE484222325, 0x100000001B3, (1 << 64) - 1
SQLITE_SYNC = {"full": "FULL", "barrier": "FULL", "normal": "NORMAL"}
LATENCY = ("p50_us", "p95_us", "p99_us", "max_us", "mean_us")


def label(row_id):
    return f"account-{row_id:03}"


def checksum(rows):
    """FNV-1a over (id LE u64, balance LE u64, label UTF-8), identical to the probe."""
    value = FNV_OFFSET
    for row_id, balance, text in rows:
        for byte in row_id.to_bytes(8, "little") + balance.to_bytes(8, "little") + text.encode():
            value = ((value ^ byte) * FNV_PRIME) & MASK
    return f"{value:016x}"


def read_id(index, rows):
    return (index * 7919) % rows + 1


def nearest_rank(sorted_us, percent):
    rank = max(1, -(-len(sorted_us) * percent // 100))
    return sorted_us[rank - 1]


def summarize(samples_ns):
    micros = sorted(ns // 1000 for ns in samples_ns)
    return {
        "measured_ops": len(micros), "p50_us": nearest_rank(micros, 50),
        "p95_us": nearest_rank(micros, 95), "p99_us": nearest_rank(micros, 99),
        "max_us": micros[-1], "mean_us": sum(micros) // len(micros),
    }


class SqliteHome:
    """The SQLite side of one parity run on one database file."""

    def __init__(self, path, durability):
        self.path, self.durability, self.commits = path, durability, 0
        self.conn = self.connect()

    def connect(self):
        conn = sqlite3.connect(self.path, isolation_level=None, cached_statements=256)
        conn.execute("PRAGMA page_size = 4096")
        conn.execute("PRAGMA journal_mode = WAL")
        conn.execute("PRAGMA busy_timeout = 5000")
        conn.execute(f"PRAGMA synchronous = {SQLITE_SYNC[self.durability]}")
        return conn

    def seed(self, first, last):
        self.conn.execute("BEGIN IMMEDIATE")
        self.conn.execute("CREATE TABLE IF NOT EXISTS accounts (id INTEGER PRIMARY KEY, "
                          "balance INTEGER NOT NULL, label TEXT NOT NULL)")
        self.insert(first, last)
        self.conn.execute("COMMIT")

    def insert(self, first, last):
        self.conn.executemany("INSERT INTO accounts (id, balance, label) VALUES (?, ?, ?)",
                              ((i, 7 * i, label(i)) for i in range(first, last + 1)))

    def update(self):
        self.commits += 1
        self.conn.execute("BEGIN IMMEDIATE")
        self.conn.execute("UPDATE accounts SET balance = ? WHERE id = 1", (1_000_000 + self.commits,))
        self.conn.execute("COMMIT")

    def read(self, row_id):
        return self.conn.execute("SELECT balance FROM accounts WHERE id = ?", (row_id,)).fetchone()[0]

    def checkpoint(self):
        self.conn.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchall()

    def close(self):
        self.checkpoint()
        self.conn.close()

    def state_checksum(self):
        return checksum(self.conn.execute("SELECT id, balance, label FROM accounts ORDER BY id"))


def timed(operation):
    started = time.perf_counter_ns()
    value = operation()
    return time.perf_counter_ns() - started, value


def run_sqlite(config, location):
    """Mirror of the probe's workloads.rs statement sequence."""
    location.mkdir(parents=True)
    rows, workload = config["rows"], config["workload"]
    home = SqliteHome(str(location / "parity.db"), config["durability"])
    home.seed(1, rows)
    for _ in range(config["checkpoints"]):
        home.update()
        home.checkpoint()
    samples, phases = [], {}
    if workload in ("single_row_update", "sustained_commits_tail"):
        for _ in range(config["warmup"]):
            home.update()
        samples = [timed(home.update)[0] for _ in range(config["measured"])]
    elif workload == "batch_insert":
        def batch():
            home.conn.execute("BEGIN IMMEDIATE")
            home.insert(rows + 1, rows + config["batch"])
            home.conn.execute("COMMIT")
        samples = [timed(batch)[0]]
        rows += config["batch"]
        phases["batch_rows"] = config["batch"]
    elif workload == "point_read_warm":
        reads = sum(home.read(read_id(i, rows)) for i in range(config["warmup"]))
        for index in range(config["measured"]):
            elapsed, balance = timed(lambda: home.read(read_id(index, rows)))
            samples.append(elapsed)
            reads += balance
        phases["reads_sum"] = reads
    elif workload == "cold_reopen_and_first_read":
        for _ in range(config["warmup"]):
            home.update()
        home.close()
        started = time.perf_counter_ns()
        home.conn = home.connect()
        opened = time.perf_counter_ns()
        balance = home.read(max(1, rows // 2))
        finished = time.perf_counter_ns()
        samples = [finished - started]
        phases.update(reopen=(opened - started) // 1000, first_read=(finished - opened) // 1000,
                      first_read_balance=balance)
    elif workload == "close_clean":
        for _ in range(config["warmup"]):
            home.update()
        samples = [timed(home.close)[0]]
        home.conn = home.connect()
    report = {"engine": "sqlite", "sqlite_version": sqlite3.sqlite_version, **summarize(samples),
              "final_checksum": home.state_checksum(), "phases_us": phases}
    home.conn.close()
    return report


def run_worth(binary, config, location, allow_debug):
    argv = [str(binary), "--workload", config["workload"], "--location", str(location)]
    for flag in ("rows", "checkpoints", "durability", "warmup", "measured", "batch"):
        argv += [f"--{flag}", str(config[flag])]
    if allow_debug:
        argv.append("--allow-debug")
    done = subprocess.run(argv, capture_output=True, text=True, encoding="utf-8", errors="replace")
    if done.returncode:
        raise ProbeFailure(f"WORTH probe exit {done.returncode}: {done.stderr.strip()[-1500:]}")
    return json.loads(done.stdout.strip().splitlines()[-1])


class ProbeFailure(Exception):
    """The WORTH probe refused or panicked; its row is reported as a failure."""


def matrix(args):
    def config(workload, rows, durability, checkpoints=0, warmup=20, measured=100):
        return {"workload": workload, "rows": rows, "durability": durability,
                "checkpoints": checkpoints, "warmup": warmup, "measured": measured,
                "batch": 1000}
    configs = [config("single_row_update", rows, durability, checkpoints, measured=args.measured)
               for durability in ("full", "barrier", "normal")
               for rows in (1_000, 10_000) for checkpoints in (0, 10)]
    configs += [config("sustained_commits_tail", 1_000, d, warmup=0, measured=args.sustained_commits)
                for d in ("full", "normal")]
    configs += [config("batch_insert", 1_000, d, measured=1) for d in ("full", "normal")]
    configs += [config("point_read_warm", rows, "full", warmup=100, measured=1_000)
                for rows in (1_000, 10_000)]
    configs += [config("cold_reopen_and_first_read", rows, "full", measured=1)
                for rows in (1_000, 10_000)]
    configs += [config("close_clean", 1_000, d, measured=1) for d in ("full", "normal")]
    return [c for c in configs if not args.workloads or c["workload"] in args.workloads]


def plain_shape(config):
    """One ordinary commit is one WAL member with its declared flush (court law)."""
    full, barrier = {"full": (1, 0), "barrier": (0, 1), "normal": (0, 0)}[config["durability"]]
    return {"writes": 1, "full_syncs": full, "barrier_syncs": barrier, "directory_syncs": 0,
            "files_created": 0, "replacements": 0}


def split_shapes(config, worth):
    """(plain one-WAL-member ops, every other op) of one commit workload run."""
    want = plain_shape(config)
    plain = [s for s in worth["media_shapes"] if all(s[k] == v for k, v in want.items())]
    other = [s for s in worth["media_shapes"] if s not in plain]
    return plain, other


def media_failures(config, worth):
    """Plain commits must be the modal shape; maintenance commits are reported, not hidden."""
    if config["workload"] not in ("single_row_update", "sustained_commits_tail"):
        return []
    plain, other = split_shapes(config, worth)
    plain_ops = sum(s["ops"] for s in plain)
    if plain_ops * 2 <= worth["measured_ops"]:
        return [f"only {plain_ops}/{worth['measured_ops']} ops were one plain WAL member "
                f"{plain_shape(config)}; other shapes {other}"]
    return []


def commit_shape_cell(config, worth):
    if config["workload"] not in ("single_row_update", "sustained_commits_tail"):
        return "–"
    plain, other = split_shapes(config, worth)
    plain_ops, other_ops = sum(s["ops"] for s in plain), sum(s["ops"] for s in other)
    plain_p50 = plain[0]["p50_us"] if plain else "–"
    other_max = max((s["max_us"] for s in other), default="–")
    other_files = sum(s["files_created"] * s["ops"] for s in other)
    return (f"{plain_ops} plain (p50 {plain_p50}) / {other_ops} maint "
            f"(max {other_max}, {other_files} files)")


def build_probe():
    env = dict(os.environ)
    env.setdefault("WORTH_IMPLEMENTATION_BUILD_ID", "11111111-1111-4111-8111-111111111111")
    argv = ["cargo", "build", "--release", "-p", "worth-query-testkit-host",
            "--bin", PROBE, "--message-format=json"]
    done = subprocess.run(
        argv, cwd=QUERY_WORKSPACE, env=env, capture_output=True,
        text=True, encoding="utf-8", errors="replace",
    )
    if done.returncode:
        raise SystemExit(f"release probe build failed:\n{done.stderr[-4000:]}")
    executables = [message.get("executable") for message in map(json.loads, filter(None, done.stdout.splitlines()))
                   if message.get("reason") == "compiler-artifact"
                   and message.get("target", {}).get("name") == PROBE]
    if not any(executables):
        raise SystemExit(f"release probe build produced no executable:\n{done.stderr[-4000:]}")
    return Path(next(filter(None, executables)))


def median_report(reports):
    ordered = sorted(reports, key=lambda r: r["p50_us"])
    merged = dict(ordered[len(ordered) // 2])
    for key in LATENCY + ("alloc_count_per_op", "alloc_bytes_per_op"):
        if merged.get(key) is not None:
            merged[key] = int(statistics.median(r[key] for r in reports))
    merged["passes_p50_us"] = [r["p50_us"] for r in reports]
    return merged


def key_of(config):
    return (config["workload"], config["rows"], config["checkpoints"], config["durability"])


def ratio(numerator, denominator):
    return f"{numerator / denominator:.2f}" if denominator else "n/a"


def markdown(results):
    lines = ["| workload | rows | ckpts | durability | WORTH p50 / p95 / p99 / max µs | "
             "SQLite p50 / p95 / p99 / max µs | WORTH÷SQLite p50 | WORTH writes / full / barrier / "
             "dir syncs / created | WORTH commits: plain 1-WAL / maintenance µs | WORTH allocs/op (bytes/op) | checksum |",
             "|---|---:|---:|---|---:|---:|---:|---:|---|---:|---|"]
    for result in results:
        config, worth, sqlite = result["config"], result["worth"], result["sqlite"]
        lat = lambda r: " / ".join(str(r[k]) for k in LATENCY[:4])
        media = " / ".join(str(worth[k]) if worth[k] is not None else "–" for k in (
            "total_writes", "total_full_syncs", "total_barrier_syncs", "total_directory_syncs",
            "total_files_created"))
        lines.append(f"| {config['workload']} | {config['rows']} | {config['checkpoints']} | "
                     f"{config['durability']} | {lat(worth)} | {lat(sqlite)} | "
                     f"{ratio(worth['p50_us'], sqlite['p50_us'])} | {media} | {commit_shape_cell(config, worth)} | "
                     f"{worth['alloc_count_per_op']} ({worth['alloc_bytes_per_op']}) | "
                     f"{'match' if result['checksum_match'] else 'MISMATCH'} |")
    return "\n".join(lines)


def scaling_markdown(results):
    by_key = {key_of(r["config"]): r for r in results}
    lines = ["| durability | axis | WORTH p50 ratio | SQLite p50 ratio | WORTH allocs/op ratio |",
             "|---|---|---:|---:|---:|"]
    for durability in ("full", "barrier", "normal"):
        axes = [("rows 10k÷1k (0 ckpts)", (10_000, 0), (1_000, 0)),
                ("rows 10k÷1k (10 ckpts)", (10_000, 10), (1_000, 10)),
                ("ckpts 10÷0 (1k rows)", (1_000, 10), (1_000, 0)),
                ("ckpts 10÷0 (10k rows)", (10_000, 10), (10_000, 0))]
        for name, high, low in axes:
            hi = by_key.get(("single_row_update", *high, durability))
            lo = by_key.get(("single_row_update", *low, durability))
            if hi and lo:
                lines.append(f"| {durability} | {name} | {ratio(hi['worth']['p50_us'], lo['worth']['p50_us'])} | "
                             f"{ratio(hi['sqlite']['p50_us'], lo['sqlite']['p50_us'])} | "
                             f"{ratio(hi['worth']['alloc_count_per_op'], lo['worth']['alloc_count_per_op'])} |")
    return "\n".join(lines)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--worth-bin", type=Path, help="prebuilt probe; skips the release build")
    parser.add_argument("--passes", type=int, default=3)
    parser.add_argument("--dir", type=Path, help="parent of the shared temp directory (local NVMe)")
    parser.add_argument("--measured", type=int, default=100, help="measured single-row commits")
    parser.add_argument("--sustained-commits", type=int, default=1000,
                        help="sustained_commits_tail commits; on ea6aebda41 a Directory Home "
                             "stopped near 1,444 commits (retired extents deferred until "
                             "PublicationGrowth). It now commits 2,000, but the closing "
                             "checkpoint after them is still refused, so 1,000 stays the default")
    parser.add_argument("--workloads", nargs="*", help="restrict to these workload names")
    parser.add_argument("--allow-debug", action="store_true", help="forward to a debug probe")
    parser.add_argument("--json-out", type=Path)
    args = parser.parse_args(argv)
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8")
    binary = args.worth_bin or build_probe()
    work = Path(tempfile.mkdtemp(prefix="worth-sqlite-parity-", dir=args.dir))
    results, failures = [], []
    try:
        for config in matrix(args):
            worth_runs, sqlite_runs = [], []
            name = "/".join(map(str, key_of(config)))
            try:
                for index in range(args.passes):
                    for engine, runs in (("worth", worth_runs), ("sqlite", sqlite_runs)):
                        location = work / f"{engine}-{index}"
                        try:
                            runs.append(run_worth(binary, config, location, args.allow_debug)
                                        if engine == "worth" else run_sqlite(config, location))
                        finally:
                            shutil.rmtree(location, ignore_errors=True)
            except ProbeFailure as failure:
                failures.append(f"{name}: pass {len(worth_runs) + 1}: {failure}")
                print(f"FAILED {name}: {failure}", file=sys.stderr, flush=True)
                continue
            match = all(w["final_checksum"] == s["final_checksum"] and w["phases_us"].get("reads_sum")
                        == s["phases_us"].get("reads_sum") for w, s in zip(worth_runs, sqlite_runs))
            failures += [f"{name}: checksum mismatch"] * (not match)
            failures += [f"{name}: {f}" for run in worth_runs for f in media_failures(config, run)]
            results.append({"config": config, "worth": median_report(worth_runs),
                            "sqlite": median_report(sqlite_runs), "checksum_match": match,
                            "worth_passes": worth_runs, "sqlite_passes": sqlite_runs})
            print(f"done {name}: WORTH p50 {results[-1]['worth']['p50_us']} µs, "
                  f"SQLite p50 {results[-1]['sqlite']['p50_us']} µs", file=sys.stderr, flush=True)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    environment = {"os": platform.platform(), "cpu": platform.processor(), "python": platform.python_version(),
                   "sqlite": sqlite3.sqlite_version, "worth_profile": results[0]["worth"]["profile"] if results else None,
                   "passes": args.passes, "temp_parent": str(work.parent)}
    print(f"Environment: {json.dumps(environment)}\n")
    print("Medians across passes.\n\n" + markdown(results) + "\n\nsingle_row_update scaling:\n\n"
          + scaling_markdown(results))
    for failure in failures:
        print(f"FAIL {failure}")
    if args.json_out:
        args.json_out.write_text(json.dumps({"environment": environment, "results": results,
                                             "failures": failures}, indent=2), encoding="utf-8")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
