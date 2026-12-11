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
    ("ignore the remaining balance", "decide (a.cost ≤ left)", "true"),
    ("reuse a refused charge", "!a.refused", "true"),
    ("reuse a stale error", "independent || ps.isEmpty", "true"),
    ("skip the conflict check", "!m.conflict ps p", "true"),
    ("retry on the old base", "then a else m.eval s left x.1", "then a else m.eval base left x.1"),
    ("drop the new footprint", "(left - a.cost) (ps ++ [p]) xs", "(left - a.cost) ps xs"),
    ("forget failed work", "| .error e => (some e, s, left - a.cost)\n    | .ok (d, p)",
     "| .error e => (some e, s, left)\n    | .ok (d, p)"),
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
