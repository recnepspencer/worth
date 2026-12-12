// Assumptions & Code-Path Map
// Safe: never reissue a stamp, roll back a published prefix, issue outside
// reservation, or answer beyond synced and manifest-covered ends. Permanent
// damage below coverage must refuse without changing the evidence.
// crates/worth-store/src/manifest.rs::reserve syncs the retained WAL
// and its namespace (modeled as one stable prefix) before publishing
// (RecordsAnUnsyncedCut), reserves durably before repair (ReservesInMemory,
// ReusesTheEpoch), completes repair before serving (SkipsTailRepair).
// recovery/scan.rs::scan checks the readable prefix before
// repair (RepairsBeforeChecking). store.rs::make_durable and commit require
// wal/group_commit.rs::drive then manifest coverage (MintsBeforeSync,
// AnswersOnSync). checkpoint.rs::checkpoint retains the sealed end and
// the latest published floor even for a trailing cut (ResetsCoverage).
// Atomic replacement and prefix-preserving
// crashes are media assumptions. Damage is a separate offline loss of
// readability within protected WAL, with the original log as ghost evidence.
// Only clean admitted checkpoints can enter reading. Store::reserve_epoch
// guards the first append and blob lease (IssuesBeforeReservation).
// Witnesses cover interrupted recovery, repeated crashes and damage refusal.
// DoubleCrashRecoveryTrace replays tests/suite/formal_vectors.rs. Abstracts
// from byte checksums, concurrency, tiers, pages and retirement (see
// UnifiedCheckpoint); log includes logical history behind checkpoints.
module DoubleCrashRecovery {
  // How recovery reserves its epoch: "durable" (the manifest is replaced
  // before the tail is touched), "volatile" (kept in memory only) or "none"
  // (the previous epoch is reused).
  const RESERVE: str
  // Whether recovery syncs the prefix it found before recording the cut.
  const SETTLE_FIRST: bool
  // One faulty publication or recovery rule, or "none".
  const DEFECT: str

  type Stamp = { epoch: int, lsn: int }
  type State = {
    manifest: int,
    cut: int,
    phase: str,
    epoch: int,
    log: List[Stamp],
    synced: int,
    covered: int,
    checkpoint: int,
    // First unreadable offset in records, or -1 on intact media.
    damage: int,
    evidence: int,
    torn: bool,
    // Ghost: distinguish a receipt publication from a checkpoint.
    cohort: int,
    interruptions: Set[str],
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
    covered: 0, checkpoint: 0, damage: -1, evidence: 0, torn: false, cohort: 0, interruptions: Set(),
    issued: Set(), reissued: false, receipts: Set(), seen: [], recoveryCrashes: 0,
  }

  pure def appended(st: State): State = {
    val stamp = { epoch: st.epoch, lsn: length(st.log) + 1 }
    { ...st, log: st.log.append(stamp), issued: st.issued.union(Set(stamp)),
      reissued: st.reissued or st.issued.contains(stamp) }
  }

  pure def synced(st: State): State = { ...st, synced: length(st.log) }

  pure def published(st: State): State = { ...st, covered: st.synced, cohort: st.synced }

  pure def checkpointed(st: State, k: int): State = {
    ...st, checkpoint: k, synced: length(st.log),
    covered: if (DEFECT == "reset") k else length(st.log)
  }

  pure def readable(st: State): int = if (st.damage < 0) length(st.log) else st.damage

  pure def damaged(st: State, k: int): State = {
    ...st, phase: "down", damage: k, evidence: length(st.log)
  }

  pure def refused(st: State): State = {
    ...st, phase: "refused",
    log: if (DEFECT == "repair") st.log.slice(0, readable(st)) else st.log
  }

  pure def minted(st: State, i: int): State = { ...st, receipts: st.receipts.union(Set(st.log[i])) }

  pure def crashed(st: State, k: int): State = {
    val interrupted = st.phase == "settled" or st.phase == "reserved"
    { ...st, phase: "down", log: st.log.slice(0, k),
      interruptions: st.interruptions.union(Set(st.phase)),
      recoveryCrashes: st.recoveryCrashes + (if (interrupted) 1 else 0) }
  }

  pure def clean(st: State): bool = and {
    st.phase == "down", st.checkpoint > 0, st.checkpoint == length(st.log),
    st.synced == st.checkpoint, not(st.torn), st.damage < 0,
  }
  pure def deferred(st: State): State = {
    ...st, phase: "reading", epoch: st.manifest, seen: st.log
  }

  pure def settled(st: State): State = { ...st, phase: "settled", synced: length(st.log) }

  pure def reserved(st: State): State = {
    val reservedEpoch = if (RESERVE == "none") st.manifest else st.manifest + 1
    val durable = RESERVE == "durable"
    { ...st, phase: "reserved", epoch: reservedEpoch, seen: st.log,
      manifest: if (durable) reservedEpoch else st.manifest,
      covered: if (durable) length(st.log) else st.covered,
      cut: if (durable) length(st.log) else st.cut }
  }

  pure def served(st: State): State = {
    ...st, phase: "serving", torn: st.torn and DEFECT == "skip"
  }

  pure val reserveFrom = if (SETTLE_FIRST) "settled" else "down"

  def mintable(i: int): bool = i < length(s.log) and (DEFECT == "unsynced" or (i < s.synced and (DEFECT == "uncovered" or i < s.covered)))

  action init = s' = initial

  action step = {
    nondet k = 0.to(length(s.log)).oneOf()
    any {
      all { s.phase == "serving", s' = appended(s) },
      all { s.phase == "serving", s' = synced(s) },
      all { s.phase == "serving", mintable(k), s' = minted(s, k) },
      all { s.phase == "serving", s' = published(s) },
      all { s.phase == "serving", s.checkpoint <= k, s' = checkpointed(s, k) },
      all { s.phase == "serving", s.checkpoint <= k, k < s.covered, s' = damaged(s, k) },
      // A partially written next frame may survive without belonging to
      // the readable log. Crashes before repair preserve that obligation.
      all { s.phase == "serving", s.synced <= k, k < length(s.log),
            s' = { ...crashed(s, k), torn: true } },
      all { s.phase == "down", readable(s) < s.covered, s' = refused(s) },
      all { s.synced <= k, s.damage < 0 or k == length(s.log), s' = crashed(s, k) },
      all { clean(s), s' = deferred(s) },
      all { s.phase == "reading", DEFECT == "early", s' = appended({ ...s, epoch: s.manifest + 1 }) },
      all { s.phase == "down" or s.phase == "reading", readable(s) >= s.covered, s' = settled(s) },
      all { s.phase == reserveFrom, readable(s) >= s.covered, s' = reserved(s) },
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

  val ReceiptsCovered = s.receipts.forall(r => r.lsn <= s.covered)
  val EvidenceKept = s.damage < 0 or (length(s.log) == s.evidence and
    (s.phase == "down" or s.phase == "refused"))
  val RepairedBeforeServing = s.phase != "serving" or not(s.torn)
  val ReadersStable = s.phase != "reading" or
    (s.epoch == s.manifest and length(s.log) == s.checkpoint and not(s.torn))
  val witnessDeferred = s.phase == "reading" and s.checkpoint > 0
  val Safe = ReadersStable and RepairedBeforeServing and ReceiptsCovered and EvidenceKept and s.cut <= s.covered and ReceiptsDurable and StampsNeverReissued and ReplayedPrefixKept and FramesWithinReservation

  val witnessDamageRefusal = s.phase == "refused" and s.receipts.exists(r => r.lsn > readable(s) and r.lsn <= s.cohort)
  val witnessRepeatedRecovery = s.phase == "serving" and s.receipts.exists(r => r.epoch == s.epoch)
    and Set("down", "settled", "reserved").subseteq(s.interruptions)

  // Witness: a crash interrupted a recovery, and a later recovery reserved
  // its epoch over a non-empty replayed prefix.
  val witnessDoubleCrashReplay = and {
    s.phase == "reserved" or s.phase == "serving",
    s.recoveryCrashes >= 1,
    length(s.seen) >= 1,
  }
}
