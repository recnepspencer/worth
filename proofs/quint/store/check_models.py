#!/usr/bin/env python3
"""Check the store Quint models, witness their scenarios, refute every mutant
and replay every recorded trace.

Usage: python3 proofs/quint/store/check_models.py [--jobs N] [--replica | --part PART]

Each model as built is simulated (`quint run`) and then verified by Apalache
up to its step bound; each mutant must be refuted (Apalache finds the
invariant violated) within the same bound. The bound covers every
counterexample the mutants need (a second creation takes 11 steps, a reused epoch takes 9;
the blob mutants take at most 6). Except for the solver-only recursive and quorum witnesses, each scenario must be
reached on the unmutated model by simulation and by Apalache within the same
bound, so no invariant holds vacuously. The three-voter check explores five
macro-steps and four terms. Replay cluster.itf.json from worth-store
(tests/suite/voter_recovery/conformance.rs) through ClusterTrace and require
an early publication in the same trace to fail. Also replay the ITF traces
`directory.itf.json` from worth-query-host (tests/suite/directory_open/trace.rs)
through `DirectoryOpenTrace`, and the worth-store traces: `recovery.itf.json`
(tests/suite/formal_vectors.rs) and `deferred.itf.json`
(tests/suite/formal_vectors/deferred.rs) through `DoubleCrashRecoveryTrace`,
`chunked_wal.itf.json` (tests/suite/quint_traces/chunked.rs) through
`ChunkedWalTrace`, and
`checkpoint.itf.json` and `blob_gc.itf.json` (tests/suite/quint_traces.rs)
through `UnifiedCheckpointTrace` and `BlobStagingGcTrace`, and `backup.itf.json`
(tests/suite/backup.rs) through `CheckpointBackupTrace`. Replay `archive.itf.json`
from worth-relational (tests/suite/blob_retention/archive.rs) through
`ContinuousArchiveTrace`, and `column_spill_gc.itf.json` from worth-home
(tests/suite/quint_traces/column_spill.rs) through `ColumnSpillTrace`. WitnessedAudit checks the independently expected
terminal and pending rollover. Replay `audit.itf.json` from worth-devtools
(tests/suite/audit.rs) through `WitnessedAuditTrace`. `--replica` runs only the
ReplicaImport and ReplicaParts rows, and replays `replica_parts.itf.json`
through `ReplicaPartsTrace`. Rows run
concurrently through `tools/quint/run_batch.py` (`--jobs N`, default
min(4, CPU count)), each `run_quint.py` call in its own scratch directory with
its own Apalache server, and print in the fixed order below. Needs quint on
PATH (or QUINT) and a JRE.

`--part` runs one part of the table, for CI to run the parts as parallel jobs
(`QUINT_PARTS` in tools/proof_scope.py) with every bound unchanged:
`quorum-directory` (the cluster quorum model, the directory open model and the
premature-publication rejection), `recovery` (crash recovery and retries, with
their traces; it holds the Recovers check, the longest single call) and
`checkpoints-blobs-replica` (checkpoints, blobs, spills, audit, archive, backup
and replica). `PART_MODELS` gives each part its model files and, in
StoreModels.qnt, its as-built modules; a mutant goes with the as-built module
it follows in RUNS. `partition` checks that the parts run every call of the
full table exactly once.
"""

from __future__ import annotations

import argparse
import json
import tempfile
import pathlib
import sys
from collections import Counter

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "tools/quint"))
import run_batch  # noqa: E402  (the shared Quint scheduler, beside run_quint.py)

MODELS = HERE / "StoreModels.qnt"
DIRECTORY = "11"  # two five-phase creates separated by a close
RECOVERY, CHECKPOINT, BLOBS = "13", "10", "6"  # repeated recovery needs 13 steps
SPILLS = "8"  # a long field written, checkpointed, deleted and swept takes 8 steps
SAMPLES, STEPS = "5000", "14"

# (module, invariant, must hold, Apalache step bound)
RUNS: list[tuple[str, str, bool, str]] = [
    ("OpensDirectory", "Safe", True, DIRECTORY),
    ("IgnoresWriter", "Safe", False, DIRECTORY),
    ("Recreates", "Safe", False, DIRECTORY),
    ("OpensEmpty", "Safe", False, DIRECTORY),
    ("IgnoresHome", "Safe", False, DIRECTORY),
    ("WritesOnRefusal", "Safe", False, DIRECTORY),
    ("StealsLock", "Safe", False, DIRECTORY),
    ("ReservesEagerly", "Safe", False, DIRECTORY),
    ("DefersRepair", "Safe", False, DIRECTORY),
    ("Recovers", "Safe", True, RECOVERY),
    ("Retries", "Safe", True, "20"),
    ("ReusesReservation", "Fresh", False, "4"),
    ("DropsNamespace", "Repaired", False, "6"),
    ("DeletesBeforeAdmission", "Admitted", False, "1"),
    ("StallsAfterFailure", "Progress", False, "13"),
    ("ReusesTheEpoch", "StampsNeverReissued", False, RECOVERY),
    ("ReservesInMemory", "FramesWithinReservation", False, RECOVERY),
    ("RecordsAnUnsyncedCut", "ReplayedPrefixKept", False, RECOVERY),
    ("MintsBeforeSync", "ReceiptsDurable", False, RECOVERY),
    ("AnswersOnSync", "ReceiptsCovered", False, RECOVERY),
    ("ResetsCoverage", "ReceiptsCovered", False, RECOVERY),
    ("RepairsBeforeChecking", "EvidenceKept", False, RECOVERY),
    ("SkipsTailRepair", "RepairedBeforeServing", False, RECOVERY),
    ("IssuesBeforeReservation", "FramesWithinReservation", False, RECOVERY),
    ("AdvanceCutOnBegin", "RecordsWhole", False, RECOVERY),
    ("WrongWireEndOnScan", "ScanStopsAtWireEnd", False, RECOVERY),
    ("TruncateBelowDurableFloor", "DurableFloorKept", False, RECOVERY),
    ("Checkpoints", "Safe", True, CHECKPOINT),
    ("DeletesBeforePublishing", "Recoverable", False, CHECKPOINT),
    ("PublishesBeforeTheIndex", "Recoverable", False, CHECKPOINT),
    ("RetiresPastTheCutoff", "Recoverable", False, CHECKPOINT),
    ("PublishesUnsealed", "Recoverable", False, CHECKPOINT),
    ("SplitLsnAcrossSegments", "ChunkFramesInOneSegment", False, CHECKPOINT),
    ("Collects", "Safe", True, BLOBS),
    ("AbortDeletesChunks", "StagedChunksPresent", False, BLOBS),
    ("IgnoresReaders", "ReadersResolve", False, BLOBS),
    ("IgnoresLeases", "StagedChunksPresent", False, BLOBS),
    ("CollectsYoungBlobs", "ReferencesResolve", False, BLOBS),
    ("SpillsColumns", "Safe", True, SPILLS),
    ("FlushWalBeforeSpillBlob", "LoggedResolve", False, SPILLS),
    ("DropSpillFromLiveTrace", "RowsResolve", False, SPILLS),
    ("DropDerivedSettledRoot", "SettledResolve", False, SPILLS),
    ("ReleaseSpillPinBeforePublish", "PendingResolve", False, SPILLS),
    ("ForgetReleasedPins", "RowsResolve", False, SPILLS),
    ("Examines", "WitnessedExtendsExpected", True, "7"),
    ("TrustsPackage", "WitnessedExtendsExpected", False, "2"),
    ("Archives", "Safe", True, "8"),
    ("RetireBeforeAck", "PromisedPrefixSurvives", False, "3"),
    ("SkipOneFrame", "AppliedEqualsSelected", False, "4"),
    ("FinalRootOnlyRetention", "PromisedPrefixSurvives", False, "3"),
    ("ArchivePartialChunks", "ArchivedWhole", False, "3"),
    ("BacksUp", "Safe", True, CHECKPOINT),
    ("DropsBackupPin", "CompleteMeansReachable", False, CHECKPOINT),
    ("PublishesBackupEarly", "CompleteMeansReachable", False, CHECKPOINT),
    ("ConfirmsMissingBackup", "LostStaysAbsent", False, CHECKPOINT),
]

# (module, witness scenario, Apalache step bound)
WITNESSES: list[tuple[str, str, str]] = [
    ("OpensDirectory", "witnessCompetition", DIRECTORY),
    ("OpensDirectory", "witnessCreators", DIRECTORY),
    ("OpensDirectory", "witnessReopen", DIRECTORY),
    ("OpensDirectory", "witnessCleanReopen", DIRECTORY),
    ("OpensDirectory", "witnessInterrupted", DIRECTORY),
    ("OpensDirectory", "witnessUpper", DIRECTORY),
    ("Recovers", "witnessDoubleCrashReplay", RECOVERY),
    ("Recovers", "witnessDamageRefusal", RECOVERY),
    ("Recovers", "witnessRepeatedRecovery", RECOVERY),
    ("Recovers", "witnessDeferred", RECOVERY),
    ("Recovers", "witnessDeferredLog", RECOVERY),
    ("Recovers", "witnessTornChunk", RECOVERY),
    ("Checkpoints", "witnessPublishedAndRetired", CHECKPOINT),
    ("Collects", "witnessReaderAlone", BLOBS),
    ("Collects", "witnessLeaseSurvivesSweep", BLOBS),
    ("SpillsColumns", "witnessReclaimed", SPILLS),
    ("SpillsColumns", "witnessColdSettledKept", SPILLS),
    ("SpillsColumns", "witnessNamedDuringSweep", SPILLS),
    ("BacksUp", "witnessRetiredMidCopy", CHECKPOINT),
    ("Examines", "witnessRolloverPending", "5"),
    ("Archives", "witnessPartialDoubleCrash", "8"),
    ("BacksUp", "witnessLostCompletion", CHECKPOINT),
]

# (model file, trace module, recorded trace)
TRACES: list[tuple[pathlib.Path, str, pathlib.Path]] = [
    (HERE / "ClusterFailover.qnt", "ClusterTrace", HERE / "cluster.itf.json"),
    (HERE / "RecursiveRecovery.qnt", "RecursiveRecoveryTrace", HERE / "recursive.itf.json"),
    (HERE / "DirectoryOpen.qnt", "DirectoryOpenTrace", HERE / "directory.itf.json"),
    (HERE / "DoubleCrashRecoveryTrace.qnt", "DoubleCrashRecoveryTrace", HERE / "recovery.itf.json"),
    (HERE / "DoubleCrashRecoveryTrace.qnt", "DoubleCrashRecoveryTrace", HERE / "deferred.itf.json"),
    (HERE / "DoubleCrashRecoveryTrace.qnt", "ChunkedWalTrace", HERE / "chunked_wal.itf.json"),
    (HERE / "UnifiedCheckpoint.qnt", "UnifiedCheckpointTrace", HERE / "checkpoint.itf.json"),
    (HERE / "BlobStagingGc.qnt", "BlobStagingGcTrace", HERE / "blob_gc.itf.json"),
    (HERE / "BlobStagingGc.qnt", "ColumnSpillTrace", HERE / "column_spill_gc.itf.json"),
    (HERE / "WitnessedAudit.qnt", "WitnessedAuditTrace", HERE / "audit.itf.json"),
    (HERE / "ContinuousArchive.qnt", "ContinuousArchiveTrace", HERE / "archive.itf.json"),
    (HERE / "CheckpointBackup.qnt", "CheckpointBackupTrace", HERE / "backup.itf.json"),
]


# (mode, module, property, run_quint.py arguments, verdict when passed, checker)
Row = tuple[str, str, str, list[str], str, str]

PARTS = ("quorum-directory", "recovery", "checkpoints-blobs-replica")
# Each part's model files, and its as-built modules in StoreModels.qnt.
PART_MODELS: dict[str, tuple[str, ...]] = {
    "quorum-directory": ("ClusterFailover.qnt", "DirectoryOpen.qnt", "OpensDirectory"),
    "recovery": ("RecursiveRecovery.qnt", "DoubleCrashRecoveryTrace.qnt", "Recovers", "Retries"),
    "checkpoints-blobs-replica": (
        "UnifiedCheckpoint.qnt", "BlobStagingGc.qnt", "WitnessedAudit.qnt", "ContinuousArchive.qnt",
        "CheckpointBackup.qnt", "ReplicaImport.qnt",
        "Checkpoints", "Collects", "SpillsColumns", "Examines", "Archives", "BacksUp"),
}


def report(row: Row, outcome: run_batch.Outcome) -> bool:
    mode, module, prop, _, verdict, checker = row
    print(f"| {mode} | {module} | `{prop}` | {verdict if outcome.passed else 'FAILED'} | {checker} |", flush=True)
    if not outcome.passed:
        print(outcome.output[-4000:], file=sys.stderr)
    return outcome.passed


def replica_rows() -> list[Row]:
    model = "ReplicaImport"
    spec = str(HERE / f"{model}.qnt")
    invariant = "AppliedWithinDurablePrefix"
    table: list[Row] = []
    for mode, prop, result in [("check", invariant, "holds"), ("witness", "witnessRecovery", "reached"),
                               ("witness", "witnessSweptParts", "reached")]:
        args = [mode, spec, model, prop, "--samples", "2000", "--steps", "10", "--verify", "8"]
        table.append((mode, model, prop, args, result, "quint run 2000 x 10, Apalache 8 steps"))
    for mutant in ['AckBeforeBlobSync', 'LocalIncarnationAppend', 'ImportsPartialExtension']:
        args = ["refute", spec, mutant, invariant, "--verify", "8"]
        table.append(("refute", mutant, invariant, args, "refuted", "Apalache 8 steps"))
    trace = model + "Trace"
    args = ["trace", spec, str(HERE / "replica.itf.json"), "--module", trace]
    table.append(("trace", trace, "replica.itf.json", args, "replayed", "quint test"))
    # Multi-part transfer: an extension installs after a restart swept its
    # parts within 12 steps; every mutant breaks its invariant within 12.
    parts = "ReplicaParts"
    bound = "quint run 20000 x 20, Apalache 12 steps"
    for mode, prop, result in [("check", "Safe", "holds"),
                               ("witness", "witnessResumedAfterRestart", "reached"),
                               ("witness", "witnessDuplicate", "reached")]:
        args = [mode, spec, parts, prop, "--samples", "20000", "--steps", "20", "--verify", "12"]
        table.append((mode, parts, prop, args, result, bound))
    for mutant, prop in [("EarlyPartAck", "AckedWithinDurable"),
                         ("NoRewindOnResume", "ResumeAligned"),
                         ("StagesPastGap", "InstallsWhole")]:
        args = ["refute", spec, mutant, prop, "--verify", "12"]
        table.append(("refute", mutant, prop, args, "refuted", "Apalache 12 steps"))
    args = ["trace", spec, str(HERE / "replica_parts.itf.json"), "--module", "ReplicaPartsTrace"]
    table.append(("trace", "ReplicaPartsTrace", "replica_parts.itf.json", args, "replayed",
                  "quint test"))
    return table


def rows() -> list[Row]:
    simulated = f"quint run {SAMPLES} samples x {STEPS} steps"
    table: list[Row] = []
    cluster = str(HERE / "ClusterFailover.qnt")
    for mode, module, prop, bound in [
        ("check", "Agreement", "Safe", "5"),
        ("witness", "Agreement", "witnessStalePreVoteBlocked", "3"),
        ("witness", "Agreement", "witnessActiveLeaderProtected", "3"),
        ("witness", "Agreement", "witnessBackupCannotVote", "4"),
        ("witness", "Agreement", "witnessRollbackCannotVote", "3"),
        ("witness", "Agreement", "witnessSameLengthRollbackBlocked", "5"),
        ("witness", "Agreement", "witnessTermRetry", "5"),
        ("refute", "PositionOnlyWitness", "CustodySafe", "5"),
        ("refute", "HideProbeTerm", "ReplySafe", "2"),
        ("refute", "HideAppendTerm", "ReplySafe", "3"),
        ("refute", "BumpTermOnPreVote", "ProbeSafe", "2"),
        ("refute", "StaleProbe", "ProbeSafe", "3"),
        ("refute", "IgnoreLeaderWindow", "ProbeSafe", "3"),
        ("refute", "AllowCopiedBackupVote", "CustodySafe", "3"),
        ("refute", "AllowRollback", "CustodySafe", "3"),
        ("witness", "Agreement", "witnessSupersededMinority", "3"),
        ("witness", "Agreement", "witnessLostClaim", "2"),
        ("witness", "Agreement", "witnessLateSend", "5"),
        ("witness", "Agreement", "witnessDelayedAppend", "4"),
        ("refute", "VoteBeforePersist", "OneLeaderPerTerm", "2"),
        ("refute", "RepeatedVoter", "OneLeaderPerTerm", "2"),
        ("refute", "OldCommit", "CommittedPrefixNeverChanges", "5"),
        ("refute", "SnapshotVote", "SuccessSurvivesElection", "4"),
        ("refute", "ScanPublishes", "CommittedPrefixNeverChanges", "3"),
        ("refute", "NoFence", "NoSecondAcceptance", "5"),
    ]:
        args = [mode, cluster, module, prop, "--verify", bound]
        checker = f"Apalache {bound} steps"
        if mode == "check":
            args.extend(["--samples", SAMPLES, "--steps", STEPS])
            checker = f"{simulated}; {checker}"
        elif mode == "witness":
            args.extend(["--samples", "0"])
        verdict = {"check": "holds", "witness": "reached", "refute": "refuted"}[mode]
        table.append((mode, module, prop, args, verdict, checker))
    for module, invariant, holds, steps in RUNS:
        if holds:
            args = ["check", str(MODELS), module, invariant, "--samples", SAMPLES, "--steps", STEPS,
                    "--verify", steps]
            # Check every invariant after combining the enabled transitions
            # at each depth, avoiding repeated queries per transition.
            if module in ("Recovers", "Checkpoints"):
                args.append("--invariants-after")
            table.append(("check", module, invariant, args, "holds", f"{simulated}; Apalache {steps} steps"))
        else:
            args = ["refute", str(MODELS), module, invariant, "--verify", steps]
            table.append(("refute", module, invariant, args, "refuted", f"Apalache {steps} steps"))
    for module, scenario, steps in WITNESSES:
        depth = "24" if module in ("Recovers", "SpillsColumns") else STEPS
        # A reopen after a finished create is about 1 run in 1000, and the
        # split sweep in SpillsColumns reaches witnessNamedDuringSweep in about
        # 1 run in 700 at depth 24; 50000 runs keep the simulator from missing
        # either by chance (5000 x 14 missed all three SpillsColumns witnesses).
        samples = "50000" if scenario == "witnessReopen" or module == "SpillsColumns" else SAMPLES
        args = ["witness", str(MODELS), module, scenario, "--samples", samples, "--steps", depth,
                "--verify", steps]
        table.append(("witness", module, scenario, args, "reached", f"quint run {samples} samples x {depth} steps; Apalache {steps} steps"))
    # The three specific interruptions require twenty steps even without
    # stuttering. Use the solver directly for these deep witnesses.
    for scenario in ("witnessThreeCuts", "witnessProgress"):
        args = ["witness", str(MODELS), "Retries", scenario, "--samples", "0", "--verify", "20"]
        table.append(("witness", "Retries", scenario, args, "reached", "Apalache 20 steps"))
    for spec, module, trace in TRACES:
        args = ["trace", str(spec), str(trace), "--module", module]
        table.append(("trace", module, f"matches on {trace.name}", args, "replayed",
                      "quint test (TypeScript), 1 sample"))
    return table + replica_rows()


def model_of(row: Row) -> str:
    """The row's model file, or for StoreModels.qnt the as-built module it checks or mutates."""
    spec = pathlib.Path(row[3][1])
    if spec != MODELS:
        return spec.name
    built = ""
    for module, _, holds, _ in RUNS:
        built = module if holds else built
        if module == row[1]:
            return built
    return row[1]


def partition(table: list[Row]) -> dict[str, list[Row]]:
    """Check the exact calls CI will dispatch, including their arguments and bounds."""
    if tuple(PART_MODELS) != PARTS:
        raise ValueError("PART_MODELS must name each store PARTS entry once, in order")
    parts = {part: [row for row in table if model_of(row) in models]
             for part, models in PART_MODELS.items()}
    full = Counter(tuple(row[3]) for row in table)
    assigned = Counter(tuple(row[3]) for rows in parts.values() for row in rows)
    for call in full | assigned:
        if full[call] != 1 or assigned[call] != 1:
            raise ValueError(f"{' '.join(call)}: expected exactly one occurrence per full run "
                             f"and across parts, found {full[call]} in full table and {assigned[call]} across parts")
    for part, selected in parts.items():
        if not selected:
            raise ValueError(f"empty store part: {part}")
    return parts


def rejects_early_publication() -> bool:
    trace = json.loads((HERE / "cluster.itf.json").read_text(encoding="utf-8"))
    next(s for s in trace["states"] if s["op"] == "electB")["committed"] = 1
    with tempfile.TemporaryDirectory() as tmp:
        path = pathlib.Path(tmp) / "premature.itf.json"
        path.write_text(json.dumps(trace), encoding="utf-8")
        args = ["trace", str(HERE / "ClusterFailover.qnt"), str(path), "--module", "ClusterTrace"]
        outcome = next(run_batch.outcomes([args], 1))
    rejected = outcome.returncode == 1 and "QNT508" in outcome.output
    verdict = "rejected" if rejected else "FAILED"
    print(f"| trace | ClusterTrace | premature publication | {verdict} | quint test, 1 sample |")
    return rejected


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("--jobs", type=int, default=run_batch.default_jobs())
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument("--replica", action="store_true")
    selection.add_argument("--part", choices=PARTS, help="run only this part of the table")
    options = parser.parse_args(argv[1:])
    jobs = options.jobs
    table = rows()
    try:
        parts = partition(table)
    except ValueError as error:
        parser.error(str(error))
    if options.part:
        table = parts[options.part]
    elif options.replica:
        table = replica_rows()
    table = run_batch.ci_shard(table, lambda row: row[3])
    print("| Mode | Module | Property | Result | Checker (samples, steps) |\n|---|---|---|---|---|")
    outcomes = run_batch.outcomes([row[3] for row in table], max(1, jobs))
    passed = [report(row, outcome) for row, outcome in zip(table, outcomes)]
    # The rejection replays the cluster trace, so it runs with the quorum part.
    if any(row[1] == "ClusterTrace" for row in table):
        passed.append(rejects_early_publication())
    return 0 if all(passed) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv))
