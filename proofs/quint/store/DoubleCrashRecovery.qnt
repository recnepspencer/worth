// Recovery of a worth-store WAL across any number of crashes, including a
// crash in the middle of recovery itself.
//
// A crash keeps a prefix of the log at least as long as the synced one (a
// power loss keeps exactly the synced frames; a process crash may keep
// more). Recovery syncs the prefix it found, durably reserves the next epoch
// together with the recovery cut, and only then truncates the torn tail and
// serves commits in the new epoch. Every stamp handed out is recorded,
// durable or not: a reader may have observed it before the crash.
//
// Assumptions & Code-Path Map
//
// System guarantee: every durable receipt names a frame a completed sync
// covers, no (epoch, LSN) stamp is ever issued twice, records a recovery
// replayed are never lost by a later crash, and no frame carries an epoch
// the manifest has not durably reserved (`Safe`), across crashes at any
// point, recovery included.
//
// Assumptions:
//   A1 Recovery syncs the prefix it scanned before recording the cut:
//      `recover` syncs the last chain segment first
//      (crates/worth-store/src/recovery/mod.rs); mutant `RecordsAnUnsyncedCut`.
//   A2 The next epoch and the recovery cut are reserved by the manifest's
//      `atomic_replace` before the torn tail is touched: `recover` then
//      `repair_tail` (recovery/mod.rs), `RecoveryEpoch::next`; mutants
//      `ReusesTheEpoch`, `ReservesInMemory`.
//   A3 A durable receipt is minted only after a completed full sync:
//      group commit's `Need::Durable` rounds (crates/worth-store/src/wal/
//      group_commit.rs `write_round`, `seal`); mutant `MintsBeforeSync`.
//   A4 Environment: the media keeps at least every synced byte across a
//      crash (`RamDisk::crash` keeps exactly the synced prefix; a process
//      crash may keep more); `atomic_replace` is atomic.
//   Reachability: `witnessDoubleCrashReplay` (a crash, a crash in the middle
//   of the following recovery, then a recovery that replays a non-empty
//   prefix) is witnessed by `run_quint.py witness`. Conformance:
//   `DoubleCrashRecoveryTrace` replays `recovery.itf.json`, recorded from the
//   real store by crates/worth-store/tests/suite/formal_vectors.rs.
//
// Modeled Rust paths:
//   crates/worth-store/src/recovery/mod.rs: recover, repair_tail
//   crates/worth-store/src/recovery/scan.rs: the chain scan (as "a prefix")
//   crates/worth-store/src/wal/group_commit.rs: commit rounds, durable
//     receipts
//   crates/worth-store/src/store.rs: Store::open, Store::commit
//
// Unmodeled Rust paths (outside this model's boundary):
//   torn and corrupt frames inside a segment (checksums, `TailRepair::
//   Truncate`/`Recreate`, tests/suite/checksums.rs and crash_recovery.rs);
//   segment rolls and checkpoints (UnifiedCheckpoint.qnt); barrier and
//   checkpoint-sync tiers; group-commit batching and concurrency; the
//   verified frame-span scan kernel (Verus, crates/worth-store/src/kernel).
module DoubleCrashRecovery {
  // How recovery reserves its epoch: "durable" (the manifest is replaced
  // before the tail is touched), "volatile" (kept in memory only) or "none"
  // (the previous epoch is reused).
  const RESERVE: str
  // Whether recovery syncs the prefix it found before recording the cut.
  const SETTLE_FIRST: bool
  // Whether a receipt waits for a completed sync.
  const MINT_AFTER_SYNC: bool

  type Stamp = { epoch: int, lsn: int }
  type State = {
    manifest: int,
    cut: int,
    phase: str,
    epoch: int,
    log: List[Stamp],
    synced: int,
    issued: Set[Stamp],
    reissued: bool,
    receipts: Set[Stamp],
    seen: List[Stamp],
    // Ghost: crashes that interrupted a recovery (after it settled).
    recoveryCrashes: int,
  }

  var s: State

  pure val initial: State = {
    manifest: 0, cut: 0, phase: "down", epoch: 0, log: [], synced: 0,
    issued: Set(), reissued: false, receipts: Set(), seen: [], recoveryCrashes: 0,
  }

  pure def appended(st: State): State = {
    val stamp = { epoch: st.epoch, lsn: length(st.log) + 1 }
    { ...st, log: st.log.append(stamp), issued: st.issued.union(Set(stamp)),
      reissued: st.reissued or st.issued.contains(stamp) }
  }

  pure def synced(st: State): State = { ...st, synced: length(st.log) }

  pure def minted(st: State, i: int): State = { ...st, receipts: st.receipts.union(Set(st.log[i])) }

  pure def crashed(st: State, k: int): State = {
    val interrupted = st.phase == "settled" or st.phase == "reserved"
    { ...st, phase: "down", log: st.log.slice(0, k),
      recoveryCrashes: st.recoveryCrashes + (if (interrupted) 1 else 0) }
  }

  pure def settled(st: State): State = { ...st, phase: "settled", synced: length(st.log) }

  pure def reserved(st: State): State = {
    val reservedEpoch = if (RESERVE == "none") st.manifest else st.manifest + 1
    val durable = RESERVE == "durable"
    { ...st, phase: "reserved", epoch: reservedEpoch, seen: st.log,
      manifest: if (durable) reservedEpoch else st.manifest,
      cut: if (durable) length(st.log) else st.cut }
  }

  pure def served(st: State): State = { ...st, phase: "serving" }

  pure val reserveFrom = if (SETTLE_FIRST) "settled" else "down"

  def mintable(i: int): bool = i < length(s.log) and (not(MINT_AFTER_SYNC) or i < s.synced)

  action init = s' = initial

  action step = {
    nondet k = 0.to(length(s.log)).oneOf()
    any {
      all { s.phase == "serving", s' = appended(s) },
      all { s.phase == "serving", s' = synced(s) },
      all { s.phase == "serving", mintable(k), s' = minted(s, k) },
      all { s.synced <= k, s' = crashed(s, k) },
      all { s.phase == "down", s' = settled(s) },
      all { s.phase == reserveFrom, s' = reserved(s) },
      all { s.phase == "reserved", s' = served(s) },
    }
  }

  // Every minted receipt names a frame a completed sync covers.
  val ReceiptsDurable = s.receipts.forall(r => s.log.indices().exists(i => i < s.synced and s.log[i] == r))

  // No (epoch, LSN) stamp is handed out twice.
  val StampsNeverReissued = not(s.reissued)

  // Records a recovery replayed are never lost by a later crash.
  val ReplayedPrefixKept = length(s.log) >= length(s.seen) and s.seen.indices().forall(i => s.log[i] == s.seen[i])

  // No frame carries an epoch the manifest has not durably reserved (what
  // recovery refuses as corruption).
  val FramesWithinReservation = s.log.indices().forall(i => s.log[i].epoch <= s.manifest)

  val Safe = ReceiptsDurable and StampsNeverReissued and ReplayedPrefixKept and FramesWithinReservation

  // Witness: a crash interrupted a recovery, and a later recovery reserved
  // its epoch over a non-empty replayed prefix.
  val witnessDoubleCrashReplay = and {
    s.phase == "reserved" or s.phase == "serving",
    s.recoveryCrashes >= 1,
    length(s.seen) >= 1,
  }
}
