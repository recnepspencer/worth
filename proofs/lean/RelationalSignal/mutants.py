#!/usr/bin/env python3
"""Kill seam-breaking mutants of RelationalSignal/PostCheckpointEquivalence."""

from __future__ import annotations

import pathlib
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
LAKE = pathlib.Path.home() / ".elan" / "bin" / "lake"

MUTANTS: list[tuple[str, str, str, str]] = [
    ("reopen: hydrate projected reads as exact", "PostCheckpointEquivalence.lean",
     "wire.2.1, wire.2.2⟩", "wire.2.1, false⟩"),
    ("checkpoint: transpose projection stamps", "PostCheckpointEquivalence.lean",
     "((r.exact, r.observed),", "((r.observed, r.exact),"),
    (
        "checkpoint: drop region edges on checkpointHead",
        "PostCheckpointEquivalence.lean",
        ", regionEdges := head.regionEdges",
        ", regionEdges := []",
    ),
    (
        "checkpoint: fail to persist empty footprint binding",
        "PostCheckpointEquivalence.lean",
        "if idx.rebuild then\n    none",
        "if idx.rebuild || idx.layers.isEmpty then\n    none",
    ),
    (
        "reopen: ignore binding mismatch and clear rebuild",
        "PostCheckpointEquivalence.lean",
        "if w.binding == b then ⟨w.layers, false⟩ else ⟨[], true⟩",
        "⟨w.layers, false⟩",
    ),
    (
        "disclosure: leak rows without checking all witnesses",
        "PostCheckpointEquivalence.lean",
        "rows.filter fun row => row.witnesses.all (canRead p)",
        "rows",
    ),
]


def build(project: pathlib.Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(LAKE), "build"], cwd=project, capture_output=True, encoding="utf-8")


def kill(project: pathlib.Path, label: str, name: str, production: str, mutant: str) -> bool:
    source = (HERE / name).read_text(encoding="utf-8")
    if source.count(production) != 1:
        print(f"| {label} | stale: production text occurs {source.count(production)} times |")
        return False
    target = project / name
    target.write_text(source.replace(production, mutant), encoding="utf-8")
    try:
        result = build(project)
    finally:
        shutil.copyfile(HERE / name, target)
    errors = sum(
        "error:" in line and ".lean:" in line
        for line in (result.stdout + result.stderr).splitlines()
    )
    killed = result.returncode != 0 and errors > 0
    print(f"| {label} | {'killed' if killed else 'SURVIVED'} | {errors} |")
    return killed


def main() -> int:
    if build(HERE).returncode != 0:
        print("the unmutated project does not build", file=sys.stderr)
        return 1
    print("| Mutant | Result | Lean errors |\n|---|---|---|")
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / "RelationalSignal"
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake", "mutants.py"))
        survivors = [m[0] for m in MUTANTS if not kill(project, *m)]
    for label in survivors:
        print(f"survived: {label}", file=sys.stderr)
    return 1 if survivors else 0


if __name__ == "__main__":
    sys.exit(main())
