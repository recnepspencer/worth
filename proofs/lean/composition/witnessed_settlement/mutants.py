#!/usr/bin/env python3
"""Kill the witness release model's mutants.

Usage: python3 proofs/lean/composition/witnessed_settlement/mutants.py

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
MODEL = "WitnessRelease.lean"

# (label, production text (exactly once), mutant text)
MUTANTS: list[tuple[str, str, str]] = [
    ("coverage only beside hits", "let _ := hits", "if hits = 0 then [] else"),
    ("drop failed descendants", "some .ancestor => [.ancestor]", "some .ancestor => []"),
    ("publish a wait", ".waiting then none", ".waiting then some .refused"),
    ("skip a stand-in", "p.standIn.all read\n", "true\n"),
    ("require only one witness", "p.witnesses.all read && p.standIn.all read\n", "p.witnesses.any read && p.standIn.all read\n"),
    ("use a private recipe", "then some p.box", "then some p.recipe"),
    ("omit a released box", "recipe := 0", "recipe := 0, box := 0"),
    ("a hidden refusal rejects the commit", "if ps.length ≤ budget then",
     "if ps.length ≤ budget ∧ !(ps.any fun p => p.status == .refused) then"),
    ("a callback learns the number of paths", "(p, result p)",
     "(p, result {p with box := p.box + ps.length})"),
    ("make one readable witness sufficient", "p.witnesses.all read && p.standIn.all read\n",
     "p.witnesses.all read || p.standIn.all read\n"),
    ("wake for hidden births", "decide (disclose read before ≠ disclose read ps)", "decide (before.length ≠ ps.length)"),
    ("the head is asked about the pinned partition",
     "head.reads ((head.at e).getD pinned)\n", "head.reads pinned\n"),
    ("a witness is skipped when the posture is unchanged",
     "  | .witness _ _ => false", "  | .witness _ _ => true"),
    ("the settled row is noted",
     "  (listed pin head r).map fun e => .witness e ((pin.at e).getD 0)", "  [.row r]"),
    ("the witness list is looked up at the head",
     "(pin _head : World) (r : Nat) : List Nat := pin.witnesses r",
     "(_pin head : World) (r : Nat) : List Nat := head.witnesses r"),
    ("only the first witness is noted",
     "  (listed pin head r).map fun e", "  ((listed pin head r).take 1).map fun e"),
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
