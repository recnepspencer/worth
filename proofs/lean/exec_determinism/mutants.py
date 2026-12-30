#!/usr/bin/env python3
"""Require a Lean error in the mutated module for every changed settlement rule."""

import pathlib
import shutil
import subprocess
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
MODEL = "ExecDeterminism.lean"
LAKE = shutil.which("lake") or str(pathlib.Path.home() / ".elan" / "bin" / "lake")

MUTANTS = [
    ("discard the prefix on a miss", "prior.2 + debit.2) else prior", "prior.2 + debit.2) else ((0,0),0)"),
    ("sum sibling spans", "then max l.span r.span", "then l.span + r.span"),
    ("discard the transient peak", "add l.paid r.high", "add l.paid r.paid"),
    ("omit the prior ledger", "fits (add prior s.high) limit", "fits s.high limit"),
    ("ignore the nested limit", "s.valid && fits s.high limit", "s.valid"),
    ("bill the loan peak", "⟨c, c.1, q, fits c q⟩", "⟨q, c.1, q, fits c q⟩"),
    ("branch on raw unit_ceiling without reserving", "⟨paid, high, value⟩",
     "⟨paid, high, if cap.1 == 3 then none else value⟩"),
    ("settle only spent", "let demand := bill.asked", "let demand := bill.spent"),
    ("test speculation against spent", "fits attempt.asked balance", "fits attempt.spent balance"),
    ("static ceiling as balance", "else settle balance (meter balance", "else settle balance (meter wide"),
    ("charge twice", "let debit := bill.spent", "let debit := add bill.spent bill.spent"),
    ("skip prefix on error", "let debit := bill.spent",
     "let debit := if bill.answer.isSome then bill.spent else (0,0)"),
    ("drop byte demand", "max a.1 b.1, max a.2 b.2", "max a.1 b.1, a.2"),
    ("forget the deciding field", "(base.1, s.2 ++ [key])", "(base.1, s.2)"),
    ("retain partial field writes", "(base.1, s.2 ++ [key])", "(s.1, s.2 ++ [key])"),
    ("report a proposed field", "s.2 ++ [r]), target)", "s.2 ++ [r]), n)"),
    ("ignore the remaining balance", "decide (a.cost ≤ left)", "true"),
    ("reuse a refused charge", "!a.refused", "true"),
    ("reuse a stale error", "independent || ps.isEmpty", "true"),
    ("skip the conflict check", "!m.conflict ps p", "true"),
    ("retry on the old base", "then a else m.eval s left x.1", "then a else m.eval base left x.1"),
    ("drop the new footprint", "(left - a.cost) (ps ++ [w]) xs", "(left - a.cost) ps xs"),
    ("forget failed work", "x\n    match a.answer with\n    | .error e => (some e, s, left - a.cost)",
     "x\n    match a.answer with\n    | .error e => (some e, s, left)"),
    ("ignore a stage refusal", "| .error e => (some e, s, left - a.cost)\n      | .ok (t, w)",
     "| .error _ => settle m independent base cap s (left - a.cost) ps xs\n      | .ok (t, w)"),
    ("omit the empty interval read", "⟨.ok (d, i), i, false⟩",
     "⟨.ok (d, if i == 6 && !s.contains i then 0 else i), i, false⟩"),
    ("report the proposal instead of the staged write", ".ok (s ++ [w], w)", ".ok (s ++ [w], d)"),
    ("report the original key after retry", ".ok (s ++ [w], w)",
     ".ok (s ++ [w], if r == 6 then r else w)"),
    ("let the answer outrank the kept refusal",
     "    match kept with\n    | some refusal => .error refusal\n    | none => .ok answer",
     "    match kept with\n    | _ => .ok answer"),
    ("keep only the last refusal", "(kept.or asked.1)", "(asked.1.or kept)"),
    ("forget what was kept at a step that fits", "(kept.or asked.1)", "asked.1"),
]


def build(directory):
    return subprocess.run([LAKE, "build"], cwd=directory, capture_output=True,
                          encoding="utf-8", errors="replace")


def killed(label, original, changed):
    source = (HERE / MODEL).read_text(encoding="utf-8")
    if source.count(original) != 1:
        print(f"| {label} | stale mutation |")
        return False
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / HERE.name
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake", "mutants.py"))
        (project / MODEL).write_text(source.replace(original, changed), encoding="utf-8")
        result = build(project)
    errors = sum("error:" in line and MODEL + ":" in line
                 for line in (result.stdout + result.stderr).splitlines())
    failed = result.returncode != 0 and errors > 0
    print(f"| {label} | {'killed' if failed else 'SURVIVED'} | {errors} |")
    return failed


def main():
    if build(HERE).returncode:
        raise SystemExit("the unmutated project does not build")
    print("| Mutant | Result | Lean errors |\n|---|---|---|")
    survivors = [label for label, old, new in MUTANTS if not killed(label, old, new)]
    print("survivors:", len(survivors))
    return int(bool(survivors))


if __name__ == "__main__":
    raise SystemExit(main())
