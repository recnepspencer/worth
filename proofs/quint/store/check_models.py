#!/usr/bin/env python3
"""Check the store Quint models, witness their scenarios, refute every mutant
and replay every recorded trace.

Usage: python3 proofs/quint/store/check_models.py

Each model as built is simulated (`quint run`) and then verified by Apalache
up to its step bound; each mutant must be refuted (Apalache finds the
invariant violated) within the same bound. The bound covers every
counterexample the mutants need (the longest, a reused epoch, takes 9 steps;
the blob mutants take at most 5). Each model's witness scenario must be
reached on the unmutated model by simulation and by Apalache within the same
bound, so no invariant holds vacuously. Then the ITF traces the worth-store
suite records from the real store are replayed: `recovery.itf.json`
(tests/suite/formal_vectors.rs) through `DoubleCrashRecoveryTrace`, and
`checkpoint.itf.json` and `blob_gc.itf.json` (tests/suite/quint_traces.rs)
through `UnifiedCheckpointTrace` and `BlobStagingGcTrace`. Runs from a
scratch directory so Apalache's output stays out of the tree. Needs quint on
PATH (or QUINT) and a JRE.
"""

from __future__ import annotations

import pathlib
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
RUNNER = HERE.parents[2] / "tools/quint/run_quint.py"
MODELS = HERE / "StoreModels.qnt"
RECOVERY, CHECKPOINT, BLOBS = "10", "10", "6"
SAMPLES, STEPS = "5000", "14"

# (module, invariant, must hold, Apalache step bound)
RUNS: list[tuple[str, str, bool, str]] = [
    ("Recovers", "Safe", True, RECOVERY),
    ("ReusesTheEpoch", "StampsNeverReissued", False, RECOVERY),
    ("ReservesInMemory", "FramesWithinReservation", False, RECOVERY),
    ("RecordsAnUnsyncedCut", "ReplayedPrefixKept", False, RECOVERY),
    ("MintsBeforeSync", "ReceiptsDurable", False, RECOVERY),
    ("Checkpoints", "Recoverable", True, CHECKPOINT),
    ("DeletesBeforePublishing", "Recoverable", False, CHECKPOINT),
    ("PublishesBeforeTheIndex", "Recoverable", False, CHECKPOINT),
    ("RetiresPastTheCutoff", "Recoverable", False, CHECKPOINT),
    ("PublishesUnsealed", "Recoverable", False, CHECKPOINT),
    ("Collects", "Safe", True, BLOBS),
    ("AbortDeletesChunks", "StagedChunksPresent", False, BLOBS),
    ("IgnoresLeases", "StagedChunksPresent", False, BLOBS),
    ("CollectsYoungBlobs", "ReferencesResolve", False, BLOBS),
]

# (module, witness scenario, Apalache step bound)
WITNESSES: list[tuple[str, str, str]] = [
    ("Recovers", "witnessDoubleCrashReplay", RECOVERY),
    ("Checkpoints", "witnessPublishedAndRetired", CHECKPOINT),
    ("Collects", "witnessLeaseSurvivesSweep", BLOBS),
]

# (model file, trace module, recorded trace)
TRACES: list[tuple[pathlib.Path, str, pathlib.Path]] = [
    (HERE / "DoubleCrashRecoveryTrace.qnt", "DoubleCrashRecoveryTrace", HERE / "recovery.itf.json"),
    (HERE / "UnifiedCheckpoint.qnt", "UnifiedCheckpointTrace", HERE / "checkpoint.itf.json"),
    (HERE / "BlobStagingGc.qnt", "BlobStagingGcTrace", HERE / "blob_gc.itf.json"),
]


def report(mode: str, module: str, prop: str, args: list[str], verdict: str, checker: str, scratch: str) -> bool:
    result = subprocess.run([sys.executable, str(RUNNER), *args], cwd=scratch, capture_output=True, text=True)
    passed = result.returncode == 0
    print(f"| {mode} | {module} | `{prop}` | {verdict if passed else 'FAILED'} | {checker} |", flush=True)
    if not passed:
        print(result.stdout[-2000:] + result.stderr[-2000:], file=sys.stderr)
    return passed


def main() -> int:
    simulated = f"quint run {SAMPLES} samples x {STEPS} steps"
    print("| Mode | Module | Property | Result | Checker (samples, steps) |\n|---|---|---|---|---|")
    failed: list[str] = []
    with tempfile.TemporaryDirectory(prefix="store-quint-") as scratch:
        for module, invariant, holds, steps in RUNS:
            if holds:
                args = ["check", str(MODELS), module, invariant, "--samples", SAMPLES, "--steps", STEPS,
                        "--verify", steps]
                ok = report("check", module, invariant, args, "holds", f"{simulated}; Apalache {steps} steps", scratch)
            else:
                args = ["refute", str(MODELS), module, invariant, "--verify", steps]
                ok = report("refute", module, invariant, args, "refuted", f"Apalache {steps} steps", scratch)
            failed += [] if ok else [module]
        for module, scenario, steps in WITNESSES:
            args = ["witness", str(MODELS), module, scenario, "--samples", SAMPLES, "--steps", STEPS,
                    "--verify", steps]
            ok = report("witness", module, scenario, args, "reached", f"{simulated}; Apalache {steps} steps", scratch)
            failed += [] if ok else [scenario]
        for spec, module, trace in TRACES:
            args = ["trace", str(spec), str(trace), "--module", module]
            ok = report("trace", module, f"matches on {trace.name}", args, "replayed",
                        "quint test (TypeScript), 1 sample", scratch)
            failed += [] if ok else [module]
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
