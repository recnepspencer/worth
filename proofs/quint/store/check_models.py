#!/usr/bin/env python3
"""Check the store Quint models and refute every mutant.

Usage: python3 proofs/quint/store/check_models.py

Each model as built is simulated and then verified by Apalache up to its
step bound; each mutant must be refuted (Apalache finds the invariant
violated) within the same bound. The bound covers every counterexample the
mutants need (the longest, a reused epoch, takes 9 steps; the blob mutants
take at most 5). Then the ITF trace the worth-store suite records from the
real store is replayed through `DoubleCrashRecoveryTrace`. Runs from a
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
TRACE = HERE / "DoubleCrashRecoveryTrace.qnt"
TRACES = [HERE / "recovery.itf.json"]
RECOVERY, CHECKPOINT, BLOBS = "10", "10", "6"

# (module, invariant, must hold, step bound)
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


def run(module: str, invariant: str, holds: bool, steps: str, scratch: str) -> bool:
    mode = ["check", str(MODELS), module, invariant, "--samples", "5000", "--steps", "14", "--verify", steps] \
        if holds else ["refute", str(MODELS), module, invariant, "--verify", steps]
    result = subprocess.run([sys.executable, str(RUNNER), *mode], cwd=scratch, capture_output=True, text=True)
    passed = result.returncode == 0
    verdict = ("holds" if holds else "refuted") if passed else "FAILED"
    print(f"| {module} | `{invariant}` | {verdict} | {steps} |", flush=True)
    if not passed:
        print(result.stdout[-2000:] + result.stderr[-2000:], file=sys.stderr)
    return passed


def main() -> int:
    print("| Module | Invariant | Result | Apalache steps |\n|---|---|---|---|")
    with tempfile.TemporaryDirectory(prefix="store-quint-") as scratch:
        failed = [module for module, invariant, holds, steps in RUNS if not run(module, invariant, holds, steps, scratch)]
        trace = subprocess.run(
            [sys.executable, str(RUNNER), "trace", str(TRACE), *map(str, TRACES)],
            cwd=scratch, capture_output=True, text=True,
        )
    replayed = trace.returncode == 0
    print(f"| DoubleCrashRecoveryTrace | `matches` on {len(TRACES)} recorded trace | "
          f"{'replayed' if replayed else 'FAILED'} | - |", flush=True)
    if not replayed:
        print(trace.stdout[-2000:] + trace.stderr[-2000:], file=sys.stderr)
    return 1 if failed or not replayed else 0


if __name__ == "__main__":
    sys.exit(main())
