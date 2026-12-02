// -*- mode: Bluespec; -*-
/**
 * Mutation suite for Issue #610 (`ManagedMultikeyIndex.qnt`).
 * Each mutant turns off exactly one load-bearing correctness rule; `quint run`
 * must find a counterexample violating its target invariant.
 */

// 1. Fails to retract old keys derived from canonicalizeEmit(beforeRow).
// Violates `IncrementalMatchesRebuild` and `ProbeExact`.
module SkipsOldKeyRetraction {
  import ManagedMultikeyIndex(
    RETRACT_OLD_KEYS = false,
    SOUND_BM25_UPPER_BOUND = true,
    READ_PINNED_ROOT = true,
    RESPECT_READER_LOAN_ON_DURABLE_RECLAIM = true,
    VALIDATE_INDEX_STAMP_AND_DIGEST = true,
    REPLAY_WAL_DELTA_ON_REOPEN = true
  ).* from "./ManagedMultikeyIndex"
}

// 2. Under-approximates BM25 block summary maxTf (exactMaxTf / 2).
// Violates `TopKPruningExact`.
module UnsoundBm25UpperBound {
  import ManagedMultikeyIndex(
    RETRACT_OLD_KEYS = true,
    SOUND_BM25_UPPER_BOUND = false,
    READ_PINNED_ROOT = true,
    RESPECT_READER_LOAN_ON_DURABLE_RECLAIM = true,
    VALIDATE_INDEX_STAMP_AND_DIGEST = true,
    REPLAY_WAL_DELTA_ON_REOPEN = true
  ).* from "./ManagedMultikeyIndex"
}

// 3. Serves pinned snapshot reads from liveMemRoot instead of capturedMemRoot.
// Violates `PinnedSnapshotIsolated`.
module ReadsLiveInsteadOfPinned {
  import ManagedMultikeyIndex(
    RETRACT_OLD_KEYS = true,
    SOUND_BM25_UPPER_BOUND = true,
    READ_PINNED_ROOT = false,
    RESPECT_READER_LOAN_ON_DURABLE_RECLAIM = true,
    VALIDATE_INDEX_STAMP_AND_DIGEST = true,
    REPLAY_WAL_DELTA_ON_REOPEN = true
  ).* from "./ManagedMultikeyIndex"
}

// 4. Ignores active/expiring durable pins (and activeReaderLoans) during durable reclamation.
// Violates `PinnedSnapshotIsolated`.
module IgnoresReaderLoanOnDurableReclaim {
  import ManagedMultikeyIndex(
    RETRACT_OLD_KEYS = true,
    SOUND_BM25_UPPER_BOUND = true,
    READ_PINNED_ROOT = true,
    RESPECT_READER_LOAN_ON_DURABLE_RECLAIM = false,
    VALIDATE_INDEX_STAMP_AND_DIGEST = true,
    REPLAY_WAL_DELTA_ON_REOPEN = true
  ).* from "./ManagedMultikeyIndex"
}

// 5. Accepts corrupt, wrong-version, or ahead-of-authority persisted index root on reopen.
// Violates `PersistedReopenExactAndArchLaw18`.
module AcceptsAheadOfAuthorityOrWrongVersionIndex {
  import ManagedMultikeyIndex(
    RETRACT_OLD_KEYS = true,
    SOUND_BM25_UPPER_BOUND = true,
    READ_PINNED_ROOT = true,
    RESPECT_READER_LOAN_ON_DURABLE_RECLAIM = true,
    VALIDATE_INDEX_STAMP_AND_DIGEST = false,
    REPLAY_WAL_DELTA_ON_REOPEN = true
  ).* from "./ManagedMultikeyIndex"
}

// 6. Skips unapplied WAL delta replay on cold reopen.
// Violates `PersistedReopenExactAndArchLaw18` and `IncrementalMatchesRebuild`.
module SkipsWalDeltaOnReopen {
  import ManagedMultikeyIndex(
    RETRACT_OLD_KEYS = true,
    SOUND_BM25_UPPER_BOUND = true,
    READ_PINNED_ROOT = true,
    RESPECT_READER_LOAN_ON_DURABLE_RECLAIM = true,
    VALIDATE_INDEX_STAMP_AND_DIGEST = true,
    REPLAY_WAL_DELTA_ON_REOPEN = false
  ).* from "./ManagedMultikeyIndex"
}
