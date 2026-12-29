// Replays what the real store reported through the recovery model.
//
// `recovery.itf.json` and `deferred.itf.json` are the traces the worth-store suite records from
// `worth_store::Store` on a crashing `RamDisk`
// (crates/worth-store/tests/suite/formal_vectors.rs fails if the store's behaviour
// no longer produces it). Each state is one public operation and what it returned:
// a commit's stamp and the number of durable receipts so far, or a reopen's epoch
// and recovered record count.
//
// Assumptions & Code-Path Map
//
// System guarantee: the real store's commit stamps, durable receipt counts
// and reopen epochs are a run of `DoubleCrashRecovery` with the production
// parameters, satisfying `Safe` in every replayed state.
// Assumptions: a reopen is a power loss (`RamDisk::crash` keeps exactly the
// synced prefix) followed by the whole recovery sequence (`reopened`); a
// "strict" commit is an append, a full sync, manifest publication and a receipt (a
// `Durability::StrictFullSync` commit); a "memory" commit is an append only.
// Modeled Rust paths: crates/worth-store/src/store.rs (Store::open,
// Store::make_durable), crates/worth-store/src/store/admission.rs
// (Store::commit), crates/worth-store/src/recovery/mod.rs
// (reserve), crates/worth-store/src/manifest/reserve.rs (a clean image's
// reservation on its first write), crates/worth-store/src/recovery/scan.rs,
// crates/worth-store/src/wal/group_commit.rs,
// crates/worth-store/src/checkpoint.rs. The trace ends by damaging the penultimate
// fixed-size frame. Only memory records can be unwritten.
// Unmodeled Rust paths: crashes in the middle of recovery (covered by the
// model, not the recorded trace), torn frames, barrier tiers, checkpoint retirement
// (checkpoint.itf.json replays those through UnifiedCheckpointTrace).
//
// Rust witnesses:
//   crates/worth-store/tests/suite/quint_traces/checkpoint.rs::checkpoint_trace_matches_the_committed_model_trace
//   crates/worth-store/tests/suite/formal_vectors.rs::the_recorded_recovery_trace_is_what_the_store_produces
//   crates/worth-store/tests/suite/quint_traces/chunked.rs::chunked_wal_trace_matches_the_committed_model_trace
//   crates/worth-store/tests/suite/formal_vectors/chunked.rs::chunked_commits_and_cut_sequences_match_the_sealed_receipt_trace
//   crates/worth-store/tests/suite/formal_vectors/deferred.rs::a_deferred_writer_never_reissues_a_lost_stamp
module DoubleCrashRecoveryTrace {
  import DoubleCrashRecovery(RESERVE = "durable", SETTLE_FIRST = true, DEFECT = "none").*
    from "./DoubleCrashRecovery"

  type Observation = { op: str, epoch: int, lsn: int, receipts: int,
    cut: int, covered: int, synced: int, readable: int, refused: bool }

  // A power loss and the whole recovery sequence.
  pure def reopened(st: State): State = served(reserved(settled(crashed(st, st.synced))))

  pure def strict(st: State): State = {
    val written = synced(appended(st))
    minted(published(written), length(written.log) - 1)
  }

  // The first write of a deferred reader runs the whole recovery sequence.
  pure def writer(st: State): State =
    if (st.phase == "reading") served(reserved(settled(st))) else st

  action start = s' = reopened(initial)

  action replay(o: Observation): bool =
    if (o.op == "read") all {
      clean(crashed(s, s.synced)), s' = deferred(crashed(s, s.synced))
    }
    else if (o.op == "seal") s' = checkpointed(s, length(s.log))
    else if (o.op == "memory") s' = appended(writer(s))
    else if (o.op == "strict" or o.op == "upgrade") s' = strict(writer(s))
    else if (o.op == "checkpoint") s' = checkpointed(s, 0)
    else if (o.op == "damage") all {
      length(s.log) >= 2, length(s.log) - 2 < s.covered,
      s' = refused(damaged(s, length(s.log) - 2))
    }
    else all { o.op == "reopen", s' = reopened(s) }

  def matches(o: Observation): bool = and {
    s.epoch == o.epoch,
    s.cut == o.cut,
    s.covered == o.covered,
    s.synced == o.synced,
    (if (s.damage < 0) s.synced else readable(s)) == o.readable,
    (s.phase == "refused") == o.refused,
    s.receipts.size() == o.receipts,
    if (o.op == "reopen" or o.op == "read") length(s.log) == o.lsn
    else s.log[length(s.log) - 1] == { epoch: o.epoch, lsn: o.lsn },
    Safe,
  }
}

// Replays `chunked_wal.itf.json`, which
// crates/worth-store/tests/suite/quint_traces/chunked.rs records from
// `worth_store::Store` on a crashing `RamDisk`: small strict and memory
// commits, strict commits of a record wider than one frame (`Store::commit_owned`,
// written as Begin, Continue and End chunks), power losses with recovery, and a
// process that stops after the first chunks of a wide record landed.
//
// Assumptions & Code-Path Map
//
// System guarantee: the real store's stamps, receipt counts and recovered
// record counts around chunked records are a run of `DoubleCrashRecovery` with
// the production parameters, satisfying `Safe` (including `RecordsWhole` and
// `DurableFloorKept`) in every replayed state, with no chunk in flight after
// any public operation.
// Assumptions: "chunked" is one chunked record made durable with a full sync,
// publication and a receipt (crates/worth-store/src/store/admission.rs Store::commit_owned,
// crates/worth-store/src/wal/group_commit.rs::write_round); "torn" is a power
// loss and recovery, then a writer that stops once some chunks landed, then
// recovery cutting the torn tail (crates/worth-store/src/recovery/mod.rs::reserve
// at crates/worth-store/src/recovery/scan.rs::scan's whole-record ends).
// Unmodeled Rust paths: chunk byte sizes, CRC32C and SHA-256 checks (Verus
// `chunk_plan` kernel and crates/worth-store/tests/suite/chunked_wal), segment
// rolls (UnifiedCheckpoint), crashes inside recovery.
module ChunkedWalTrace {
  import DoubleCrashRecovery(RESERVE = "durable", SETTLE_FIRST = true, DEFECT = "none").*
    from "./DoubleCrashRecovery"

  // `frames`: the whole frames on disk after a durable commit or a
  // recovery, walked frame end by frame end; `0` after a memory-only commit.
  type Observation = { op: str, epoch: int, lsn: int, receipts: int, frames: int }

  // Frames of the trace's chunked record: a 17 MiB record is five chunk
  // frames (`chunkCount` in SealedWalReceipt.lean, `RECORD` in
  // crates/worth-store/tests/suite/formal_vectors/chunked.rs).
  pure val TRACE_CHUNKS = 5

  // A power loss and the whole recovery sequence.
  pure def reopened(st: State): State = served(reserved(settled(crashed(st, st.synced))))

  // The last record syncs, is published and gets its receipt.
  pure def receipted(st: State): State = {
    val written = synced(st)
    minted(published(written), length(written.log) - 1)
  }

  pure def wide(st: State): State = ended(continued(begun(st)))

  // Recovery, a writer stopped after its Begin and Continue chunks, recovery.
  pure def stopped(st: State): State = {
    val writer = reopened(st)
    reopened(crashed(continued(begun(writer)), length(writer.log)))
  }

  action start = s' = reopened(initial)

  action replay(o: Observation): bool =
    if (o.op == "memory") s' = appended(s)
    else if (o.op == "strict") s' = receipted(appended(s))
    else if (o.op == "chunked") s' = receipted(wide(s))
    else if (o.op == "torn") s' = stopped(s)
    else all { o.op == "reopen", s' = reopened(s) }

  def matches(o: Observation): bool = and {
    s.epoch == o.epoch,
    s.receipts.size() == o.receipts,
    s.pending == 0,
    if (o.op == "reopen" or o.op == "torn") length(s.log) == o.lsn
    else s.log[length(s.log) - 1] == { epoch: o.epoch, lsn: o.lsn },
    o.op == "chunked" implies s.chunked.contains(s.log[length(s.log) - 1]),
    o.op == "torn" implies s.tornChunks >= 1,
    // The log's wire end is exactly the frames on disk, and a recovery's
    // scan stopped at the wire end of every record it kept.
    o.op != "memory" implies wireEnd(s, length(s.log), TRACE_CHUNKS) == o.frames,
    (o.op == "reopen" or o.op == "torn") implies
      (s.scanKept == length(s.log) and wireEnd(s, s.scanKept, TRACE_CHUNKS) == o.frames),
    Safe,
  }
}
