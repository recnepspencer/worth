#!/usr/bin/env python3
"""Check the relational Quint models and refute every mutant.

Usage: python3 proofs/quint/relational/check_models.py

Each model as built is simulated and then verified by Apalache up to its
step bound; each mutant must be refuted (Apalache finds `Safe` violated)
within the same bound. The bound covers every counterexample the mutants
need (the longest, a merge over a conflict, takes 5 steps; the undo mutants
take 3). Then the ITF traces the worth-relational suite records from a real
home (`tests/suite/quint_traces.rs`) are replayed through the trace
modules. Runs from a scratch directory so Apalache's output stays out of
the tree. Needs quint on PATH (or QUINT) and a JRE.
"""

from __future__ import annotations

import pathlib
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
RUNNER = HERE.parents[2] / "tools/quint/run_quint.py"
CONFORMANCE = HERE.parent / "conformance"
GIT = HERE / "SemanticGitVerify.qnt"
UNDO = HERE / "WorkspaceUndo.qnt"
BOUND = "6"

# (model file, module, must hold)
RUNS: list[tuple[pathlib.Path, str, bool]] = [
    (GIT, "SemanticGit", True),
    (GIT, "AdmitsStaleReads", False),
    (GIT, "IgnoresRewinds", False),
    (GIT, "MergesOverConflicts", False),
    (UNDO, "Undoes", True),
    (UNDO, "UndoesPartOfAGroup", False),
    (UNDO, "UndoesSentEffects", False),
    (UNDO, "KeepsUndoneEffectsPending", False),
    (UNDO, "RedoLeavesEffectsCancelled", False),
]

TRACES: list[tuple[pathlib.Path, str, pathlib.Path]] = [
    (GIT, "SemanticGitTrace", CONFORMANCE / "semantic_git.itf.json"),
    (UNDO, "WorkspaceUndoTrace", CONFORMANCE / "workspace_undo.itf.json"),
]


def run(spec: pathlib.Path, module: str, holds: bool, scratch: str) -> bool:
    mode = ["check", str(spec), module, "Safe", "--samples", "5000", "--steps", "16", "--verify", BOUND] \
        if holds else ["refute", str(spec), module, "Safe", "--verify", BOUND]
    result = subprocess.run([sys.executable, str(RUNNER), *mode], cwd=scratch, capture_output=True, text=True)
    passed = result.returncode == 0
    verdict = ("holds" if holds else "refuted") if passed else "FAILED"
    print(f"| {module} | `Safe` | {verdict} | {BOUND} |", flush=True)
    if not passed:
        print(result.stdout[-2000:] + result.stderr[-2000:], file=sys.stderr)
    return passed


def replay(spec: pathlib.Path, module: str, trace: pathlib.Path, scratch: str) -> bool:
    result = subprocess.run(
        [sys.executable, str(RUNNER), "trace", str(spec), str(trace), "--module", module],
        cwd=scratch, capture_output=True, text=True,
    )
    passed = result.returncode == 0
    print(f"| {module} | `matches` on {trace.name} | {'replayed' if passed else 'FAILED'} | - |", flush=True)
    if not passed:
        print(result.stdout[-2000:] + result.stderr[-2000:], file=sys.stderr)
    return passed


def main() -> int:
    print("| Module | Invariant | Result | Apalache steps |\n|---|---|---|---|")
    with tempfile.TemporaryDirectory(prefix="relational-quint-") as scratch:
        failed = [module for spec, module, holds in RUNS if not run(spec, module, holds, scratch)]
        failed += [module for spec, module, trace in TRACES if not replay(spec, module, trace, scratch)]
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
