#!/usr/bin/env python3
"""Kill the authorization models' mutants.

Usage: python3 proofs/lean/authz/mutants.py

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
R = "RebacReachability.lean"
E = "RebacEarlyExit.lean"
F = "FieldDisclosureNonInterference.lean"
B = "BranchDataSeparation.lean"
Q = "QuorumAllocation.lean"
MUTANTS: list[tuple[str, str, str, str]] = [
    ("early exit drops the no-active-deny guard", E,
     "    (guard : NoActiveDenyFor holds grants) (needed reached : List Nat) :\n"
     "    earlyExit holds grants needed [] reached = fullAllows holds grants needed reached := by",
     "    (needed reached : List Nat) :\n"
     "    earlyExit holds grants needed [] reached = fullAllows holds grants needed reached := by"),
    ("the voucher vouches for nothing", E,
     "  ∀ g, g ∈ grants → holds g.subject = true → g.allow = true",
     "  True"),
    ("the early exit stops at any allow, covering or not", E,
     "    covers (held ++ rightsOn holds grants true t) needed ||",
     "    !(held ++ rightsOn holds grants true t).isEmpty ||"),
    ("the early exit allows when the walk runs out", E,
     "  | held, [] => covers held needed",
     "  | held, [] => true"),
    ("the complete walk forgets deny dominance", E,
     "  covers (reached.flatMap (rightsOn holds grants true)) needed &&\n"
     "    needed.all (fun a => !(reached.flatMap (rightsOn holds grants false)).contains a)",
     "  covers (reached.flatMap (rightsOn holds grants true)) needed"),
    ("grants count whoever holds them", E,
     "  (grants.filter (fun g => g.allow == allow && holds g.subject && g.target == target)).flatMap",
     "  (grants.filter (fun g => g.allow == allow && g.target == target)).flatMap"),
    ("an allow outranks a deny", R,
     "  if grants.any (fun g => !g.allow && applies holds reaches g) then .denied\n"
     "  else if grants.any (fun g => g.allow && applies holds reaches g) then .allowed",
     "  if grants.any (fun g => g.allow && applies holds reaches g) then .allowed\n"
     "  else if grants.any (fun g => !g.allow && applies holds reaches g) then .denied"),
    ("a sensitive field shows without readSensitive", F,
     "  | .sensitive, v => if r.readSensitive then .value v else .withheld",
     "  | .sensitive, v => .value v"),
    ("a hidden row is disclosed", F,
     "  if row.rights.read then\n    some ⟨row.id,",
     "  if true then\n    some ⟨row.id,"),
    ("a withheld optional field tells set from unset", F,
     "    | none => .absent\n  else .withheld",
     "    | none => .absent\n  else match o with\n    | some _ => .withheld\n    | none => .absent"),
    ("optional disclosure ignores row visibility", F,
     "  if r.read && observesOptional r p then",
     "  if observesOptional r p then"),
    ("an optional secret shows without reveal", F,
     "  | .secret => r.reveal\n  | p => influences r p",
     "  | .secret => true\n  | p => influences r p"),
    ("the optional vector is wrong", F,
     "def optionalVector : Array Nat := #[6, 1, 0, 0, 11, 1, 0, 0, 0, 0, 0, 6, 1, 0]",
     "def optionalVector : Array Nat := #[6, 1, 0, 0, 11, 1, 0, 0, 6, 1, 11, 6, 1, 0]"),
    ("the early-exit vector is wrong", E,
     "theorem early_exit_vector : earlyExitVector = [true, true, true, false, true] := by decide",
     "theorem early_exit_vector : earlyExitVector = [true, true, true, true, true] := by decide"),
    ("a capability field shows with readSensitive", F,
     "  | .capability c, v => if r.caps.contains c then .value v else .withheld",
     "  | .capability c, v => if r.readSensitive then .value v else .withheld"),
    ("a capability field shows without its ability", F,
     "  | .capability c, v => if r.caps.contains c then .value v else .withheld",
     "  | .capability c, v => .value v"),
    ("the branch share keeps its allows", B,
     "def branchRowShare (branch : Tally) : Tally := ⟨[], branch.deny, branch.conflict⟩",
     "def branchRowShare (branch : Tally) : Tally := ⟨branch.allow, branch.deny, branch.conflict⟩"),
    ("the branch share drops its denies", B,
     "def branchRowShare (branch : Tally) : Tally := ⟨[], branch.deny, branch.conflict⟩",
     "def branchRowShare (branch : Tally) : Tally := ⟨[], [], branch.conflict⟩"),
    ("a path hop ignores its predicate", B,
     "    (hop.edges.filter fun e => e.1 == n && hop.admits e.2).map (·.2)",
     "    (hop.edges.filter fun e => e.1 == n).map (·.2)"),
    ("a path walk skips a hop", B,
     "  | hop :: hops, frontier => walk hops (step hop frontier)",
     "  | _ :: hops, frontier => walk hops frontier"),
    ("a path deny folds as an allow", B,
     "      else ⟨t.allow, rule.rights ++ t.deny, t.conflict⟩",
     "      else ⟨rule.rights ++ t.allow, t.deny, t.conflict⟩"),
    ("the separation vector is wrong", B,
     "theorem separation_vector : separationDecisions = [true, false, false, false, false, false] := by decide",
     "theorem separation_vector : separationDecisions = [true, true, false, false, false, false] := by decide"),
    ("an approver stays available after filling a slot", Q,
     "  | slot :: slots, free => free.any fun p => slot.contains p && fits slots (free.erase p)",
     "  | slot :: slots, free => free.any fun p => slot.contains p && fits slots free"),
    ("a slot keeps the first eligible approver", Q,
     "  | slot :: slots, free => free.any fun p => slot.contains p && fits slots (free.erase p)",
     "  | slot :: slots, free => match free.find? slot.contains with\n"
     "    | some p => fits slots (free.erase p)\n"
     "    | none => false"),
    ("a clause of any count is one slot", Q,
     "  clauses.flatMap fun (count, eligible) => List.replicate count eligible",
     "  clauses.flatMap fun (_, eligible) => [eligible]"),
]


def build(project: pathlib.Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(LAKE), "build"], cwd=project, capture_output=True, text=True)


def kill(label: str, name: str, production: str, mutant: str) -> bool:
    source = (HERE / name).read_text()
    if source.count(production) != 1:
        print(f"| {label} | stale: production text occurs {source.count(production)} times |")
        return False
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / "authz"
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
