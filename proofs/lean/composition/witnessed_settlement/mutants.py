#!/usr/bin/env python3
"""Kill the mutants of the witness release and settled pair models.

Usage: python3 proofs/lean/composition/witnessed_settlement/mutants.py

Each mutant copies this project to a temporary directory, changes one
modelled rule there, and requires `lake build` to fail: a theorem or the
conformance vector must notice. The checkout is never edited.
"""

from __future__ import annotations

import concurrent.futures
import pathlib
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
LAKE = pathlib.Path.home() / ".elan" / "bin" / "lake"
# (label, production text (exactly once), mutant text)
RELEASE: list[tuple[str, str, str]] = [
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

PAIRS: list[tuple[str, str, str]] = [
    ("check only the first witness of a pair",
     "a.witnesses ++ b.witnesses", "(a.witnesses ++ b.witnesses).take 1"),
    ("take the union of the ends' readers",
     "(flattened ends.1 ends.2).all read", "(flattened ends.1 ends.2).any read"),
    ("pass the partner count to the callback",
     "some (carries a + carries b)", "some (carries a + carries b + _partners)"),
    ("let a restricted field decide existence",
     "if a.refuses || b.refuses then none", "if a.refuses || b.refuses || a.unpriced then none"),
    ("read an unreleased field through a link", "p.load + p.weight", "p.load + p.recipe"),
    ("leave the released weight out of the inputs", "recipe := 0, cost", "recipe := 0, weight := 0, cost"),
    ("disclose a payload to every reader",
     "if priced then r.detail else .withheld", "r.detail"),
    ("refuse the commit on a pair refusal",
     "if (settle after.parts).length ≤ budget then",
     "if (settle after.parts).length ≤ budget ∧ !(after.parts.any (·.refuses)) then"),
    ("move the epoch on birth", "(_births : Nat) : List Nat := w.grants",
     "(births : Nat) : List Nat := births :: w.grants"),
    ("run the action again for a crossed join region",
     "  else .settlesAgain", "  else .runsAgain"),
    ("count an attempt for settling again",
     "  | .runsAgain => 2\n  | .lands | .settlesAgain => 1", "  | .runsAgain | .settlesAgain => 2\n  | .lands => 1"),
    ("land without running the action again where its reads moved",
     "if c.reads then .runsAgain", "if c.reads then .settlesAgain"),
    ("count the pairs of hidden rows in a receipt",
     "work.filter fun output => output == .own", "work.filter fun _ => true"),
    ("leave the writer's own outputs out of its receipt",
     "work.filter fun output => output == .own", "work.filter fun _ => false"),
    ("show a payload failure as row status",
     "⟨a.id, b.id, status,", "⟨a.id, b.id, if payload a b = .failed then none else status,"),
    ("wake on a hidden row's unreleased field",
     "decide (told before.parts ≠ told after.parts)",
     "decide (before.parts.map (·.recipe) ≠ after.parts.map (·.recipe))"),
    ("hide the gaps of undecided pairs",
     "(rows.filter fun r => r.status.isNone).map", "(rows.filter fun _ => false).map"),
    ("settle a pair from both of its ends",
     "(a, ·) ++ joined rest", "(a, ·) ++ (rest.filter (meets a)).map (·, a) ++ joined rest"),
]

MUTANTS = [("WitnessRelease.lean", *mutant) for mutant in RELEASE] + [
    ("SettledPairs.lean", *mutant) for mutant in PAIRS
]


def build(project: pathlib.Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(LAKE), "build"], cwd=project, capture_output=True, text=True)


def kill(model: str, label: str, production: str, mutant: str) -> bool:
    source = (HERE / model).read_text()
    if source.count(production) != 1:
        print(f"| {label} | stale: production text occurs {source.count(production)} times |")
        return False
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / HERE.name
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake", "mutants.py"))
        (project / model).write_text(source.replace(production, mutant))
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
    # Each build has its own copy, so they run side by side.
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        killed = list(pool.map(lambda mutant: kill(*mutant), MUTANTS))
    survivors = [mutant[1] for mutant, dead in zip(MUTANTS, killed) if not dead]
    for label in survivors:
        print(f"survived: {label}", file=sys.stderr)
    return 1 if survivors else 0


if __name__ == "__main__":
    sys.exit(main())
