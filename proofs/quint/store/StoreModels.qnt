// The store models as built, and one mutant per rule they depend on. Each
// mutant must violate its named invariant within a few steps.
//
// Assumptions & Code-Path Map
//
// System guarantee: DirectoryOpen.qnt (Safe, OpensDirectory) and
// the conjunction of DoubleCrashRecovery.qnt (`Safe`),
// UnifiedCheckpoint.qnt (`Safe`), BlobStagingGc.qnt (`Safe`),
// ContinuousArchive.qnt (`Safe`) and
// WitnessedAudit.qnt (`WitnessedExtendsExpected`) for the production modules
// `Recovers`, `Checkpoints`, `Collects`, `Archives` and `Examines`.
// Assumptions: each mutant below negates one assumption the models list in
// their own headers, each tied there to the Rust symbol enforcing it:
//   Directory mutants                 -> DirectoryOpen.qnt header
//   ReusesTheEpoch, ReservesInMemory   -> crates/worth-store/src/recovery/mod.rs
//   `reserve` (A2) RecordsAnUnsyncedCut               ->
//   crates/worth-store/src/recovery/mod.rs `reserve` (A1) MintsBeforeSync
//   -> crates/worth-store/src/wal/group_commit.rs durable rounds
//                                      DeletesBeforePublishing,
//                                      PublishesBeforeTheIndex, PublishesUnsealed
//                                      -> crates/worth-store/src/checkpoint.rs
//                                      `Store::checkpoint`
//   RetiresPastTheCutoff               -> crates/worth-store/src/wal/segments.rs
//   `retirable` AbortDeletesChunks                 ->
//   crates/worth-store/src/blob/store.rs `abort_staged` IgnoresLeases,
//   CollectsYoungBlobs  -> crates/worth-store/src/blob/gc.rs
//   `reclaim_within_budget` RetireBeforeAck                    ->
//   crates/worth-store/src/checkpoint.rs `Store::check_checkpoint` SkipOneFrame
//   -> crates/worth-home/src/open.rs `replay_prefix` FinalRootOnlyRetention
//   -> crates/worth-home/src/blob_gc.rs `Reachability::suffix` TrustsPackage
//   -> crates/worth-devtools/src/audit.rs `TrustedAuditPolicy::endorsements`
//   AdvanceCutOnBegin, WrongWireEndOnScan, TruncateBelowDurableFloor,
//   SplitLsnAcrossSegments, ArchivePartialChunks -> chunked records, as the
//   DoubleCrashRecovery.qnt, UnifiedCheckpoint.qnt (A5) and
//   ContinuousArchive.qnt headers map them
// Reachability: check_models.py witnesses `witnessDoubleCrashReplay`,
// `witnessPublishedAndRetired`, `witnessLeaseSurvivesSweep` and
// `witnessPartialDoubleCrash` and `witnessTornChunk` on the production modules. It also witnesses
// `witnessRolloverPending` and replays audit.itf.json in WitnessedAuditTrace.
// Modeled and unmodeled Rust paths: as listed in each model's header.
//
// Rust witnesses:
//   crates/worth-devtools/tests/suite/audit.rs::audit_retry_and_rollover
module Recovers {
  import DoubleCrashRecovery(RESERVE = "durable", SETTLE_FIRST = true, DEFECT = "none").*
    from "./DoubleCrashRecovery"
}

module ReusesTheEpoch {
  import DoubleCrashRecovery(RESERVE = "none", SETTLE_FIRST = true, DEFECT = "none").*
    from "./DoubleCrashRecovery"
}

module ReservesInMemory {
  import DoubleCrashRecovery(RESERVE = "volatile", SETTLE_FIRST = true, DEFECT = "none").*
    from "./DoubleCrashRecovery"
}

module RecordsAnUnsyncedCut {
  import DoubleCrashRecovery(RESERVE = "durable", SETTLE_FIRST = false, DEFECT = "none").*
    from "./DoubleCrashRecovery"
}

module MintsBeforeSync {
  import DoubleCrashRecovery(RESERVE = "durable", SETTLE_FIRST = true, DEFECT = "unsynced").*
    from "./DoubleCrashRecovery"
}

module AnswersOnSync {
  import DoubleCrashRecovery(RESERVE = "durable", SETTLE_FIRST = true, DEFECT = "uncovered").*
    from "./DoubleCrashRecovery"
}

module ResetsCoverage {
  import DoubleCrashRecovery(RESERVE = "durable", SETTLE_FIRST = true, DEFECT = "reset").*
    from "./DoubleCrashRecovery"
}

module RepairsBeforeChecking {
  import DoubleCrashRecovery(RESERVE = "durable", SETTLE_FIRST = true, DEFECT = "repair").*
    from "./DoubleCrashRecovery"
}

module IssuesBeforeReservation {
  import DoubleCrashRecovery(RESERVE = "durable", SETTLE_FIRST = true, DEFECT = "early").*
    from "./DoubleCrashRecovery"
}

module SkipsTailRepair {
  import DoubleCrashRecovery(RESERVE = "durable", SETTLE_FIRST = true, DEFECT = "skip").*
    from "./DoubleCrashRecovery"
}

module AdvanceCutOnBegin {
  import DoubleCrashRecovery(RESERVE = "durable", SETTLE_FIRST = true, DEFECT = "begin").*
    from "./DoubleCrashRecovery"
}

module WrongWireEndOnScan {
  import DoubleCrashRecovery(RESERVE = "durable", SETTLE_FIRST = true, DEFECT = "wireend").*
    from "./DoubleCrashRecovery"
}

module TruncateBelowDurableFloor {
  import DoubleCrashRecovery(RESERVE = "durable", SETTLE_FIRST = true, DEFECT = "floor").*
    from "./DoubleCrashRecovery"
}

module Checkpoints {
  import UnifiedCheckpoint(ORDER = ["seal", "index", "publish", "delete"], RETIRE_SLACK = 0,
    SPLIT_CHUNKS = false).*
    from "./UnifiedCheckpoint"
}

module DeletesBeforePublishing {
  import UnifiedCheckpoint(ORDER = ["seal", "index", "delete", "publish"], RETIRE_SLACK = 0,
    SPLIT_CHUNKS = false).*
    from "./UnifiedCheckpoint"
}

module PublishesBeforeTheIndex {
  import UnifiedCheckpoint(ORDER = ["seal", "publish", "index", "delete"], RETIRE_SLACK = 0,
    SPLIT_CHUNKS = false).*
    from "./UnifiedCheckpoint"
}

module RetiresPastTheCutoff {
  import UnifiedCheckpoint(ORDER = ["seal", "index", "publish", "delete"], RETIRE_SLACK = 1,
    SPLIT_CHUNKS = false).*
    from "./UnifiedCheckpoint"
}

module PublishesUnsealed {
  import UnifiedCheckpoint(ORDER = ["index", "publish", "delete"], RETIRE_SLACK = 0,
    SPLIT_CHUNKS = false).*
    from "./UnifiedCheckpoint"
}

module SplitLsnAcrossSegments {
  import UnifiedCheckpoint(ORDER = ["seal", "index", "publish", "delete"], RETIRE_SLACK = 0,
    SPLIT_CHUNKS = true).*
    from "./UnifiedCheckpoint"
}

module BacksUp {
  import CheckpointBackup(HOLD = true, SYNC_FIRST = true, REQUIRE_VISIBLE = true).* from "./CheckpointBackup"
}

module DropsBackupPin {
  import CheckpointBackup(HOLD = false, SYNC_FIRST = true, REQUIRE_VISIBLE = true).* from "./CheckpointBackup"
}

module PublishesBackupEarly {
  import CheckpointBackup(HOLD = true, SYNC_FIRST = false, REQUIRE_VISIBLE = true).* from "./CheckpointBackup"
}

module ConfirmsMissingBackup {
  import CheckpointBackup(HOLD = true, SYNC_FIRST = true, REQUIRE_VISIBLE = false).* from "./CheckpointBackup"
}

module Collects {
  import BlobStagingGc(HONOUR_PINS = true, ABORT_DELETES_CHUNKS = false, HONOUR_LEASES = true, SPARE_YOUNG = true).*
    from "./BlobStagingGc"
}

module AbortDeletesChunks {
  import BlobStagingGc(HONOUR_PINS = true, ABORT_DELETES_CHUNKS = true, HONOUR_LEASES = true, SPARE_YOUNG = true).*
    from "./BlobStagingGc"
}

module IgnoresLeases {
  import BlobStagingGc(HONOUR_PINS = true, ABORT_DELETES_CHUNKS = false, HONOUR_LEASES = false, SPARE_YOUNG = true).*
    from "./BlobStagingGc"
}

module CollectsYoungBlobs {
  import BlobStagingGc(HONOUR_PINS = true, ABORT_DELETES_CHUNKS = false, HONOUR_LEASES = true, SPARE_YOUNG = false).*
    from "./BlobStagingGc"
}

module IgnoresReaders {
  import BlobStagingGc(HONOUR_PINS = false, ABORT_DELETES_CHUNKS = false, HONOUR_LEASES = true, SPARE_YOUNG = true).*
    from "./BlobStagingGc"
}

module SpillsColumns {
  import ColumnSpill(FLUSH_BEFORE_LOG = true, TRACE_ROWS = true, TRACE_SETTLED = true,
    HOLD_UNTIL_PUBLISHED = true, SPARE_PINNED_SINCE = true).* from "./BlobStagingGc"
}

module FlushWalBeforeSpillBlob {
  import ColumnSpill(FLUSH_BEFORE_LOG = false, TRACE_ROWS = true, TRACE_SETTLED = true,
    HOLD_UNTIL_PUBLISHED = true, SPARE_PINNED_SINCE = true).* from "./BlobStagingGc"
}

module DropSpillFromLiveTrace {
  import ColumnSpill(FLUSH_BEFORE_LOG = true, TRACE_ROWS = false, TRACE_SETTLED = true,
    HOLD_UNTIL_PUBLISHED = true, SPARE_PINNED_SINCE = true).* from "./BlobStagingGc"
}

module DropDerivedSettledRoot {
  import ColumnSpill(FLUSH_BEFORE_LOG = true, TRACE_ROWS = true, TRACE_SETTLED = false,
    HOLD_UNTIL_PUBLISHED = true, SPARE_PINNED_SINCE = true).* from "./BlobStagingGc"
}

module ReleaseSpillPinBeforePublish {
  import ColumnSpill(FLUSH_BEFORE_LOG = true, TRACE_ROWS = true, TRACE_SETTLED = true,
    HOLD_UNTIL_PUBLISHED = false, SPARE_PINNED_SINCE = true).* from "./BlobStagingGc"
}

module ForgetReleasedPins {
  import ColumnSpill(FLUSH_BEFORE_LOG = true, TRACE_ROWS = true, TRACE_SETTLED = true,
    HOLD_UNTIL_PUBLISHED = true, SPARE_PINNED_SINCE = false).* from "./BlobStagingGc"
}

module OpensDirectory {
  import DirectoryOpen(defect = "none").* from "./DirectoryOpen"
}
module IgnoresWriter {
  import DirectoryOpen(defect = "writer").* from "./DirectoryOpen"
}
module Recreates {
  import DirectoryOpen(defect = "recreate").* from "./DirectoryOpen"
}
module OpensEmpty {
  import DirectoryOpen(defect = "empty").* from "./DirectoryOpen"
}
module IgnoresHome {
  import DirectoryOpen(defect = "foreign").* from "./DirectoryOpen"
}
module WritesOnRefusal {
  import DirectoryOpen(defect = "early").* from "./DirectoryOpen"
}
module StealsLock {
  import DirectoryOpen(defect = "steal").* from "./DirectoryOpen"
}
module ReservesEagerly {
  import DirectoryOpen(defect = "eager").* from "./DirectoryOpen"
}
module DefersRepair {
  import DirectoryOpen(defect = "lazy").* from "./DirectoryOpen"
}

module Retries {
  import RecursiveRecovery(defect = "none").* from "./RecursiveRecovery"
}
module ReusesReservation {
  import RecursiveRecovery(defect = "reuse").* from "./RecursiveRecovery"
}
module DropsNamespace {
  import RecursiveRecovery(defect = "drop").* from "./RecursiveRecovery"
}
module DeletesBeforeAdmission {
  import RecursiveRecovery(defect = "delete").* from "./RecursiveRecovery"
}
module StallsAfterFailure {
  import RecursiveRecovery(defect = "stall").* from "./RecursiveRecovery"
}

module Archives {
  import ContinuousArchive(defect = "none").* from "./ContinuousArchive"
}

module RetireBeforeAck {
  import ContinuousArchive(defect = "early").* from "./ContinuousArchive"
}

module SkipOneFrame {
  import ContinuousArchive(defect = "skip").* from "./ContinuousArchive"
}

module FinalRootOnlyRetention {
  import ContinuousArchive(defect = "final").* from "./ContinuousArchive"
}

module ArchivePartialChunks {
  import ContinuousArchive(defect = "partial").* from "./ContinuousArchive"
}

module Examines {
  import WitnessedAudit(trustsPackage = false).* from "./WitnessedAudit"
}
module TrustsPackage {
  import WitnessedAudit(trustsPackage = true).* from "./WitnessedAudit"
}
