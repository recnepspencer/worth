// Assumptions & Code-Path Map
// System guarantee: CompleteMeansReachable preserves source reachability until
// copy and orders immutable part sync before completion. LostStaysAbsent bars
// confirmation from recreating a descriptor lost to a crash.
// Modeled Rust paths and assumptions:
// A1 Home::pinned_inventory (crates/worth-home/src/blob_gc.rs) owns the
//    root and reader pins across the unlocked copy. Retirement abstracts a
//    later checkpoint and sweep (DropsBackupPin, witnessRetiredMidCopy).
// A2 BackupParts::finish (crates/worth-store/src/archive/mod.rs) syncs the parts
//    and namespace and verifies closure before install (PublishesBackupEarly).
// A3 BackupArchive::install and BackupArchive::confirm_completion in that file
//    require a visible descriptor for retries (ConfirmsMissingBackup). One
//    attempt owns its names even after loss. DiskState::replace_visible and
//    DiskState::crash (crates/worth-store/src/media/ram_disk.rs) model the
//    volatile outcome of failed namespace sync (witnessLostCompletion).
// Environment: exclusive archive, matching external id, intact part bytes;
// one synchronized part set per attempt. A prior successful sync survives.
// CheckpointBackupTrace replays backup.itf.json recorded by
// crates/worth-store/tests/suite/backup.rs; each uncertain starts a fresh disk.
// Unmodeled Rust paths: byte and digest checks (BackupArchive::check_parts in
// crates/worth-store/src/archive/verify.rs), OS rename and flush outcomes
// (FsMedia::atomic_replace in crates/worth-store/src/media/fs_media.rs), and
// inspect_checkpoint in crates/worth-home/src/backup.rs.
//
// Rust witnesses:
//   crates/worth-store/tests/suite/backup.rs::only_a_successful_confirmation_makes_the_visible_replacement_durable
module CheckpointBackup {
  const HOLD: bool
  const SYNC_FIRST: bool
  const REQUIRE_VISIBLE: bool
  type State = {
    live: bool, pinned: bool, copied: bool, synced: bool,
    installed: bool, visible: bool, durable: bool, lost: bool, retiredDuringCopy: bool,
  }
  var s: State
  pure val initial = {
    live: true, pinned: HOLD, copied: false, synced: false,
    installed: false, visible: false, durable: false, lost: false, retiredDuringCopy: false,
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
    not(s.installed), s.copied, not(SYNC_FIRST) or s.synced,
    s' = { ...s, installed: true, visible: true, durable: success, pinned: false },
  }
  val mayConfirm = s.installed and (s.visible or not(REQUIRE_VISIBLE))
  action confirm(success: bool): bool = all {
    mayConfirm,
    s' = { ...s, visible: true, durable: s.durable or success },
  }
  action crash = all {
    s.installed,
    s' = { ...s, visible: s.durable, lost: s.lost or not(s.durable) },
  }
  action step = any { retire, copy, flush, install(false), install(true), confirm(false), confirm(true), crash }
  val CompleteMeansReachable = and {
    not(s.copied) implies (s.live or s.pinned),
    (s.visible or s.durable) implies (s.copied and s.synced),
  }
  val LostStaysAbsent = s.lost implies not(s.visible or s.durable)
  val Safe = CompleteMeansReachable and LostStaysAbsent
  val witnessRetiredMidCopy = s.retiredDuringCopy and s.durable
  val witnessLostCompletion = s.lost and not(mayConfirm)
}

module CheckpointBackupTrace {
  import CheckpointBackup(HOLD = true, SYNC_FIRST = true, REQUIRE_VISIBLE = true).*
  type Observation = { op: str, visible: bool, verified: bool }
  action start = init
  action replay(o: Observation): bool = any {
    all { o.op == "uncertain", not(s.installed) or s.lost, init.then(copy).then(flush).then(install(false)) },
    all { o.op == "retry", confirm(false) },
    all { o.op == "confirm", confirm(true) },
    all { o.op == "crash", crash },
    all { o.op == "refused", s.installed, not(mayConfirm), s' = s },
  }
  def matches(o: Observation): bool = and {
    s.visible == o.visible,
    (s.visible and s.synced) == o.verified,
    Safe,
  }
}
