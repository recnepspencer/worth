// -*- mode: Bluespec; -*-
/**
 * ITF trace replay adapter for LazyColdReopen (Issue #692).
 *
 * Compatible with `python3 tools/quint/run_quint.py trace
 * specs/quint/lazy_cold_reopen/LazyColdReopenTrace.qnt <trace.itf.json>`.
 * Each state in a trace recorded from a real Rust cold-reopen court names the
 * action taken and the observable residency / read / refusal state after the step.
 */
module LazyColdReopenTrace {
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
    PROTECT_PINNED_ROOTS = true
  ).* from "./LazyColdReopen"

  type State = {
    took: str,
    key: int,
    value: int,
    epoch: int,
    open: bool,
    residentCount: int,
    openColdFaults: int,
    rootEpoch: int,
    refused: bool,
    readRefused: bool,
    readValue: int,
  }

  action start: bool = init

  action replay(s: State): bool = any {
    all { s.took == "WriteKey", WriteKey(s.key, s.value) },
    all { s.took == "DeleteKey", DeleteKey(s.key) },
    all { s.took == "FaultColdPage", FaultColdPage(s.key) },
    all { s.took == "PinResidentPage", PinResidentPage({ epoch: s.epoch, page: s.key }) },
    all { s.took == "UnpinResidentPage", UnpinResidentPage({ epoch: s.epoch, page: s.key }) },
    all { s.took == "ReadKey", ReadKey(s.key) },
    all { s.took == "WriteColdPages", WriteColdPages },
    all { s.took == "PublishRoot", PublishRoot },
    all { s.took == "TruncateWal", TruncateWal },
    all { s.took == "AcquireReaderPin", AcquireReaderPin },
    all { s.took == "ReleaseReaderPin", ReleaseReaderPin(s.epoch) },
    all { s.took == "ReclaimEpoch", ReclaimEpoch(s.epoch) },
    all { s.took == "Crash", Crash },
    all { s.took == "OpenDirectory", OpenDirectory },
    all { s.took == "CorruptRoot", CorruptRoot },
    all { s.took == "InjectTornTerminalTail", InjectTornTerminalTail(s.key, s.value) },
    all { s.took == "InjectCorruptWalMiddle", InjectCorruptWalMiddle(s.key) },
    all { s.took == "CorruptColdPage", CorruptColdPage(s.key) },
  }

  def matches(s: State): bool = and {
    SafetyInvariant,
    isOpen == s.open,
    resident.keys().size() == s.residentCount,
    openColdFaults == s.openColdFaults,
    boundRootEpoch == s.rootEpoch,
    openRefused == s.refused,
    readRefused == s.readRefused,
    (s.took == "ReadKey" and lastRead.valid and not(lastRead.refused)) implies lastRead.got == s.readValue,
  }
}
