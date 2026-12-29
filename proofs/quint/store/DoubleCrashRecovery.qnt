// Assumptions & Code-Path Map
// Safe: never reissue a stamp, roll back a published prefix, issue outside
// reservation, or answer beyond synced and manifest-covered ends. Permanent
// damage below coverage must refuse without changing the evidence.
// crates/worth-store/src/recovery/mod.rs::reserve, or for a clean image
// crates/worth-store/src/manifest/reserve.rs::OpenManifest::reserve, syncs the retained WAL
// and its namespace (modeled as one stable prefix) before publishing
// (RecordsAnUnsyncedCut), reserves durably before repair (ReservesInMemory,
// ReusesTheEpoch), completes repair before serving (SkipsTailRepair).
// crates/worth-store/src/recovery/scan.rs::scan checks the readable prefix before
// repair (RepairsBeforeChecking). crates/worth-store/src/store.rs::make_durable
// and commit require
// crates/worth-store/src/wal/group_commit.rs::drive then manifest coverage
// (MintsBeforeSync, AnswersOnSync).
// crates/worth-store/src/checkpoint.rs::checkpoint retains the sealed end and the
// latest published floor even for a trailing cut (ResetsCoverage). A clean
// image (crates/worth-store/src/recovery/mod.rs: a stable, fully covered log behind a checkpoint or
// a non-empty WAL, no torn tail, no damage) enters "reading" without a write;
// Store::reserve_epoch guards every append and blob lease before it issues
// (IssuesBeforeReservation), and activation runs the whole sequence. Atomic
// replacement and prefix-preserving crashes are media assumptions. Damage is a
// separate offline loss of readability within protected WAL, with the original log
// as ghost evidence. Witnesses cover interrupted recovery, repeated crashes and
// damage refusal. DoubleCrashRecoveryTrace replays
// crates/worth-store/tests/suite/formal_vectors.rs. Abstracts from byte checksums,
// concurrency, tiers, pages and retirement (see UnifiedCheckpoint); log includes
// logical history behind checkpoints.
// Chunked records: a record wider than one frame is written as Begin,
// Continue and End chunks (crates/worth-store/src/wal/frame.rs
// ChunkedRecord::encode_chunk, written whole by
// crates/worth-store/src/wal/group_commit.rs::write_round). Its stamp joins
// the log only when End lands (AdvanceCutOnBegin), a crash with chunks in
// flight leaves a torn tail, crates/worth-store/src/recovery/scan.rs::scan
// steps by each record's whole wire end, `DecodedRecord::wire_end` in
// crates/worth-store/src/wal/frame/decode.rs::read_record: the end of the
// record's last frame, each frame's end being
// crates/worth-store/src/kernel/wal_scan.rs::frame_end. The model counts
// that end in frames (one per record, CHUNKS per chunked record) and the scan
// must stop exactly at the wire end of the records it kept
// (ScanStopsAtWireEnd); WrongWireEndOnScan steps a chunked record by one
// frame's header and payload, lands on its Continue and stops there, and
// crates/worth-store/src/recovery/mod.rs::reserve cuts the torn tail at that end, never below the synced prefix
// (TruncateBelowDurableFloor). ChunkedWalTrace replays chunked_wal.itf.json
// from crates/worth-store/tests/suite/quint_traces/chunked.rs.
//
// Rust witnesses:
//   crates/worth-store/tests/suite/formal_vectors.rs::the_recorded_recovery_trace_is_what_the_store_produces
//   crates/worth-store/tests/suite/quint_traces/chunked.rs::chunked_wal_trace_matches_the_committed_model_trace
//   crates/worth-store/tests/suite/formal_vectors/deferred.rs::a_deferred_writer_never_reissues_a_lost_stamp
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
    // Chunks of an in-flight chunked record already written, or 0.
    pending: int,
    // Ghost: stamps whose every chunk landed, and those written chunked.
    whole: Set[Stamp],
    chunked: Set[Stamp],
    // Ghost: the synced prefix at the last crash, and crashes that tore a
    // chunked record.
    floor: int,
    tornChunks: int,
    // Ghost: `chunkedUpTo[i]` counts the chunked records among the first
    // `i + 1` log records (cut whenever the log is cut).
    chunkedUpTo: List[int],
    // Ghost: the records the last recovery scan kept, and the frame offset
    // where it stopped.
    scanKept: int,
    scanEnd: int,
  }

  var s: State

  pure val initial: State = {
    manifest: 0, cut: 0, phase: "down", epoch: 0, log: [], synced: 0,
    covered: 0, checkpoint: 0, damage: -1, evidence: 0, torn: false, cohort: 0, interruptions: Set(),
    issued: Set(), reissued: false, receipts: Set(), seen: [], recoveryCrashes: 0,
    pending: 0, whole: Set(), chunked: Set(), floor: 0, tornChunks: 0,
    chunkedUpTo: [], scanKept: 0, scanEnd: 0,
  }

  // Chunks per chunked record: Begin, one Continue, End.
  pure val CHUNKS = 3

  // Chunked records among the first `n` log records.
  pure def chunkedIn(st: State, n: int): int = if (n == 0) 0 else st.chunkedUpTo[n - 1]

  // The log cut to its first `n` records.
  pure def cutTo(st: State, n: int): State =
    { ...st, log: st.log.slice(0, n), chunkedUpTo: st.chunkedUpTo.slice(0, n) }

  pure def appended(st: State): State = {
    val stamp = { epoch: st.epoch, lsn: length(st.log) + 1 }
    { ...st, log: st.log.append(stamp), issued: st.issued.union(Set(stamp)),
      reissued: st.reissued or st.issued.contains(stamp), whole: st.whole.union(Set(stamp)),
      chunkedUpTo: st.chunkedUpTo.append(chunkedIn(st, length(st.log))) }
  }

  // The Begin chunk of a chunked record. The record joins the log only when
  // its End chunk lands; the mutant counts it at Begin.
  pure def begun(st: State): State =
    if (DEFECT == "begin") { ...appended(st), whole: st.whole, pending: 1 }
    else { ...st, pending: 1 }

  pure def continued(st: State): State = { ...st, pending: st.pending + 1 }

  pure def ended(st: State): State =
    if (DEFECT == "begin") {
      val n = length(st.log)
      val stamp = st.log[n - 1]
      { ...st, pending: 0, whole: st.whole.union(Set(stamp)), chunked: st.chunked.union(Set(stamp)),
        chunkedUpTo: st.chunkedUpTo.replaceAt(n - 1, chunkedIn(st, n) + 1) }
    } else {
      val stamp = { epoch: st.epoch, lsn: length(st.log) + 1 }
      { ...appended(st), pending: 0, chunked: st.chunked.union(Set(stamp)),
        chunkedUpTo: st.chunkedUpTo.append(chunkedIn(st, length(st.log)) + 1) }
    }

  // The wire end, in frames, of the first `n` records when a chunked record
  // takes `chunks` frames and any other one: the sum of their `frame_end`
  // steps.
  pure def wireEnd(st: State, n: int, chunks: int): int = n + chunkedIn(st, n) * (chunks - 1)

  // The first chunked record, or the log's length when there is none.
  pure def firstChunked(st: State): int =
    st.log.indices().filter(i => st.chunkedUpTo[i] > 0)
      .fold(length(st.log), (end, i) => if (i < end) i else end)

  // Where the recovery scan stops: the records it keeps and the frame offset
  // it stands at. It steps each record by its whole wire end; the mutant
  // steps a chunked record by its first frame alone, finds a Continue where
  // a record should open and stops there.
  pure def scanned(st: State): { kept: int, stop: int } =
    if (DEFECT != "wireend") { kept: length(st.log), stop: wireEnd(st, length(st.log), CHUNKS) }
    else {
      val i = firstChunked(st)
      { kept: i, stop: wireEnd(st, i, CHUNKS) + (if (i < length(st.log)) 1 else 0) }
    }

  pure def synced(st: State): State = { ...st, synced: length(st.log) }

  pure def published(st: State): State = { ...st, covered: st.synced, cohort: st.synced }

  pure def checkpointed(st: State, k: int): State = {
    ...st, checkpoint: k, synced: length(st.log),
    covered: if (DEFECT == "reset") k else length(st.log)
  }

  pure def readable(st: State): int = if (st.damage < 0) length(st.log) else st.damage

  // Damage is found offline: the process stopped, so chunks in flight are a
  // torn tail.
  pure def damaged(st: State, k: int): State = {
    ...st, phase: "down", damage: k, evidence: length(st.log),
    pending: 0, torn: st.torn or st.pending > 0
  }

  pure def refused(st: State): State = {
    ...st, phase: "refused",
    log: if (DEFECT == "repair") st.log.slice(0, readable(st)) else st.log,
    chunkedUpTo: if (DEFECT == "repair") st.chunkedUpTo.slice(0, readable(st)) else st.chunkedUpTo,
  }

  pure def minted(st: State, i: int): State = { ...st, receipts: st.receipts.union(Set(st.log[i])) }

  pure def crashed(st: State, k: int): State = {
    val interrupted = st.phase == "settled" or st.phase == "reserved"
    { ...cutTo(st, k), phase: "down",
      interruptions: st.interruptions.union(Set(st.phase)),
      recoveryCrashes: st.recoveryCrashes + (if (interrupted) 1 else 0),
      pending: 0, torn: st.torn or st.pending > 0, floor: st.synced,
      tornChunks: st.tornChunks + (if (st.pending > 0) 1 else 0) }
  }

  pure def settled(st: State): State = {
    val scan = scanned(st)
    { ...cutTo(st, scan.kept), phase: "settled", synced: scan.kept,
      scanKept: scan.kept, scanEnd: scan.stop }
  }

  pure def reserved(st: State): State = {
    val reservedEpoch = if (RESERVE == "none") st.manifest else st.manifest + 1
    val durable = RESERVE == "durable"
    { ...st, phase: "reserved", epoch: reservedEpoch, seen: st.log,
      manifest: if (durable) reservedEpoch else st.manifest,
      covered: if (durable) length(st.log) else st.covered,
      cut: if (durable) length(st.log) else st.cut }
  }

  // Repair cuts a torn tail at the scanned end; the mutant cuts back to the
  // start of the last whole record.
  pure def served(st: State): State = {
    val cut = if (DEFECT == "floor" and st.torn and length(st.log) > 0) length(st.log) - 1
      else length(st.log)
    { ...cutTo(st, cut), phase: "serving", torn: st.torn and DEFECT == "skip" }
  }

  pure val reserveFrom = if (SETTLE_FIRST) "settled" else "down"

  // An image recovery admits without a write: something to serve, all of
  // it synced and covered, with no torn tail and no damage.
  pure def clean(st: State): bool = and {
    st.phase == "down", st.checkpoint > 0 or length(st.log) > 0,
    st.synced == length(st.log), st.covered == length(st.log),
    not(st.torn), st.damage < 0,
  }

  // A deferred reader reports the epoch it will run as, which only its
  // first write reserves.
  pure def deferred(st: State): State = {
    ...st, phase: "reading", epoch: st.manifest + 1, seen: st.log
  }

  def mintable(i: int): bool = i < length(s.log) and (DEFECT == "unsynced" or (i < s.synced and (DEFECT == "uncovered" or i < s.covered)))

  action init = s' = initial

  action step = {
    nondet k = 0.to(length(s.log)).oneOf()
    any {
      all { s.phase == "serving", s.pending == 0, s' = appended(s) },
      all { s.phase == "serving", s.pending == 0, s' = begun(s) },
      all { s.phase == "serving", s.pending > 0, s.pending + 1 < CHUNKS, s' = continued(s) },
      all { s.phase == "serving", s.pending > 0, s.pending + 1 == CHUNKS, s' = ended(s) },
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
      all { s.phase == "reading", DEFECT == "early", s' = appended(s) },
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
  // A deferred reader issued nothing and reads exactly the covered log.
  val ReadersStable = s.phase != "reading" or
    (s.epoch == s.manifest + 1 and length(s.log) == s.covered and not(s.torn))
  // Every record in the log had all of its chunks land.
  val RecordsWhole = s.log.indices().forall(i => s.whole.contains(s.log[i]))
  // Recovery keeps every record synced before the crash.
  val DurableFloorKept = s.phase == "down" or s.phase == "refused" or length(s.log) >= s.floor
  // The scan stopped exactly at the wire end of the records it kept, never
  // inside a record's frames.
  val ScanStopsAtWireEnd = s.scanKept <= length(s.log) and s.scanEnd == wireEnd(s, s.scanKept, CHUNKS)
  // Chunks are in flight only while serving.
  val ChunksOnlyWhileServing = s.phase == "serving" or s.pending == 0
  val Safe = ReadersStable and RepairedBeforeServing and ReceiptsCovered and EvidenceKept and s.cut <= s.covered and ReceiptsDurable and StampsNeverReissued and ReplayedPrefixKept and FramesWithinReservation and RecordsWhole and DurableFloorKept and ChunksOnlyWhileServing and ScanStopsAtWireEnd

  val witnessDamageRefusal = s.phase == "refused" and s.receipts.exists(r => r.lsn > readable(s) and r.lsn <= s.cohort)
  val witnessRepeatedRecovery = s.phase == "serving" and s.receipts.exists(r => r.epoch == s.epoch)
    and Set("down", "settled", "reserved").subseteq(s.interruptions)

  // Witnesses: a reader deferred behind a checkpoint, and one deferred over
  // WAL records no checkpoint holds.
  val witnessDeferred = s.phase == "reading" and s.checkpoint > 0
  val witnessDeferredLog = s.phase == "reading" and length(s.log) > s.checkpoint

  // Witness: a crash interrupted a recovery, and a later recovery reserved
  // its epoch over a non-empty replayed prefix.
  // Witness: a crash tore a chunked record after a whole one was synced,
  // and recovery served again with the whole one kept.
  val witnessTornChunk = and {
    s.phase == "serving", s.tornChunks >= 1,
    s.log.indices().exists(i => s.chunked.contains(s.log[i])),
  }

  val witnessDoubleCrashReplay = and {
    s.phase == "reserved" or s.phase == "serving",
    s.recoveryCrashes >= 1,
    length(s.seen) >= 1,
  }
}
