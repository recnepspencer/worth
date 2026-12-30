#!/usr/bin/env python3
"""Kill the stopped attempt model's mutants.

Usage: python3 proofs/lean/composition/stopped_attempt/mutants.py

Each mutant copies this project to a temporary directory, changes one
modelled rule there, and requires `lake build` to fail: a theorem or the
conformance vector must notice. The checkout is never edited.
"""

from __future__ import annotations

import concurrent.futures
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
LAKE = pathlib.Path.home() / ".elan" / "bin" / "lake"
MODEL = "StoppedAttempt.lean"

# (label, production text (exactly once), mutant text)
MUTANTS: list[tuple[str, str, str]] = [
    ("invent a storage stop for a visible refusal",
     "then .decode author payload", "then .stopped .storage"),
    ("overwrite the first hard fault", "held.or observed", "observed.or held"),
    ("relabel an upstream refusal", "upstream.getD reader", "reader"),
    ("authorize the visible reader", "if visible author then", "if visible reader then"),
    ("pass undecided evidence", "some .undecided => .undecided", "some .undecided => .pass"),
    ("early reference publication", "if candidate.published && bound", "if bound"),
    ("seal a broken reference", "if candidate.published && bound", "if candidate.published"),
    ("consult the callback before the remembered fault",
     "  | some stop, _ => .error stop\n",
     "  | some _, .no reason => .ok (.no reason)\n  | some stop, _ => .error stop\n"),
    ("replace an earlier budget stop with cancellation",
     "w.met.or (some .cancelled)", "some .cancelled"),
    ("save a refused demand",
     "if clean then result.toOption.toList else []",
     "if clean then result.toOption.toList else [.yes 0]"),
    ("keep the meter only in scopes with lookups",
     "(units : Nat) : Option Stop × Work :=\n  w.charge units",
     "(units : Nat) : Option Stop × Work :=\n  if _lookups then w.charge units else (none, w)"),
    ("drop the fault between the producer's reads and admission",
     "  | .stopped stop => some (.stopped stop)\n  | .value _ | .refused _ => none",
     "  | .stopped _ | .value _ | .refused _ => none"),
    ("store a stop with the refusal tag",
     "  | .stopped _ => none\n", "  | .stopped _ => some (2, 0)\n"),
    ("record a memo stop only in typed parents",
     "(heard && typed) || ends stop", "heard && typed"),
    ("give preview settlement its own root",
     "def settlementWork (w : Work) : Work := w",
     "def settlementWork (_ : Work) : Work := {}"),
    ("let a nested scope's stop end every demand around it",
     "  | .budget | .cancelled => true\n  | .nested | .unreadable => false",
     "  | .budget | .cancelled | .nested => true\n  | .unreadable => false"),
    ("take an unreadable row for the rule's own answer",
     "  | .rule => stop != .nested\n", "  | .rule => ends stop\n"),
    ("save a demand beside a refusal it hid",
     "    { rest with clean := step.1.isNone && rest.clean }",
     "    { rest with clean := (step.1.isNone || !remembers reader false .budget) && rest.clean }"),
    ("let a producer hide the stop of its lent work",
     "  | .rule => stop != .nested\n", "  | .rule => stop == .unreadable\n"),
    ("take up a rehearsal that was refused something",
     "if t.refusals.isEmpty && !passes w.scope total", "if !passes w.scope total"),
    ("take up a rehearsal past the request's limit",
     "!passes w.scope total && !passes w.limit total then", "!passes w.scope total then"),
    ("take up a rehearsal past the scope around it",
     "!passes w.scope total && !passes w.limit total then", "!passes w.limit total then"),
    ("spend a rehearsal twice",
     "some { w with spent := total }", "some { w with spent := total + t.work.spent }"),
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
        changed = source.replace(production, mutant)
        (project / MODEL).write_text(changed)
        result = build(project)
    # Reject malformed models. Every diagnostic must be inside a proof,
    # and report a failed proof obligation rather than a parser error.
    log = result.stdout + result.stderr
    diagnostics = re.findall(r"error: StoppedAttempt\.lean:(\d+):\d+: (.*)", log)
    lines = changed.splitlines()
    def proof(line: str, message: str) -> str:
        declaration = next((s for s in reversed(lines[:int(line)])
                            if s and not s[0].isspace()), "")
        if not declaration.startswith("theorem "):
            return ""
        if not message.startswith(("unsolved goals", "Tactic", "Type mismatch",
                                   "Application type mismatch", "failed to synthesize")):
            return ""
        return declaration.split()[1]
    proofs = [proof(*diagnostic) for diagnostic in diagnostics]
    killed = result.returncode != 0 and bool(proofs) and all(proofs)
    if not killed:
        print(diagnostics, file=sys.stderr)
    print(f"| {label} | {'killed' if killed else 'SURVIVED'} | {', '.join(sorted(set(proofs)))} |")
    return killed


def main() -> int:
    if build(HERE).returncode != 0:
        print("the unmutated project does not build", file=sys.stderr)
        return 1
    print("| Mutant | Result | Failed proofs |\n|---|---|---|")
    # Each build has its own copy, so they run side by side.
    with concurrent.futures.ThreadPoolExecutor(max_workers=6) as pool:
        killed = list(pool.map(lambda mutant: kill(*mutant), MUTANTS))
    survivors = [mutant[0] for mutant, dead in zip(MUTANTS, killed) if not dead]
    for label in survivors:
        print(f"survived: {label}", file=sys.stderr)
    return 1 if survivors else 0


if __name__ == "__main__":
    sys.exit(main())
