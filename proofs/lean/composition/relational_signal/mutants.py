#!/usr/bin/env python3
"""Kill the relational-signal composition model's mutants.

Usage: python3 proofs/lean/composition/relational_signal/mutants.py

Each mutant copies this project to a temporary directory, changes one
modelled rule there, and requires `lake build` to fail: a theorem or a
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

# (label, file, production text (exactly once), mutant text)
F = "RelationalSignalComposition.lean"
MUTANTS: list[tuple[str, str, str, str]] = [
    ("range: a commit may be stamped no newer than a row it finds", F,
     "def Predates (r : Rows) (s : Nat) : Prop := ∀ k v, r k = some v → v < s",
     "def Predates (r : Rows) (s : Nat) : Prop := ∀ k v, r k = some v → v ≤ s"),
    ("range: the newest stamp skips a key", F,
     "  | n + 1 => maxOpt (newest r lo n) (r (lo + n))",
     "  | n + 1 => newest r lo n"),
    ("range: the count ignores absent rows", F,
     "  | n + 1 => count r lo n + (if (r (lo + n)).isSome then 1 else 0)",
     "  | n + 1 => count r lo n + 1"),
    ("range: a write keeps an older stamp", F,
     "  if c.written k then some c.stamp else if c.removed k then none else r k",
     "  if c.written k then some (c.stamp - 1) else if c.removed k then none else r k"),
    ("range: a vector verdict is flipped", F,
     "  ⟨[], [3], [], 5, 5, false⟩,",
     "  ⟨[], [3], [], 5, 5, true⟩,"),
    ("faults: unwinding restores nothing", F,
     "  | (i, v) :: rest, o => unwind rest (set o i v)",
     "  | (i, v) :: rest, o => unwind rest o"),
    ("faults: the journal keeps the new output", F,
     "    | .ok v => settle st f rest (set o i (f v)) ((i, o i) :: j)",
     "    | .ok v => settle st f rest (set o i (f v)) ((i, f v) :: j)"),
    ("faults: a failed read is taken for an absent row", F,
     "    | .failed => (false, unwind j o)",
     "    | .failed => settle st f rest (set o i (f 0)) ((i, o i) :: j)"),
    ("faults: a failed read is parked and skipped", F,
     "    | .failed => (false, unwind j o)",
     "    | .failed => settle st f rest o j"),
    ("faults: a refusal keeps what it settled", F,
     "    | .failed => (false, unwind j o)",
     "    | .failed => (false, o)"),
    ("faults: a vector output is wrong", F,
     "  ⟨[(100, 4), (300, 6)], [200], true, [9, 3, 13, 3]⟩,",
     "  ⟨[(100, 4), (300, 6)], [200], true, [9, 3, 3, 3]⟩,"),
    ("fork: a shared page is written in place", F,
     "  if names a pages (b p) then",
     "  if false then"),
    ("fork: the sharing check misses the last page", F,
     "  if names a pages (b p) then",
     "  if names a (pages - 1) (b p) then"),
    ("fork: the copy lands on a live page", F,
     "    (⟨fun id => if id = h.next then copy else h.page id, h.next + 1⟩,",
     "    (⟨fun id => if id = b p then copy else h.page id, h.next + 1⟩,"),
    ("fork: a vector read is wrong", F,
     "    [0, 1, 2, 3, 10, 11, 99, 13, 20, 21, 22, 23, 30, 31, 32, 33]⟩,",
     "    [0, 1, 2, 3, 10, 11, 12, 13, 20, 21, 22, 23, 30, 31, 32, 33]⟩,"),
]


def build(project: pathlib.Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(LAKE), "build"], cwd=project, capture_output=True, text=True)


def kill(label: str, name: str, production: str, mutant: str) -> bool:
    source = (HERE / name).read_text()
    if source.count(production) != 1:
        print(f"| {label} | stale: production text occurs {source.count(production)} times |")
        return False
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / "relational_signal"
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake", "mutants.py", "theorems.json"))
        (project / name).write_text(source.replace(production, mutant))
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
