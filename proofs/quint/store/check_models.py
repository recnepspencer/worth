#!/usr/bin/env python3
"""Check the store Quint models, witness their scenarios, refute every mutant
and replay every recorded trace.

Usage: python3 proofs/quint/store/check_models.py [--jobs N]

Each model as built is simulated (`quint run`) and then verified by Apalache
up to its step bound; each mutant must be refuted (Apalache finds the
invariant violated) within the same bound. The bound covers every
counterexample the mutants need (a second creation takes 11 steps, a reused epoch takes 9;
the blob mutants take at most 6). Except for the solver-only recursive and quorum witnesses, each scenario must be
reached on the unmutated model by simulation and by Apalache within the same
bound, so no invariant holds vacuously. The three-voter check explores five
macro-steps and four terms. Replay cluster.itf.json from worth-store
(tests/suite/voter_recovery/conformance.rs) through ClusterTrace and require
an early publication in the same trace to fail. Check the voter recovery
projection through eight steps, replay voter_cleanup.itf.json from
tests/suite/voter_recovery/restart.rs, and reject rollback after WAL loss.
Check atomic voter setup and archive rejoin across a vote. Replay
voter_setup.itf.json and survivor.itf.json from voting_home/outages.rs
and archive_rejoin.itf.json from voting_home/retention.rs. Reject an
accepted policy mismatch, missing snapshot or premature archive advance.
Also replay the ITF traces
`directory.itf.json` from worth-query-host (tests/suite/directory_open/trace.rs)
through `DirectoryOpenTrace`, and the worth-store traces: `recovery.itf.json`
(tests/suite/formal_vectors.rs) through `DoubleCrashRecoveryTrace`, and
`checkpoint.itf.json` and `blob_gc.itf.json` (tests/suite/quint_traces.rs)
through `UnifiedCheckpointTrace` and `BlobStagingGcTrace`, and `backup.itf.json`
(tests/suite/backup.rs) through `CheckpointBackupTrace`. Replay `archive.itf.json`
from worth-relational (tests/suite/blob_retention/archive.rs) through
`ContinuousArchiveTrace`. WitnessedAudit checks the independently expected
terminal and pending rollover. Replay `audit.itf.json` from worth-devtools
(tests/suite/audit.rs) through `WitnessedAuditTrace`. Rows run
concurrently through `tools/quint/run_batch.py` (`--jobs N`, default
min(4, CPU count)), each `run_quint.py` call in its own scratch directory with
its own Apalache server, and print in the fixed order below. Needs quint on
PATH (or QUINT) and a JRE.
"""

from __future__ import annotations

import argparse
import json
import tempfile
import pathlib
import sys

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "tools/quint"))
import run_batch  # noqa: E402  (the shared Quint scheduler, beside run_quint.py)

MODELS = HERE / "StoreModels.qnt"
DIRECTORY = "11"  # two five-phase creates separated by a close
RECOVERY, CHECKPOINT, BLOBS = "13", "10", "6"  # repeated recovery needs 13 steps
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
    ("Checkpoints", "Recoverable", True, CHECKPOINT),
    ("DeletesBeforePublishing", "Recoverable", False, CHECKPOINT),
    ("PublishesBeforeTheIndex", "Recoverable", False, CHECKPOINT),
    ("RetiresPastTheCutoff", "Recoverable", False, CHECKPOINT),
    ("PublishesUnsealed", "Recoverable", False, CHECKPOINT),
    ("Collects", "Safe", True, BLOBS),
    ("AbortDeletesChunks", "StagedChunksPresent", False, BLOBS),
    ("IgnoresReaders", "ReadersResolve", False, BLOBS),
    ("IgnoresLeases", "StagedChunksPresent", False, BLOBS),
    ("CollectsYoungBlobs", "ReferencesResolve", False, BLOBS),
    ("Examines", "WitnessedExtendsExpected", True, "7"),
    ("TrustsPackage", "WitnessedExtendsExpected", False, "2"),
    ("Archives", "Safe", True, "8"),
    ("RetireBeforeAck", "PromisedPrefixSurvives", False, "3"),
    ("SkipOneFrame", "AppliedEqualsSelected", False, "4"),
    ("FinalRootOnlyRetention", "PromisedPrefixSurvives", False, "3"),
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
    ("OpensDirectory", "witnessInterrupted", DIRECTORY),
    ("OpensDirectory", "witnessUpper", DIRECTORY),
    ("Recovers", "witnessDoubleCrashReplay", RECOVERY),
    ("Recovers", "witnessDamageRefusal", RECOVERY),
    ("Recovers", "witnessRepeatedRecovery", RECOVERY),
    ("Checkpoints", "witnessPublishedAndRetired", CHECKPOINT),
    ("Collects", "witnessReaderAlone", BLOBS),
    ("Collects", "witnessLeaseSurvivesSweep", BLOBS),
    ("BacksUp", "witnessRetiredMidCopy", CHECKPOINT),
    ("Examines", "witnessRolloverPending", "5"),
    ("Archives", "witnessPartialDoubleCrash", "8"),
    ("BacksUp", "witnessLostCompletion", CHECKPOINT),
]

# (model file, trace module, recorded trace)
TRACES: list[tuple[pathlib.Path, str, pathlib.Path]] = [
    (HERE / "ClusterFailover.qnt", "ClusterTrace", HERE / "cluster.itf.json"),
    (HERE / "ClusterFailover.qnt", "ContinuityTrace", HERE / "member_continuity.itf.json"),
    (HERE / "ClusterFailover.qnt", "SetupTrace", HERE / "voter_setup.itf.json"),
    (HERE / "ClusterFailover.qnt", "RejoinTrace", HERE / "survivor.itf.json"),
    (HERE / "ClusterFailover.qnt", "RejoinTrace", HERE / "archive_rejoin.itf.json"),
    (HERE / "ClusterFailover.qnt", "VoterRecoveryTrace", HERE / "voter_cleanup.itf.json"),
    (HERE / "RecursiveRecovery.qnt", "RecursiveRecoveryTrace", HERE / "recursive.itf.json"),
    (HERE / "DirectoryOpen.qnt", "DirectoryOpenTrace", HERE / "directory.itf.json"),
    (HERE / "DoubleCrashRecoveryTrace.qnt", "DoubleCrashRecoveryTrace", HERE / "recovery.itf.json"),
    (HERE / "UnifiedCheckpoint.qnt", "UnifiedCheckpointTrace", HERE / "checkpoint.itf.json"),
    (HERE / "BlobStagingGc.qnt", "BlobStagingGcTrace", HERE / "blob_gc.itf.json"),
    (HERE / "WitnessedAudit.qnt", "WitnessedAuditTrace", HERE / "audit.itf.json"),
    (HERE / "ContinuousArchive.qnt", "ContinuousArchiveTrace", HERE / "archive.itf.json"),
    (HERE / "CheckpointBackup.qnt", "CheckpointBackupTrace", HERE / "backup.itf.json"),
]


# (mode, module, property, run_quint.py arguments, verdict when passed, checker)
Row = tuple[str, str, str, list[str], str, str]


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
    for mode, prop, result in [("check", invariant, "holds"), ("witness", "witnessRecovery", "reached")]:
        args = [mode, spec, model, prop, "--samples", "2000", "--steps", "10", "--verify", "8"]
        table.append((mode, model, prop, args, result, "quint run 2000 x 10, Apalache 8 steps"))
    for mutant in ['AckBeforeBlobSync', 'LocalIncarnationAppend']:
        args = ["refute", spec, mutant, invariant, "--verify", "8"]
        table.append(("refute", mutant, invariant, args, "refuted", "Apalache 8 steps"))
    trace = model + "Trace"
    args = ["trace", spec, str(HERE / "replica.itf.json"), "--module", trace]
    table.append(("trace", trace, "replica.itf.json", args, "replayed", "quint test"))
    return table


def rows() -> list[Row]:
    simulated = f"quint run {SAMPLES} samples x {STEPS} steps"
    table: list[Row] = []
    cluster = str(HERE / "ClusterFailover.qnt")
    for mode, module, prop, bound in [
        ("check", "PinnedMember", "SafeResume", "6"),
        ("witness", "PinnedMember", "witnessBlank", "4"),
        ("witness", "PinnedMember", "witnessRollback", "4"),
        ("witness", "PinnedMember", "witnessClone", "3"),
        ("refute", "RewoundMember", "SafeResume", "3"),
        ("refute", "ParallelClone", "SafeResume", "1"),
        ("refute", "ChangedDevice", "SafeResume", "2"),
        ("refute", "EarlyMatch", "SafeResume", "4"),
        ("check", "AtomicSetup", "Resumable", "3"),
        ("witness", "AtomicSetup", "witnessReopen", "2"),
        ("refute", "SplitEnrollment", "Resumable", "2"),
        ("refute", "IgnorePolicy", "Resumable", "2"),
        ("witness", "VerifiedRejoin", "witnessElection", "3"),
        ("refute", "ForgetOnVote", "SafeRejoin", "2"),
        ("refute", "IgnoreShift", "SafeRejoin", "3"),
        ("check", "VerifiedRejoin", "SafeRejoin", "5"),
        ("witness", "VerifiedRejoin", "witnessSurvive", "3"),
        ("refute", "BarePosition", "SafeRejoin", "1"),
        ("refute", "AcceptFork", "SafeRejoin", "1"),
        ("refute", "TipWithoutPoint", "SafeRejoin", "2"),
        ("refute", "LocalCoverageOnly", "SafeRejoin", "2"),
        ("check", "DurableRecovery", "Reopenable", "8"),
        ("witness", "DurableRecovery", "witnessRollback", "3"),
        ("witness", "DurableRecovery", "witnessSnapshot", "4"),
        ("witness", "DurableRecovery", "witnessTrim", "4"),
        ("witness", "DurableRecovery", "witnessClear", "7"),
        ("refute", "RemoveBeforeReserve", "Reopenable", "2"),
        ("refute", "TruncateBeforeReserve", "Reopenable", "2"),
        ("refute", "ClearBeforeRepair", "Reopenable", "4"),
        ("check", "Agreement", "Safe", "5"),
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
            table.append(("check", module, invariant, args, "holds", f"{simulated}; Apalache {steps} steps"))
        else:
            args = ["refute", str(MODELS), module, invariant, "--verify", steps]
            table.append(("refute", module, invariant, args, "refuted", f"Apalache {steps} steps"))
    for module, scenario, steps in WITNESSES:
        depth = "24" if module == "Recovers" else STEPS
        args = ["witness", str(MODELS), module, scenario, "--samples", SAMPLES, "--steps", depth,
                "--verify", steps]
        table.append(("witness", module, scenario, args, "reached", f"quint run {SAMPLES} samples x {depth} steps; Apalache {steps} steps"))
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


def rejects_tampering(name: str, module: str, index: int, field: str, value: object) -> bool:
    trace = json.loads((HERE / name).read_text(encoding="utf-8"))
    trace["states"][index][field] = value
    with tempfile.TemporaryDirectory() as tmp:
        path = pathlib.Path(tmp) / "premature.itf.json"
        path.write_text(json.dumps(trace), encoding="utf-8")
        args = ["trace", str(HERE / "ClusterFailover.qnt"), str(path), "--module", module]
        outcome = next(run_batch.outcomes([args], 1))
    rejected = outcome.returncode == 1 and "QNT508" in outcome.output
    verdict = "rejected" if rejected else "FAILED"
    print(f"| trace | {module} | changed {field} at step {index} | {verdict} | quint test, 1 sample |")
    return rejected


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("--replica", action="store_true")
    parser.add_argument("--jobs", type=int, default=run_batch.default_jobs())
    options = parser.parse_args(argv[1:])
    jobs = options.jobs
    table = replica_rows() if options.replica else rows()
    print("| Mode | Module | Property | Result | Checker (samples, steps) |\n|---|---|---|---|---|")
    outcomes = run_batch.outcomes([row[3] for row in table], max(1, jobs))
    passed = [report(row, outcome) for row, outcome in zip(table, outcomes)]
    passed.append(rejects_tampering("cluster.itf.json", "ClusterTrace", 2, "committed", 1))
    passed.append(rejects_tampering("member_continuity.itf.json", "ContinuityTrace", 5, "accepted", True))
    passed.append(rejects_tampering("voter_setup.itf.json", "SetupTrace", 2, "accepted", True))
    passed.append(rejects_tampering("survivor.itf.json", "RejoinTrace", 2, "joined", False))
    passed.append(rejects_tampering("archive_rejoin.itf.json", "RejoinTrace", 2, "advanced", True))
    passed.append(rejects_tampering("voter_cleanup.itf.json", "VoterRecoveryTrace", 3, "reserved", False))
    return 0 if all(passed) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv))
