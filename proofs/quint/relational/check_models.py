#!/usr/bin/env python3
"""Check the relational Quint models, witness their scenarios, refute every
mutant and replay every recorded trace.

Usage: python3 proofs/quint/relational/check_models.py

Each model as built is simulated (`quint run`) and then verified by Apalache
up to its step bound; each mutant must be refuted (Apalache finds `Safe`
violated) within the same bound. The bound covers every counterexample the
mutants need (the longest, a merge over a conflict, takes 5 steps; the undo
mutants take 3). Each witness scenario (a three-way merge, a merge conflict,
a stale and a rewound commit fenced, a redo re-enqueueing an effect, an undo
fenced by a sent effect) must be reached on the unmutated model by
simulation and by Apalache within the same bound, so `Safe` never holds
vacuously. Then the ITF traces the worth-relational suite records from a
real home (`tests/suite/quint_traces.rs`) are replayed through the trace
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
SAMPLES, STEPS = "5000", "16"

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

# (model file, module, witness scenario)
WITNESSES: list[tuple[pathlib.Path, str, str]] = [
    (GIT, "SemanticGit", "witnessThreeWayMerge"),
    (GIT, "SemanticGit", "witnessMergeConflict"),
    (GIT, "SemanticGit", "witnessStaleCommitFenced"),
    (GIT, "SemanticGit", "witnessRewoundCommitFenced"),
    (UNDO, "Undoes", "witnessRedoReenqueues"),
    (UNDO, "Undoes", "witnessSentEffectFencesUndo"),
]

TRACES: list[tuple[pathlib.Path, str, pathlib.Path]] = [
    (GIT, "SemanticGitTrace", CONFORMANCE / "semantic_git.itf.json"),
    (UNDO, "WorkspaceUndoTrace", CONFORMANCE / "workspace_undo.itf.json"),
]


def report(mode: str, module: str, prop: str, args: list[str], verdict: str, checker: str, scratch: str) -> bool:
    result = subprocess.run([sys.executable, str(RUNNER), *args], cwd=scratch, capture_output=True, text=True)
    passed = result.returncode == 0
    print(f"| {mode} | {module} | `{prop}` | {verdict if passed else 'FAILED'} | {checker} |", flush=True)
    if not passed:
        print(result.stdout[-2000:] + result.stderr[-2000:], file=sys.stderr)
    return passed


def main() -> int:
    both = f"quint run {SAMPLES} samples x {STEPS} steps; Apalache {BOUND} steps"
    print("| Mode | Module | Property | Result | Checker (samples, steps) |\n|---|---|---|---|---|")
    failed: list[str] = []
    with tempfile.TemporaryDirectory(prefix="relational-quint-") as scratch:
        for spec, module, holds in RUNS:
            if holds:
                args = ["check", str(spec), module, "Safe", "--samples", SAMPLES, "--steps", STEPS, "--verify", BOUND]
                ok = report("check", module, "Safe", args, "holds", both, scratch)
            else:
                args = ["refute", str(spec), module, "Safe", "--verify", BOUND]
                ok = report("refute", module, "Safe", args, "refuted", f"Apalache {BOUND} steps", scratch)
            failed += [] if ok else [module]
        for spec, module, scenario in WITNESSES:
            args = ["witness", str(spec), module, scenario, "--samples", SAMPLES, "--steps", STEPS, "--verify", BOUND]
            failed += [] if report("witness", module, scenario, args, "reached", both, scratch) else [scenario]
        for spec, module, trace in TRACES:
            args = ["trace", str(spec), str(trace), "--module", module]
            ok = report("trace", module, f"matches on {trace.name}", args, "replayed",
                        "quint test (TypeScript), 1 sample", scratch)
            failed += [] if ok else [module]
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
