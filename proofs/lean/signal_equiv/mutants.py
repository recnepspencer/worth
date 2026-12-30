#!/usr/bin/env python3
"""Kill the signal equivalence model's mutants.

Usage: python3 proofs/lean/signal_equiv/mutants.py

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
F = "SignalEquiv.lean"
MUTANTS: list[tuple[str, str, str, str]] = [
    ("projection: drop same-revision refresh", F, "previous || forced", "previous || false"),
    ("projection: keep the old stamp", F, "if old = new then previous else now", "previous"),
    ("hidden causes consume the visible node budget", "SignalEquiv/Causal.lean",
     "  | fuel, none :: rest => filterCauses fuel rest",
     "  | fuel, none :: rest => filterCauses (fuel - 1) rest"),
    ("a full visible prefix conceals truncation", "SignalEquiv/Causal.lean",
     "  | 0, some _ :: _ => ([], true)",
     "  | 0, some _ :: _ => ([], false)"),
    ("verification skips a recorded read", F,
     "  | (key, seen) :: rest => env key == seen && holds env rest",
     "  | (key, seen) :: rest => holds env rest"),
    ("a failed verification keeps the old memo", F,
     "  if holds env memo.trace then memo else run c env",
     "  memo"),
    ("a commit reaches no memo", F,
     "  memo.trace.any (fun read => written.contains read.1)",
     "  false"),
    ("a changed output is not propagated", F,
     "      if memo.value = (pass.memos count).value then pass.written else .node count :: pass.written⟩",
     "      pass.written⟩"),
    ("evaluation records no reads", F,
     "    ⟨rest.value, (key, env key) :: rest.trace⟩",
     "    ⟨rest.value, rest.trace⟩"),
    ("a node reads itself", F,
     "  | .node j => if j < index then (memos j).value else 0",
     "  | .node j => if j ≤ index then (memos j).value else 0"),
    ("the branch-switch vector is wrong", F,
     "def branchSwitchVector : List (List Nat) := [[7, 70], [7, 70], [8, 80], [8, 80]]",
     "def branchSwitchVector : List (List Nat) := [[7, 70], [7, 70], [8, 80], [100, 1000]]"),
    ("the early-cutoff gate is dropped before enqueue", F,
     "      if memo.value = (pass.memos count).value then pass.written else .node count :: pass.written⟩",
     "      .node count :: pass.written⟩"),
    ("a dirty producer's key reads the stale snapshot row", F,
     "    | none => .blocked j",
     "    | none => resolve inputs settled (next 0)"),
    ("a producer already being pulled is not a cycle", F,
     "        if p ∈ s.stack then { s with stack := [], cycle := some p }",
     "        if False then { s with stack := [], cycle := some p }"),
    ("a recreated edge reads the stale value under the current stamp", F,
     "def rebind (c : Comp) (rev : Rev) (_dropped : List (Key × (Nat × Nat))) : Bound := bindAt c rev",
     "def rebind (c : Comp) (rev : Rev) (_dropped : List (Key × (Nat × Nat))) : Bound := "
     "bindAt c (fun key => match _dropped.lookup key with "
     "| some seen => (seen.1, (rev key).2) | none => rev key)"),
    ("a recreated edge keeps the dropped edge's stale stamp", F,
     "def rebind (c : Comp) (rev : Rev) (_dropped : List (Key × (Nat × Nat))) : Bound := bindAt c rev",
     "def rebind (c : Comp) (rev : Rev) (_dropped : List (Key × (Nat × Nat))) : Bound := "
     "let b := bindAt c rev; "
     "⟨b.value, b.edges.map (fun edge => (edge.1, ((_dropped.lookup edge.1).map Prod.snd).getD edge.2))⟩"),
]


def build(project: pathlib.Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(LAKE), "build"], cwd=project, capture_output=True, text=True)


def kill(label: str, name: str, production: str, mutant: str) -> bool:
    source = (HERE / name).read_text()
    if source.count(production) != 1:
        print(f"| {label} | stale: production text occurs {source.count(production)} times |")
        return False
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / "signal_equiv"
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake", "mutants.py"))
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
