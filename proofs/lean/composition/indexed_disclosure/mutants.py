#!/usr/bin/env python3
"""Kill the indexed disclosure equivalence model's mutants.

Usage: python3 proofs/lean/composition/indexed_disclosure/mutants.py

Each mutant copies this project to a temporary directory, changes one
modelled rule there, and requires `lake build` to fail: a theorem or the
conformance vector must notice. The checkout is never edited.
"""

from __future__ import annotations

import pathlib
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
LAKE = pathlib.Path.home() / ".elan" / "bin" / "lake"
MODEL = "IndexedDisclosureEquivalence.lean"

# (label, production text (exactly once), mutant text)
MUTANTS: list[tuple[str, str, str]] = [
    ("a sensitive field narrows",
     "def narrows (p : Policy) : Bool := p == .opn",
     "def narrows (_ : Policy) : Bool := true"),
    ("narrowing inspects whether the candidates lie in partitions read whole",
     "answer p (if narrows p then candidates rows lo hi else rows) lo hi",
     "answer p (if narrows p || (candidates rows lo hi).all isWhole"
     " then candidates rows lo hi else rows) lo hi"),
    ("the fallback projects only the candidates",
     "answer p (if narrows p then candidates rows lo hi else rows) lo hi",
     "answer p (candidates rows lo hi) lo hi"),
    ("a withheld field matches as its stored value",
     "    if visible && (p == .opn || granted) then some r.value else none",
     "    if visible then some r.value else none"),
    ("the index misses the top of the range",
     "  rows.filter fun r => inRange lo hi r.value",
     "  rows.filter fun r => lo ≤ r.value && r.value < hi"),
    ("the narrowed path skips the disclosed predicate",
     "  ((scanned.filter fun r => admits lo hi (disclosed p r)).map Row.id, scanned.length)",
     "  ((scanned.filter fun r => (disclosed p r).isSome).map Row.id, scanned.length)"),
]


def build(project: pathlib.Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(LAKE), "build"], cwd=project, capture_output=True, text=True)


def kill(label: str, production: str, mutant: str) -> bool:
    source = (HERE / MODEL).read_text()
    if source.count(production) != 1:
        print(f"| {label} | stale: production text occurs {source.count(production)} times |")
        return False
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / HERE.name
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake", "mutants.py"))
        (project / MODEL).write_text(source.replace(production, mutant))
        result = build(project)
    errors = (result.stdout + result.stderr).count("error:")
    killed = result.returncode != 0 and errors > 0
    print(f"| {label} | {'killed' if killed else 'SURVIVED'} | {errors} |")
    return killed


def main() -> int:
    if build(HERE).returncode != 0:
        print("the unmutated project does not build", file=sys.stderr)
        return 1
    print("| Mutant | Result | Lean errors |\n|---|---|---|")
    survivors = [m[0] for m in MUTANTS if not kill(*m)]
    for label in survivors:
        print(f"survived: {label}", file=sys.stderr)
    return 1 if survivors else 0


if __name__ == "__main__":
    sys.exit(main())
