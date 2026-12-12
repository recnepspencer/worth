#!/usr/bin/env python3
"""Check the relational Quint models, witness their scenarios, refute every
mutant and replay every recorded trace.

Usage: python3 proofs/quint/relational/check_models.py [--jobs N]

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
modules. Rows run concurrently through `tools/quint/run_batch.py`
(`--jobs N`, default min(4, CPU count)), each `run_quint.py` call in its own
scratch directory with its own Apalache server, and print in the fixed order
below. Needs quint on PATH (or QUINT) and a JRE.
"""

from __future__ import annotations

import argparse
import pathlib
import sys

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "tools/quint"))
import run_batch  # noqa: E402  (the shared Quint scheduler, beside run_quint.py)

CONFORMANCE = HERE.parent / "conformance"
GIT = HERE / "SemanticGitVerify.qnt"
UNDO = HERE / "WorkspaceUndo.qnt"
OWNER = HERE / "InitialOwner.qnt"
BINDING = HERE / "DeclarationBinding.qnt"
BOUND = "6"
SAMPLES, STEPS = "5000", "16"

# (model file, module, must hold)
RUNS: list[tuple[pathlib.Path, str, bool]] = [
    (OWNER, "Enrolled", True),
    (OWNER, "HalfEnrollment", False),
    (OWNER, "ReelectOwner", False),
    (OWNER, "RepeatBootstrap", False),
    (OWNER, "RestoreGrant", False),
    (OWNER, "ReactivateOwner", False),
    (BINDING, "BindsDeclarations", True),
    (BINDING, "SkipWal", False),
    (BINDING, "SkipTop", False),
    (BINDING, "IgnoreIndex", False),
    (BINDING, "IgnoreProgram", False),
    (BINDING, "IgnoreCount", False),
    (BINDING, "IgnoreOrder", False),
    (BINDING, "AllowUnbound", False),
    (GIT, "SemanticGit", True),
    (GIT, "ScopeMove", True),
    (GIT, "LeavesOldRows", False),
    (GIT, "IgnoresPlacement", False),
    (GIT, "RefusesLocalEdit", False),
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
    (OWNER, "Enrolled", "witnessLostReply"),
    (OWNER, "Enrolled", "witnessReserved"),
    (OWNER, "Enrolled", "witnessRevoked"),
    (OWNER, "Enrolled", "witnessSuspended"),
    (BINDING, "BindsDeclarations", "witnessWal"),
    (BINDING, "BindsDeclarations", "witnessProgram"),
    (BINDING, "BindsDeclarations", "witnessSwap"),
    (BINDING, "BindsDeclarations", "witnessSuffix"),
    (GIT, "ScopeMove", "witnessClusterRekey"),
    (GIT, "ScopeMove", "witnessLocalMerge"),
    (GIT, "ScopeMove", "witnessPlacementConflict"),
    (GIT, "SemanticGit", "witnessThreeWayMerge"),
    (GIT, "SemanticGit", "witnessMergeConflict"),
    (GIT, "SemanticGit", "witnessStaleCommitFenced"),
    (GIT, "SemanticGit", "witnessRewoundCommitFenced"),
    (UNDO, "Undoes", "witnessRedoReenqueues"),
    (UNDO, "Undoes", "witnessSentEffectFencesUndo"),
]

TRACES: list[tuple[pathlib.Path, str, pathlib.Path]] = [
    (OWNER, "OwnerTrace", HERE / "initial_owner.itf.json"),
    (BINDING, "DeclarationTrace", HERE / "declaration_binding.itf.json"),
    (GIT, "ScopeMoveTrace", HERE / "scope_move.itf.json"),
    (GIT, "SemanticGitTrace", CONFORMANCE / "semantic_git.itf.json"),
    (UNDO, "WorkspaceUndoTrace", CONFORMANCE / "workspace_undo.itf.json"),
]


# (mode, module, property, run_quint.py arguments, verdict when passed, checker)
Row = tuple[str, str, str, list[str], str, str]


def report(row: Row, outcome: run_batch.Outcome) -> bool:
    mode, module, prop, _, verdict, checker = row
    print(f"| {mode} | {module} | `{prop}` | {verdict if outcome.passed else 'FAILED'} | {checker} |", flush=True)
    if not outcome.passed:
        print(outcome.output[-4000:], file=sys.stderr)
    return outcome.passed


def rows() -> list[Row]:
    both = f"quint run {SAMPLES} samples x {STEPS} steps"
    table: list[Row] = []
    for spec, module, holds in RUNS:
        bound = "10" if spec == BINDING else BOUND
        if holds:
            args = ["check", str(spec), module, "Safe", "--samples", SAMPLES, "--steps", STEPS, "--verify", bound]
            table.append(("check", module, "Safe", args, "holds", f"{both}; Apalache {bound} steps"))
        else:
            args = ["refute", str(spec), module, "Safe", "--verify", bound]
            table.append(("refute", module, "Safe", args, "refuted", f"Apalache {bound} steps"))
    for spec, module, scenario in WITNESSES:
        bound = "10" if spec == BINDING else BOUND
        args = ["witness", str(spec), module, scenario, "--samples", SAMPLES, "--steps", STEPS, "--verify", bound]
        table.append(("witness", module, scenario, args, "reached", f"{both}; Apalache {bound} steps"))
    for spec, module, trace in TRACES:
        args = ["trace", str(spec), str(trace), "--module", module]
        table.append(("trace", module, f"matches on {trace.name}", args, "replayed",
                      "quint test (TypeScript), 1 sample"))
    return table


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("--jobs", type=int, default=run_batch.default_jobs())
    jobs = parser.parse_args(argv[1:]).jobs
    table = rows()
    print("| Mode | Module | Property | Result | Checker (samples, steps) |\n|---|---|---|---|---|")
    outcomes = run_batch.outcomes([row[3] for row in table], max(1, jobs))
    passed = [report(row, outcome) for row, outcome in zip(table, outcomes)]
    return 0 if all(passed) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv))
