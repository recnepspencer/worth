#!/usr/bin/env python3
"""Pair the Rust release court's independent WAL writers with SQLite WAL FULL.

Pass the stdout from the ignored concurrent_writers_8 release test. The
SQLite cell uses the same number of warmed connections and 96-byte inserts,
one synchronous transaction per commit. The comparison uses the same
full-storage synchronization primitive on both engines. Run on the same
filesystem.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
import json
from pathlib import Path
import sqlite3
import statistics
import sys
import tempfile
from threading import Barrier
import time

from bench_sqlite_parity import SqliteHome


def sqlite_concurrent_writers(path, writers, commits_per_writer, fullfsync):
    home = SqliteHome(path, "full")
    home.conn.execute(f"PRAGMA fullfsync = {int(fullfsync)}")
    home.conn.execute("CREATE TABLE journal (writer, position, payload BLOB, PRIMARY KEY(writer, position))")
    home.conn.execute("PRAGMA wal_autocheckpoint = 0")
    begin = 0.0

    def start_timing():
        nonlocal begin
        begin = time.perf_counter()

    start = Barrier(writers + 1, action=start_timing, timeout=10)

    def run(writer):
        with closing(home.connect()) as connection:
            connection.execute(f"PRAGMA fullfsync = {int(fullfsync)}")
            connection.execute("PRAGMA wal_autocheckpoint = 0")
            connection.execute("INSERT INTO journal VALUES (?, 0, ?)", (writer, bytes(96)))
            start.wait()
            payload = bytes(range(96))
            for position in range(1, commits_per_writer + 1):
                connection.execute("BEGIN IMMEDIATE")
                connection.execute("INSERT INTO journal VALUES (?, ?, ?)", (writer, position, payload))
                connection.execute("COMMIT")

    with ThreadPoolExecutor(max_workers=writers) as executor:
        handles = [executor.submit(run, writer) for writer in range(writers)]
        start.wait()
        for handle in handles:
            handle.result()
        seconds = time.perf_counter() - begin
    assert home.conn.execute("SELECT count(*) FROM journal").fetchone()[0] == writers * (commits_per_writer + 1)
    home.close()
    return writers * commits_per_writer / seconds


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("worth_log", type=Path)
    args = parser.parse_args()
    prefix = "GROUP_COMMIT "
    runs = [
        json.loads(line.strip()[len(prefix):])
        for line in args.worth_log.read_text().splitlines()
        if line.strip().startswith(prefix)
    ]
    eight = [run for run in runs if run["writers"] == 8 and run["policy"] == "grouped"]
    if len(eight) != 3:
        parser.error("expected three grouped eight-writer runs from the release court")
    commits_per_writer = eight[0]["commits"] // 8
    # Rust File::sync_all uses F_FULLFSYNC on Apple platforms. SQLite's FULL
    # controls when to flush; fullfsync selects that same flush method.
    fullfsync = sys.platform == "darwin"
    with tempfile.TemporaryDirectory(prefix="sqlite-wal-group-commit-") as directory:
        sqlite = [
            sqlite_concurrent_writers(Path(directory) / f"sqlite-{trial}.db", 8,
                                      commits_per_writer, fullfsync)
            for trial in range(3)
        ]
        sqlite_defaults = [
            sqlite_concurrent_writers(Path(directory) / f"sqlite-default-{trial}.db", 8,
                                      commits_per_writer, False)
            for trial in range(3)
        ] if fullfsync else sqlite
    single = {
        (run["round"], run["policy"]): run["p50_us"]
        for run in runs if run["writers"] == 1
    }
    single_deltas = [
        single[run["round"], "grouped"] - single[run["round"], "ungrouped"]
        for run in eight
    ]
    summary = {
        "sqlite_version": sqlite3.sqlite_version,
        "concurrent_writers_8": {
            "sqlite_full_tps": sqlite,
            "sqlite_fullfsync": fullfsync,
            "sqlite_default_full_tps": sqlite_defaults,
            "worth_grouped_tps": [run["tps"] for run in eight],
            "worth_ungrouped_tps": [run["tps"] for run in runs if run["writers"] == 8 and run["policy"] == "ungrouped"],
            "worth_grouped_syncs_per_commits": [[run["full_syncs"], run["commits"]] for run in eight],
            "grouped_to_sqlite_median_tps": statistics.median(run["tps"] for run in eight) / statistics.median(sqlite),
        },
        "single_writer_trial_deltas_us": single_deltas,
        "single_writer_delta_us": statistics.median(single_deltas),
    }
    summary["meets_acceptance"] = (
        summary["concurrent_writers_8"]["grouped_to_sqlite_median_tps"] >= 1.5
        and all(run["full_syncs"] * 3 <= run["commits"] for run in eight)
        and summary["single_writer_delta_us"] <= 20
    )
    print(json.dumps(summary, indent=2))
    return 0 if summary["meets_acceptance"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
