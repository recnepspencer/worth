#!/usr/bin/env python3
"""Kill the host soundness models' mutants.

Usage: python3 proofs/lean/HostSoundness/mutants.py

Each mutant copies this project to a temporary directory, changes one
modelled rule there, and requires `lake build` to fail: a theorem or a
conformance vector must notice. The checkout is never edited.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile

from host_mutations import MUTANTS

HERE = pathlib.Path(__file__).resolve().parent
LAKE = pathlib.Path.home() / ".elan" / "bin" / "lake"


def build(project: pathlib.Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(LAKE), "build"], cwd=project, capture_output=True, encoding="utf-8")


def kill(label: str, name: str, production: str, mutant: str) -> tuple[str, bool, int]:
    source = (HERE / name).read_text(encoding="utf-8")
    if source.count(production) != 1:
        return f"| {label} | stale: production text occurs {source.count(production)} times |", False, 0
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / "HostSoundness"
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns("mutants.py", "__pycache__"))
        # Reuse the clean build for unrelated modules. Force Lake to rebuild
        # the mutated module even if the copy preserved its timestamp.
        (project / ".lake/build/lib/lean" / name).with_suffix(".olean").unlink()
        (project / name).write_text(source.replace(production, mutant), encoding="utf-8")
        result = build(project)
    errors = (result.stdout + result.stderr).count("error:")
    killed = result.returncode != 0 and errors > 0
    return f"| {label} | {'killed' if killed else 'SURVIVED'} | {errors} |", killed, errors


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--shard", type=int, default=1)
    parser.add_argument("--shards", type=int, default=1)
    options = parser.parse_args()
    if not 1 <= options.shard <= options.shards <= len(MUTANTS):
        parser.error("expected 1 <= shard <= shards <= mutant count")
    selected = MUTANTS[options.shard - 1::options.shards]
    if build(HERE).returncode != 0:
        print("the unmutated project does not build", file=sys.stderr)
        return 1
    print("| Mutant | Result | Lean errors |\n|---|---|---|")
    jobs = max(1, min(4, os.cpu_count() or 1))
    with concurrent.futures.ThreadPoolExecutor(jobs) as pool:
        results = list(pool.map(lambda m: kill(*m), selected))
    survivors = []
    for (label, *_), (row, killed, _) in zip(selected, results):
        print(row)
        if not killed:
            survivors.append(label)
    print(f"HostSoundness: {len(results) - len(survivors)} of {len(results)} mutants killed")
    for label in survivors:
        print(f"survived: {label}", file=sys.stderr)
    return 1 if survivors else 0


if __name__ == "__main__":
    sys.exit(main())
