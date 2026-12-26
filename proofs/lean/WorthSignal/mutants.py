#!/usr/bin/env python3
"""Kill seam-breaking mutants of the WorthSignal Lean proofs."""

from __future__ import annotations

import pathlib
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
LAKE = pathlib.Path.home() / ".elan" / "bin" / "lake"

MUTANTS: list[tuple[str, str, str, str]] = [
    (
        "paged edges: drop region edge during apply_edge_deltas",
        "WorthSignal.lean",
        "{ p with regionTree := (r, g) :: p.regionTree.filter (fun x => x != (r, g)) }",
        "p",
    ),
    (
        "paged edges: skip readers_of_region in cone walk",
        "WorthSignal.lean",
        "| .region g => readersOfRegionPaged p g",
        "| .region _ => []",
    ),
    (
        "paged edges: a shrunk range keeps the rows it gave up",
        "WorthSignal.lean",
        "{ p with rangeTree := (r, lo, hi) :: p.rangeTree.filter (fun x => !rangeAt r lo x) }",
        "{ p with rangeTree := (r, lo, hi) :: p.rangeTree.filter (fun x => x != (r, lo, hi)) }",
    ),
    (
        "paged edges: replacing a range drops its siblings at the same bound",
        "WorthSignal.lean",
        "x.1 == r && x.2.1 == lo",
        "x.2.1 == lo",
    ),
    (
        "paged edges: removal keeps the range",
        "WorthSignal.lean",
        "{ p with rangeTree := p.rangeTree.filter (fun x => !rangeAt r lo x) }",
        "p",
    ),
    (
        "keyed child: replay sibling even when clean",
        "WorthSignal.lean",
        "if !payloadChanged && !dirtyOpen && !dirtyDetail then\n    (old, 0, 0, 0)",
        "if !payloadChanged && !dirtyOpen && !dirtyDetail then\n    (old, 0, 0, 1)",
    ),
    (
        "keyed child: skip early cutoff on equal decide output",
        "WorthSignal.lean",
        "if out == old.output && !dirtyDetail then\n      (⟨newPayload, out, old.subOutput⟩, 1, 0, 0)",
        "if false then\n      (⟨newPayload, out, old.subOutput⟩, 1, 0, 0)",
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
        project = pathlib.Path(scratch) / "WorthSignal"
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake", "mutants.py"))
        survivors = [m[0] for m in MUTANTS if not kill(project, *m)]
    for label in survivors:
        print(f"survived: {label}", file=sys.stderr)
    return 1 if survivors else 0


if __name__ == "__main__":
    sys.exit(main())
