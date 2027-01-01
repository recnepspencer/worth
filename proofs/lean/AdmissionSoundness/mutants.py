#!/usr/bin/env python3
"""Kill the plugin admission soundness models' mutants.

Usage: python3 proofs/lean/AdmissionSoundness/mutants.py

Each mutant copies this project to a temporary directory, plants one
realistic defect (the purpose filter bypassed, a restricted right left
unbound, a replayed or older event
admitted, a staged result written to `MAIN`, a lease admitted from another
recovery epoch or generation, and their neighbours) and requires
`lake build` to fail: a theorem or reachability witness must notice. The
checkout is never edited.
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
S8 = "PluginS8.lean"
M = "MonotonicIngress.lean"
Q = "StagingQuarantine.lean"
F = "FencedAdmission.lean"
A = "AnswerFamily.lean"
MUTANTS: list[tuple[str, str, str, str]] = [
    ("publish manifest before parts", A, " ∧ attached = directory then", " then"),
    ("omit a key from the commitment", A, "e.key :: e.digest ::", "e.digest ::"),
    ("judge a part independently", A, "(_part : Entry) : Bool := active",
     "(part : Entry) : Bool := decide (part.bytes > 0)"),
    ("rely on a partial family", A, "decide (0 < required ∧ verified = required)", "decide (0 < required)"),
    ("expose an unmerged intake", A, "landing true intake = main ∨ merged", "True"),
    ("leave intake unsettled", F, "then (true, true, true)", "then (true, true, false)"),
    ("ignore intermediate retirement", F, "f.history.all id &&", "true &&"),
    ("an undone edit still retires", F, "history := f.history.dropLast", "history := f.history"),
    ("judge the intake", F, "&& f.candidate &&", "&& f.intake &&"),
    ("drop authority", F, "&& f.authority", "&& true"),
    ("require expired transport", F, "waiting && approved", "_transport && waiting && approved"),
    ("omit merge check", F, "approved && applicable f", "approved && true"),
    ("extensions unsigned", S8, ":= (body, extension)", ":= (body, ([] : List UInt8))"),
    ("cross-branch admission", F, " && lease.origin == lease.target_branch", ""),
    ("completion after cancellation", F, "  run.running && run.attempt", "  true && run.attempt"),
    ("(a) the purpose filter is bypassed", S8,
     "  | some purpose => acting == some purpose",
     "  | some _ => true"),
    ("the Read beside a write is left unbound", S8,
     "  (⟨r.read, r.sensitive, r.reveal, false⟩, ⟨false, false, false, r.write⟩)",
     "  (⟨r.read && !r.write, r.sensitive, r.reveal, false⟩, ⟨r.read && r.write, false, false, r.write⟩)"),
    ("the restricted rights are left unbound beside a write", S8,
     "  (⟨r.read, r.sensitive, r.reveal, false⟩, ⟨false, false, false, r.write⟩)",
     "  (⟨r.read, r.sensitive && !r.write, r.reveal && !r.write, false⟩,\n"
     "    ⟨false, r.sensitive && r.write, r.reveal && r.write, r.write⟩)"),
    ("(b) `>=` for `>`: the admitted sequence is admitted again", M,
     "  | some last => decide (seq ≤ last)",
     "  | some last => decide (seq < last)"),
    ("(b) the sequence guard is dropped", M,
     "  if stale state.cursor event.seq then state\n  else { cursor",
     "  { cursor"),
    ("(c) a staged result is written to MAIN", Q,
     "  if staged then intake else main",
     "  if staged then main else main"),
    ("the quarantine check is dropped", Q,
     "  !grants.any fun g => g.holder == agent && g.target == .branch main && escapes.any (· ∈ g.rights)",
     "  true"),
    ("a staged plugin's write on MAIN is let through", Q,
     "    (staged && spec.target == .branch main && writesMain.any (· ∈ spec.rights))",
     "    false"),
    ("a lifecycle right on a scope is let through", Q,
     "  if offBranch && lifecycle.any (· ∈ spec.rights) then 2",
     "  if false then 2"),
    ("(d) the recovery_epoch check is omitted", F,
     "  lease.home == host.home && lease.epoch == host.epoch",
     "  lease.home == host.home"),
    ("(d) the generation check is omitted", F,
     "  run.running && run.attempt == lease.generation && decide",
     "  run.running && decide"),
    ("an expired attempt's probe fences nothing", F,
     "then { run with fenced := max run.fenced g } else run",
     "then run else run"),
    ("issue ignores dispatch deadline", F, "min (now + runtime) deadline", "now + runtime"),
    ("renewal ignores dispatch deadline", F, "renew h s.run l now span s.untilTime",
     "renew h s.run l now span (now + span)"),
    ("a stale lease renews", F, "if admits h r l now then", "if true then"),
    ("a renewal ignores the ceiling", F, "(min cap (now + span))", "(now + span)"),
    ("an expired lease is admitted", F,
     "  verify host lease && decide (now < lease.expiresAt) && requireLive run lease",
     "  verify host lease && requireLive run lease"),
]


def build(project: pathlib.Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(LAKE), "build"], cwd=project, capture_output=True, text=True,
                          encoding="utf-8", errors="replace")


def kill(label: str, name: str, production: str, mutant: str) -> bool:
    source = (HERE / name).read_text(encoding="utf-8")
    if source.count(production) != 1:
        print(f"| {label} | stale: production text occurs {source.count(production)} times |")
        return False
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / "AdmissionSoundness"
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake", "mutants.py"))
        (project / name).write_text(source.replace(production, mutant), encoding="utf-8")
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
