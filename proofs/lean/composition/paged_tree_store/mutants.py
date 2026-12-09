#!/usr/bin/env python3
"""Kill the paged tree store refinement model's mutants.

Usage: python3 proofs/lean/composition/paged_tree_store/mutants.py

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
MODEL = "PagedTreeStoreRefinement.lean"

# (label, production text (exactly once), mutant text)
MUTANTS: list[tuple[str, str, str]] = [
    ("flush re-persists a stored child",
     "  | .cold h _ => (s, h)\n",
     "  | .cold h _ => (s ++ [.leaf []], s.length)\n"),
    ("a branch page links its children swapped",
     "[.branch k (flush s l).2 (flush (flush s l).1 r).2]",
     "[.branch k (flush (flush s l).1 r).2 (flush s l).2]"),
    ("the root handle names the wrong page",
     "     (flush (flush s l).1 r).1.length)",
     "     (flush s l).2)"),
    ("a stored leaf is read without a load",
     "    | some (.leaf es) => some (lookup es k, 1)\n",
     "    | some (.leaf es) => some (lookup es k, 0)\n"),
    ("a read keeps what it loaded resident",
     "  | .cold h n, k => (getCold s fuel h k).map fun p => (p.1, p.2, .cold h n)",
     "  | .cold h n, k => (getCold s fuel h k).map fun p => (p.1, p.2, .leaf [])"),
    ("a stored branch descends on the wrong side",
     "(getCold s fuel (if k < sep then l else r) k)",
     "(getCold s fuel (if k ≤ sep then l else r) k)"),
    ("the checkpoint caches a stale length",
     "  ((flush s t).1, .cold (flush s t).2 (size t))",
     "  ((flush s t).1, .cold (flush s t).2 0)"),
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
