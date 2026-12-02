// -*- mode: Bluespec; -*-
/**
 * Negative mutants for LazyColdReopen (Issue #692).
 * Each module disables exactly one safety rule and must violate its target invariant.
 */

// Mutant 1: Skips WAL tail replay on open_directory.
// Loses `DirtyHotNeverEvicted` and `LazyMatchesEagerOnRead`.
module SkipsWalReplay {
  import LazyColdReopen(
    VERIFY_ROOT_INTEGRITY = true,
    REPLAY_WAL_TAIL = false,
    REJECT_CORRUPT_WAL_MIDDLE = true,
    TRUNCATE_TORN_TERMINAL = true,
    RECOVER_TORN_TERMINAL = true,
    HONOR_TOMBSTONES = true,
    PROTECT_DIRTY_HOT = true,
    ENFORCE_RESIDENT_CAP = true,
    VERIFY_COLD_PAGE = true,
    LAZY_OPEN_NO_HYDRATE = true,
    PROTECT_PINNED_ROOTS = true
  ).* from "./LazyColdReopen"
}

// Mutant 2: Skips checkpoint root / manifest integrity verification on open_directory.
// Loses `FailClosedOnCorruption`.
module SkipsRootIntegrityCheck {
  import LazyColdReopen(
    VERIFY_ROOT_INTEGRITY = false,
    REPLAY_WAL_TAIL = true,
    REJECT_CORRUPT_WAL_MIDDLE = true,
    TRUNCATE_TORN_TERMINAL = true,
    RECOVER_TORN_TERMINAL = true,
    HONOR_TOMBSTONES = true,
    PROTECT_DIRTY_HOT = true,
    ENFORCE_RESIDENT_CAP = true,
    VERIFY_COLD_PAGE = true,
    LAZY_OPEN_NO_HYDRATE = true,
    PROTECT_PINNED_ROOTS = true
  ).* from "./LazyColdReopen"
}

// Mutant 3: Accepts CorruptWalMiddle instead of failing closed.
// Loses `FailClosedOnCorruption`.
module AcceptsCorruptWalMiddle {
  import LazyColdReopen(
    VERIFY_ROOT_INTEGRITY = true,
    REPLAY_WAL_TAIL = true,
    REJECT_CORRUPT_WAL_MIDDLE = false,
    TRUNCATE_TORN_TERMINAL = true,
    RECOVER_TORN_TERMINAL = true,
    HONOR_TOMBSTONES = true,
    PROTECT_DIRTY_HOT = true,
    ENFORCE_RESIDENT_CAP = true,
    VERIFY_COLD_PAGE = true,
    LAZY_OPEN_NO_HYDRATE = true,
    PROTECT_PINNED_ROOTS = true
  ).* from "./LazyColdReopen"
}

// Mutant 4: Replays a torn terminal WAL frame instead of truncating it.
// Loses `FailClosedOnCorruption` and `LazyMatchesEagerOnRead`.
module AppliesTornTerminalFrame {
  import LazyColdReopen(
    VERIFY_ROOT_INTEGRITY = true,
    REPLAY_WAL_TAIL = true,
    REJECT_CORRUPT_WAL_MIDDLE = true,
    TRUNCATE_TORN_TERMINAL = false,
    RECOVER_TORN_TERMINAL = true,
    HONOR_TOMBSTONES = true,
    PROTECT_DIRTY_HOT = true,
    ENFORCE_RESIDENT_CAP = true,
    VERIFY_COLD_PAGE = true,
    LAZY_OPEN_NO_HYDRATE = true,
    PROTECT_PINNED_ROOTS = true
  ).* from "./LazyColdReopen"
}

// Mutant 5: Refuses to open on a torn terminal WAL frame instead of truncating to valid prefix.
// Loses `TornTerminalTailRecovers`.
module RefusesTornTerminalTail {
  import LazyColdReopen(
    VERIFY_ROOT_INTEGRITY = true,
    REPLAY_WAL_TAIL = true,
    REJECT_CORRUPT_WAL_MIDDLE = true,
    TRUNCATE_TORN_TERMINAL = true,
    RECOVER_TORN_TERMINAL = false,
    HONOR_TOMBSTONES = true,
    PROTECT_DIRTY_HOT = true,
    ENFORCE_RESIDENT_CAP = true,
    VERIFY_COLD_PAGE = true,
    LAZY_OPEN_NO_HYDRATE = true,
    PROTECT_PINNED_ROOTS = true
  ).* from "./LazyColdReopen"
}

// Mutant 6: Drops tombstone in hotOverlay and falls through to cold storage, resurrecting deleted row.
// Loses `LazyMatchesEagerOnRead`.
module DropsTombstoneResurrectsRow {
  import LazyColdReopen(
    VERIFY_ROOT_INTEGRITY = true,
    REPLAY_WAL_TAIL = true,
    REJECT_CORRUPT_WAL_MIDDLE = true,
    TRUNCATE_TORN_TERMINAL = true,
    RECOVER_TORN_TERMINAL = true,
    HONOR_TOMBSTONES = false,
    PROTECT_DIRTY_HOT = true,
    ENFORCE_RESIDENT_CAP = true,
    VERIFY_COLD_PAGE = true,
    LAZY_OPEN_NO_HYDRATE = true,
    PROTECT_PINNED_ROOTS = true
  ).* from "./LazyColdReopen"
}

// Mutant 7: Allows eviction of uncheckpointed dirty hot overlay entries.
// Loses `DirtyHotNeverEvicted` and `LazyMatchesEagerOnRead`.
module EvictsDirtyPages {
  import LazyColdReopen(
    VERIFY_ROOT_INTEGRITY = true,
    REPLAY_WAL_TAIL = true,
    REJECT_CORRUPT_WAL_MIDDLE = true,
    TRUNCATE_TORN_TERMINAL = true,
    RECOVER_TORN_TERMINAL = true,
    HONOR_TOMBSTONES = true,
    PROTECT_DIRTY_HOT = false,
    ENFORCE_RESIDENT_CAP = true,
    VERIFY_COLD_PAGE = true,
    LAZY_OPEN_NO_HYDRATE = true,
    PROTECT_PINNED_ROOTS = true
  ).* from "./LazyColdReopen"
}

// Mutant 8: Admits faulted cold pages without bounded LRU eviction.
// Loses `ResidentWithinBudget`.
module UnboundedResidentCache {
  import LazyColdReopen(
    VERIFY_ROOT_INTEGRITY = true,
    REPLAY_WAL_TAIL = true,
    REJECT_CORRUPT_WAL_MIDDLE = true,
    TRUNCATE_TORN_TERMINAL = true,
    RECOVER_TORN_TERMINAL = true,
    HONOR_TOMBSTONES = true,
    PROTECT_DIRTY_HOT = true,
    ENFORCE_RESIDENT_CAP = false,
    VERIFY_COLD_PAGE = true,
    LAZY_OPEN_NO_HYDRATE = true,
    PROTECT_PINNED_ROOTS = true
  ).* from "./LazyColdReopen"
}

// Mutant 9: Serves corrupted cold page bytes without integrity verification.
// Loses `FailClosedOnCorruption` and `LazyMatchesEagerOnRead`.
module ServesCorruptColdPage {
  import LazyColdReopen(
    VERIFY_ROOT_INTEGRITY = true,
    REPLAY_WAL_TAIL = true,
    REJECT_CORRUPT_WAL_MIDDLE = true,
    TRUNCATE_TORN_TERMINAL = true,
    RECOVER_TORN_TERMINAL = true,
    HONOR_TOMBSTONES = true,
    PROTECT_DIRTY_HOT = true,
    ENFORCE_RESIDENT_CAP = true,
    VERIFY_COLD_PAGE = false,
    LAZY_OPEN_NO_HYDRATE = true,
    PROTECT_PINNED_ROOTS = true
  ).* from "./LazyColdReopen"
}

// Mutant 10: Eagerly hydrates all cold pages on open_directory (pre-#692 bug).
// Loses `OpenDoesNotHydrateColdPages` and `ResidentWithinBudget`.
module EagerHydratesOnOpen {
  import LazyColdReopen(
    VERIFY_ROOT_INTEGRITY = true,
    REPLAY_WAL_TAIL = true,
    REJECT_CORRUPT_WAL_MIDDLE = true,
    TRUNCATE_TORN_TERMINAL = true,
    RECOVER_TORN_TERMINAL = true,
    HONOR_TOMBSTONES = true,
    PROTECT_DIRTY_HOT = true,
    ENFORCE_RESIDENT_CAP = true,
    VERIFY_COLD_PAGE = true,
    LAZY_OPEN_NO_HYDRATE = false,
    PROTECT_PINNED_ROOTS = true
  ).* from "./LazyColdReopen"
}

// Mutant 11: Store GC reclaims a root epoch still pinned by the open runtime or active reader.
// Loses `BoundRootNeverReclaimed`.
module ReclaimsBoundRoot {
  import LazyColdReopen(
    VERIFY_ROOT_INTEGRITY = true,
    REPLAY_WAL_TAIL = true,
    REJECT_CORRUPT_WAL_MIDDLE = true,
    TRUNCATE_TORN_TERMINAL = true,
    RECOVER_TORN_TERMINAL = true,
    HONOR_TOMBSTONES = true,
    PROTECT_DIRTY_HOT = true,
    ENFORCE_RESIDENT_CAP = true,
    VERIFY_COLD_PAGE = true,
    LAZY_OPEN_NO_HYDRATE = true,
    PROTECT_PINNED_ROOTS = false
  ).* from "./LazyColdReopen"
}
