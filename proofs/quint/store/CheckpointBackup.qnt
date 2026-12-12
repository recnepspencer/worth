// Assumptions & Code-Path Map
// CompleteMeansReachable: a copy survives retirement and a completion never
// names unsynced data. One attempt represents all immutable parts together.
// A1 Home::pinned_inventory (worth-relational/src/home/blob_gc.rs) owns the
//    root and reader pins across the unlocked copy. Retirement abstracts a
//    later checkpoint and sweep (DropsBackupPin, witnessRetiredMidCopy).
// A2 BackupParts::finish (worth-store/src/archive/mod.rs) syncs the parts
//    and namespace and verifies closure before install (PublishesBackupEarly).
// A3 A replacement may be visible but volatile until a successful install;
//    crash forgets volatile names. confirm_completion checks the external id
//    before reinstalling. The model assumes matching ids and intact bytes.
// CheckpointBackupTrace replays backup.itf.json from worth-store's backup
// suite. It observes discovery and verification across failed confirmations.
module CheckpointBackup {
  const HOLD: bool
  const SYNC_FIRST: bool
  type State = {
    live: bool, pinned: bool, copied: bool, synced: bool,
    visible: bool, durable: bool, retiredDuringCopy: bool,
  }
  var s: State
  pure val initial = {
    live: true, pinned: HOLD, copied: false, synced: false,
    visible: false, durable: false, retiredDuringCopy: false,
  }
  action init = s' = initial
  action retire = all {
    s.live,
    s' = { ...s, live: false, retiredDuringCopy: not(s.copied) },
  }
  action copy = all {
    not(s.copied), s.live or s.pinned,
    s' = { ...s, copied: true },
  }
  action flush = all {
    s.copied, not(s.synced),
    s' = { ...s, synced: true },
  }
  action install(success: bool): bool = all {
    s.copied, not(SYNC_FIRST) or s.synced,
    s' = { ...s, visible: true, durable: s.durable or success, pinned: false },
  }
  action crash = all {
    s.visible,
    s' = { ...s, visible: s.durable },
  }
  action step = any { retire, copy, flush, install(false), install(true), crash }
  val CompleteMeansReachable = and {
    not(s.copied) implies (s.live or s.pinned),
    (s.visible or s.durable) implies (s.copied and s.synced),
  }
  val witnessRetiredMidCopy = s.retiredDuringCopy and s.durable
}

module CheckpointBackupTrace {
  import CheckpointBackup(HOLD = true, SYNC_FIRST = true).*
  type Observation = { op: str, visible: bool, verified: bool }
  action start = init.then(copy).then(flush)
  action replay(o: Observation): bool = any {
    all { o.op == "uncertain", not(s.visible), install(false) },
    all { o.op == "retry", s.visible, install(false) },
    all { o.op == "confirm", s.visible, install(true) },
    all { o.op == "crash", crash },
  }
  def matches(o: Observation): bool = and {
    s.visible == o.visible,
    (s.visible and s.synced) == o.verified,
    CompleteMeansReachable,
  }
}
