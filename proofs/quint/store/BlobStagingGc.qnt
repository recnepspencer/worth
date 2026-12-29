// Content-addressed blob staging and collection in worth-store.
//
// Blob 1 is chunks {1, 2}; blob 2 is chunks {2, 3}, so the blobs share a
// chunk. Writers stage chunks under durable leases (a chunk is stored once,
// whoever stages it), commit objects, abort, crash and resume. A caller
// references a blob it committed before the next checkpoint; collection
// deletes objects outside the references that are older than the last
// checkpoint, and chunks no kept object names and no lease holds.
//
// Assumptions & Code-Path Map
//
// System guarantee: every stored object can be read whole, every blob a
// caller references is stored, and every chunk a staging lease holds is
// there to resume from, across aborts, crashes, reaps, checkpoints and
// collection passes (`Safe`).
//
// Assumptions:
//   A1 An abort drops the lease, never its chunks: `BlobWriter::abort` and
//      `BlobStore::abort_staged` (crates/worth-store/src/blob/writer.rs,
//      crates/worth-store/src/blob/store.rs); mutant `AbortDeletesChunks`.
//   A2 Collection keeps every chunk an open or resumable lease names (the
//      chunks its log records, and those a flush in flight appended but
//      has not logged yet): the `obligations` of
//      `BlobSweep::reclaim` (crates/worth-store/src/blob/gc.rs);
//      mutant `IgnoresLeases`.
//   A3 Collection spares every blob committed since the last checkpoint:
//      `state.young` checked in `BlobSweep::reclaim`, filled by
//      `BlobWriter::commit`, cleared by `Store::checkpoint` through
//      `BlobStore::checkpointed`; mutant `CollectsYoungBlobs`.
//   A4 A staged chunk survives a crash: a flush syncs the segment its
//      chunk frames went to before the lease log names them, and syncs the
//      log (crates/worth-store/src/blob/writer.rs `flush`); a commit syncs its
//      object frame before it returns (`commit`); a collection pass persists the
//      index entries it dropped (crates/worth-store/src/blob/index_file.rs
//      `persist`), and every open recovers the index (`load`); `young` lives in
//      memory. A model `stage` is one flushed batch: the trace runs with one-chunk
//      batches (`StoreConfig::with_blob_batch_bytes`).
//   A5 Opening a reader takes a BlobPin before loading the object.
//      BlobPin::drop releases it (crates/worth-store/src/blob/reader.rs), and
//      crates/worth-store/src/blob/sweep.rs keeps what is pinned. Mutant
//      IgnoresReaders, witness witnessReaderAlone. Model first open and last close
//      per object.
//   A6 Environment: callers pass as `live` every blob they reference, and
//      reference only blobs committed since the last checkpoint (the model's
//      `reference` guard); two writers, three chunks, two blobs.
//   A7 A `Bytes` or `Text` field of sixteen kibibytes or more is a blob its
//      row refers to (`ColumnSpill`). The field is classified as it enters
//      the transaction and its bytes wait in the overlay: `disposition`
//      (crates/worth-relational/src/rows/spill.rs). Sealing stores them and
//      pins each blob before the commit is logged: `keep_spills`
//      (crates/worth-relational/src/commit/spills.rs), called for a home's
//      own rows by `Batch::add` (crates/worth-home/src/publish/cut/batch.rs);
//      mutants `FlushWalBeforeSpillBlob`, `ReleaseSpillPinBeforePublish`.
//   A8 The home's trace names every long field its rows hold and every
//      output a producer settled, whether or not a row took it: `trace` and
//      `collect` (crates/worth-home/src/blob_gc.rs) over `held_blobs`
//      (crates/worth-relational/src/rows/cell.rs,
//      crates/worth-relational/src/derived/blobs.rs); mutants
//      `DropSpillFromLiveTrace`, `DropDerivedSettledRoot`. The Lean model
//      proofs/lean/store/BlobLiveSet.lean proves the trace over every root.
//   A9 A home's sweep is cut under the writer lock and deletes after that lock
//      is released, so transactions log and publish in between: `begin_sweep`
//      in `Home::reclaim_blobs` (crates/worth-home/src/blob_gc/reclaim.rs). No
//      checkpoint runs in between: the pass holds the checkpoint guard. The
//      sweep keeps every blob pinned at its cut or since, released or not:
//      `BlobsState::spare` (crates/worth-store/src/blob/sweep.rs), called
//      wherever a pin is taken; mutant `ForgetReleasedPins`. A transaction may
//      name a blob already stored (`name`), which pins it without making it
//      young.
//   Reachability: `witnessLeaseSurvivesSweep` (a sweep that deletes chunks
//   while a lease holds a chunk no object needs) is witnessed by
//   `run_quint.py witness`. Conformance: `BlobStagingGcTrace` replays
//   `blob_gc.itf.json`, recorded by
//   crates/worth-store/tests/suite/quint_traces.rs from a real store on a crashing
//   `RamDisk`. `ColumnSpill` witnesses `witnessReclaimed` (a long field
//   written, checkpointed, deleted and swept) and `witnessColdSettledKept`
//   (a sweep that leaves a settled output no row holds, old and out of
//   memory). `ColumnSpillTrace` replays `column_spill_gc.itf.json`, recorded
//   by crates/worth-home/tests/suite/quint_traces/column_spill.rs from a real
//   home. There blob 2 is a producer's long output, which its row takes as
//   well: the only outputs no row takes today are rank postings, and those
//   hold entities. The model keeps the two roots apart so that a trace
//   naming one alone is refuted.
//
// Modeled Rust paths:
//   crates/worth-store/src/blob/store.rs: BlobStore::writer, resume,
//     abort_staged
//   crates/worth-store/src/blob/read.rs: BlobStore::contains
//   crates/worth-store/src/blob/writer.rs: BlobWriter::push (flush),
//     commit, abort
//   crates/worth-store/src/blob/recover.rs: BlobStore::scan, and
//     crates/worth-store/src/blob/index_file.rs: load (index recovery)
//   crates/worth-store/src/blob/sweep.rs: BlobStore::begin_sweep, and
//     crates/worth-store/src/blob/gc.rs: BlobSweep::reclaim with
//     `ReclaimLimits::UNBOUNDED`
//   crates/worth-store/src/checkpoint.rs: Store::checkpoint (young release)
//
// Unmodeled Rust paths (outside this model's boundary):
//   crates/worth-store/src/blob/gc.rs: budget-limited passes (`ReclaimLimits`
//     below unbounded, `more_remaining`) and the verified kernel's
//     `plan_reclaim_intent` itself (Verus, crates/worth-store/src/kernel) — the
//     Lean model proofs/lean/store/ReclamationSafety.lean covers the budget
//   Relational custody and retained history supply refs outside the model.
//   crates/worth-store/src/blob/store.rs: lease TTL reaping on reopen
//     (`with_lease_ttl_epochs`); here a reap is `abort_staged` of a resumable lease
//   crates/worth-store/src/blob/scrub.rs (scrub_step, verify), reader seeks,
//     partial (short) last chunks, concurrent writers racing one object record,
//     and media faults during staging
//     (crates/worth-store/tests/suite/blob_staging.rs)
//
// Rust witnesses:
//   crates/worth-store/tests/suite/quint_traces.rs::blob_gc_trace_matches_the_committed_model_trace
//   crates/worth-home/tests/suite/quint_traces/column_spill.rs::a_long_field_and_a_long_settled_output_are_kept_until_nothing_reads_them
//   crates/worth-store/tests/suite/blob_staging.rs::an_abort_racing_an_identical_upload_leaves_the_other_blob_bit_exact
//   crates/worth-store/tests/suite/blob_staging.rs::a_lease_aborted_while_its_batch_syncs_is_not_written_back
module BlobStagingGc {
  // Whether an abort deletes the lease's chunks as well as the lease.
  const ABORT_DELETES_CHUNKS: bool
  // Whether collection honours staging leases.
  const HONOUR_LEASES: bool
  // Whether collection spares objects committed since the last checkpoint.
  const SPARE_YOUNG: bool
  const HONOUR_PINS: bool

  // `swept` is ghost: the chunks the last step deleted.
  type State = {
    present: Set[int],
    objects: Set[int],
    young: Set[int],
    refs: Set[int],
    pins: Set[int],
    leases: int -> Set[int],
    swept: Set[int],
  }

  pure val chunksOf: int -> Set[int] = Map(1 -> Set(1, 2), 2 -> Set(2, 3))
  pure val writers = Set(1, 2)

  pure val initial: State = {
    present: Set(), objects: Set(), young: Set(), refs: Set(), pins: Set(), leases: Map(1 -> Set(), 2 -> Set()),
    swept: Set(),
  }

  pure def stage(s: State, writer: int, chunk: int): State = {
    ...s,
    present: s.present.union(Set(chunk)),
    leases: s.leases.set(writer, s.leases.get(writer).union(Set(chunk))),
  }

  pure def committable(s: State, writer: int, blob: int): bool = s.leases.get(writer) == chunksOf.get(blob)

  pure def commit(s: State, writer: int, blob: int): State = {
    ...s,
    objects: s.objects.union(Set(blob)),
    young: s.young.union(Set(blob)),
    leases: s.leases.set(writer, Set()),
  }

  pure def abort(s: State, writer: int): State = {
    ...s,
    present: if (ABORT_DELETES_CHUNKS) s.present.exclude(s.leases.get(writer)) else s.present,
    leases: s.leases.set(writer, Set()),
  }

  pure def referenceable(s: State, blob: int): bool = s.young.contains(blob)

  pure def reference(s: State, blob: int): State = { ...s, refs: s.refs.union(Set(blob)) }

  pure def unreference(s: State, blob: int): State = { ...s, refs: s.refs.exclude(Set(blob)) }

  pure def checkpoint(s: State): State = { ...s, young: Set() }

  // Leases are durable records: a crash keeps them (to resume or reap) and
  // forgets only what was in memory.
  pure def crash(s: State): State = { ...s, young: Set(), pins: Set() }

  pure def reap(s: State, writer: int): State = { ...s, leases: s.leases.set(writer, Set()) }

  pure def collect(s: State): State = {
    val kept = s.objects.filter(o => s.refs.contains(o) or (HONOUR_PINS and s.pins.contains(o)) or (SPARE_YOUNG and s.young.contains(o)))
    val needed = kept.map(o => chunksOf.get(o)).flatten()
    val owed = if (HONOUR_LEASES) writers.map(w => s.leases.get(w)).flatten() else Set()
    val present = s.present.filter(c => needed.contains(c) or owed.contains(c))
    { ...s, objects: kept, present: present, swept: s.present.exclude(present) }
  }

  // Whether `op` can run; a disabled operation is not a step.
  pure def allowed(s: State, op: str, writer: int, blob: int): bool =
    if (op == "commit") committable(s, writer, blob)
    else if (op == "pin") s.objects.contains(blob)
    else if (op == "reference") referenceable(s, blob)
    else true

  /// The state after operation `op`; `swept` names what a collection deleted.
  pure def apply(s: State, op: str, writer: int, chunk: int, blob: int): State =
    val cleared = { ...s, swept: Set() }
    if (op == "stage") stage(cleared, writer, chunk)
    else if (op == "commit") commit(cleared, writer, blob)
    else if (op == "abort") abort(cleared, writer)
    else if (op == "pin") { ...cleared, pins: s.pins.union(Set(blob)) }
    else if (op == "release") { ...cleared, pins: s.pins.exclude(Set(blob)) }
    else if (op == "reference") reference(cleared, blob)
    else if (op == "unreference") unreference(cleared, blob)
    else if (op == "checkpoint") checkpoint(cleared)
    else if (op == "crash") crash(cleared)
    else if (op == "reap") reap(cleared, writer)
    else collect(cleared)

  var s: State

  action init = s' = initial

  action step = {
    nondet op = Set("stage", "commit", "abort", "reference", "unreference", "checkpoint", "crash", "reap",
      "pin", "release", "collect").oneOf()
    nondet writer = writers.oneOf()
    nondet chunk = Set(1, 2, 3).oneOf()
    nondet blob = Set(1, 2).oneOf()
    all { allowed(s, op, writer, blob), s' = apply(s, op, writer, chunk, blob) }
  }

  // Every stored object can be read whole.
  val CommittedBlobsWhole = s.objects.forall(o => chunksOf.get(o).subseteq(s.present))

  // Every blob a caller references is stored.
  val ReferencesResolve = s.refs.subseteq(s.objects)

  // Every staged chunk is there to resume from.
  val StagedChunksPresent = writers.forall(w => s.leases.get(w).subseteq(s.present))

  val ReadersResolve = s.pins.subseteq(s.objects)
  val witnessReaderAlone = s.pins.exists(b => not(s.refs.contains(b) or s.young.contains(b)))
  val Safe = ReadersResolve and CommittedBlobsWhole and ReferencesResolve and StagedChunksPresent

  // Witness: the last collection deleted chunks while a lease kept a chunk
  // no stored object names, which survived it.
  val witnessLeaseSurvivesSweep = s.swept.size() > 0 and writers.exists(w =>
    s.leases.get(w).exists(c => s.present.contains(c) and s.objects.forall(o => not(chunksOf.get(o).contains(c)))))
}

// Replays what the real store reported: each state is one public operation
// (a writer staging a chunk, committing, aborting, a reference taken or
// dropped, a checkpoint, a power loss and reopen, a reap, a collection
// pass) and what the media held after it: the chunks and objects stored and
// how many chunks each writer's lease holds.
module BlobStagingGcTrace {
  import BlobStagingGc(HONOUR_PINS = true, ABORT_DELETES_CHUNKS = false, HONOUR_LEASES = true, SPARE_YOUNG = true).*
    from "./BlobStagingGc"

  type Observation = {
    op: str, writer: int, chunk: int, blob: int,
    present: Set[int], objects: Set[int], leased: List[int],
  }

  action start = s' = initial

  action replay(o: Observation): bool = all {
    allowed(s, o.op, o.writer, o.blob),
    s' = apply(s, o.op, o.writer, o.chunk, o.blob),
  }

  def matches(o: Observation): bool = and {
    s.present == o.present,
    s.objects == o.objects,
    o.leased == [s.leases.get(1).size(), s.leases.get(2).size()],
    Safe,
  }
}

// A long field, from the transaction that writes it to the pass that deletes
// it. Blob 1 is a row's long field. Blob 2 is an output a producer settled
// that no row holds. A transaction puts the field (classified, its bytes in
// the overlay), flushes it (stored, young, pinned), logs its commit and is
// published. A checkpoint ages every blob and drops published fields from
// memory. A reader holds a snapshot and reads from it. A delete removes the
// field from the head. A sweep is cut, then deletes what the trace at its cut
// does not name, and transactions go on in between.
module ColumnSpill {
  // Whether a commit is logged only once the blobs it names are stored.
  const FLUSH_BEFORE_LOG: bool
  // Whether the trace names the long fields rows hold.
  const TRACE_ROWS: bool
  // Whether the trace names the settled outputs no row holds.
  const TRACE_SETTLED: bool
  // Whether a transaction's blobs stay pinned until it is published.
  const HOLD_UNTIL_PUBLISHED: bool
  // Whether a sweep keeps a blob pinned since its cut once the pin is gone.
  const SPARE_PINNED_SINCE: bool

  import CheckpointSpill.* from "./UnifiedCheckpoint"

  // `flushed` is the blobs of transactions flushed and not yet published.
  // `retired`, `swept` and `passed` are ghosts: what a delete took off the
  // head, what the last sweep deleted, and whether the last step was one.
  // `cut` is whether a sweep is cut and yet to delete, `live` its trace and
  // `spared` what was young or pinned at its cut or pinned since.
  type State = {
    staged: Set[int],
    stored: Set[int],
    young: Set[int],
    held: Set[int],
    flushed: Set[int],
    logged: Set[int],
    rows: Set[int],
    settled: Set[int],
    resident: Set[int],
    reading: Set[int],
    retired: Set[int],
    swept: Set[int],
    passed: bool,
    cut: bool,
    live: Set[int],
    spared: Set[int],
  }

  pure val initial: State = {
    staged: Set(), stored: Set(), young: Set(), held: Set(), flushed: Set(), logged: Set(), rows: Set(),
    settled: Set(), resident: Set(), reading: Set(), retired: Set(), swept: Set(), passed: false,
    cut: false, live: Set(), spared: Set(),
  }

  pure def one(blob: int): Set[int] = Set(blob)

  pure def shown(s: State): Set[int] = s.rows.union(s.settled)

  pure def entered(s: State, blob: int): State = {
    ...s, staged: s.staged.union(one(blob)), resident: s.resident.union(one(blob)),
  }

  pure def pin(s: State, blob: int): State = {
    ...s,
    held: s.held.union(one(blob)),
    spared: if (s.cut and SPARE_PINNED_SINCE) s.spared.union(one(blob)) else s.spared,
  }

  pure def flush(s: State, blob: int): State = {
    ...pin(s, blob),
    stored: s.stored.union(one(blob)),
    young: s.young.union(one(blob)),
    flushed: s.flushed.union(one(blob)),
  }

  // A transaction names a blob the store already has.
  pure def name(s: State, blob: int): State = {
    ...pin(entered(s, blob), blob), flushed: s.flushed.union(one(blob)),
  }

  pure def log(s: State, blob: int): State = {
    ...s, staged: s.staged.exclude(one(blob)), logged: s.logged.union(one(blob)),
  }

  pure def publish(s: State, blob: int): State = {
    ...s,
    logged: s.logged.exclude(one(blob)),
    flushed: s.flushed.exclude(one(blob)),
    held: s.held.exclude(one(blob)),
    rows: if (blob == 1) s.rows.union(one(blob)) else s.rows,
    settled: if (blob == 2) s.settled.union(one(blob)) else s.settled,
    retired: s.retired.exclude(one(blob)),
  }

  pure def checkpoint(s: State): State = {
    ...s, young: released(s.young), resident: evicted(s.resident, s.staged.union(s.logged)),
  }

  pure def delete(s: State, blob: int): State = {
    ...s,
    rows: s.rows.exclude(one(blob)),
    settled: s.settled.exclude(one(blob)),
    resident: s.resident.exclude(one(blob)),
    retired: s.retired.union(one(blob)),
  }

  // The trace: the head, what readers hold and what commits not yet
  // published name. The store adds the young and the pinned.
  pure def begin(s: State): State = {
    ...s,
    cut: true,
    live: (if (TRACE_ROWS) s.rows else Set()).union(if (TRACE_SETTLED) s.settled else Set())
      .union(s.reading).union(s.logged),
    spared: s.young.union(s.held),
  }

  pure def finish(s: State): State = {
    val spared = s.spared.union(s.held)
    val kept = s.stored.filter(blob => s.live.contains(blob) or spared.contains(blob) or s.young.contains(blob))
    {
      ...s, stored: kept, swept: s.stored.exclude(kept), passed: true,
      cut: false, live: Set(), spared: Set(),
    }
  }

  // Memory goes. A logged commit is replayed, so it is published; a
  // transaction that logged nothing is gone.
  pure def crash(s: State): State = {
    ...s,
    staged: Set(), young: Set(), held: Set(), flushed: Set(), logged: Set(), resident: Set(), reading: Set(),
    cut: false, live: Set(), spared: Set(),
    rows: s.rows.union(s.logged.intersect(one(1))),
    settled: s.settled.union(s.logged.intersect(one(2))),
  }

  pure def fresh(s: State, blob: int): bool =
    not(s.staged.union(s.logged).union(shown(s)).contains(blob))

  pure def allowed(s: State, op: str, blob: int): bool =
    if (op == "put") fresh(s, blob)
    else if (op == "name") fresh(s, blob) and s.stored.contains(blob)
    else if (op == "flush") s.staged.contains(blob)
    else if (op == "release") not(HOLD_UNTIL_PUBLISHED) and s.held.contains(blob)
    else if (op == "log") s.staged.contains(blob) and (FLUSH_BEFORE_LOG implies s.flushed.contains(blob))
    else if (op == "publish") s.logged.contains(blob)
    else if (op == "read") s.reading.contains(blob)
    else if (op == "delete") shown(s).contains(blob)
    else if (op == "finish") s.cut
    else if (Set("checkpoint", "begin", "sweep").contains(op)) not(s.cut)
    else true

  pure def apply(s: State, op: str, blob: int): State =
    val cleared = { ...s, swept: Set(), passed: false }
    if (op == "put") entered(cleared, blob)
    else if (op == "name") name(cleared, blob)
    else if (op == "flush") flush(cleared, blob)
    else if (op == "release") { ...cleared, held: s.held.exclude(one(blob)) }
    else if (op == "log") log(cleared, blob)
    else if (op == "publish") publish(cleared, blob)
    else if (op == "checkpoint") checkpoint(cleared)
    else if (op == "pin") { ...cleared, reading: shown(s) }
    else if (op == "read") { ...cleared, resident: s.resident.union(one(blob)) }
    else if (op == "unpin") { ...cleared, reading: Set() }
    else if (op == "delete") delete(cleared, blob)
    else if (op == "crash") crash(cleared)
    else if (op == "begin") begin(cleared)
    else if (op == "finish") finish(cleared)
    else finish(begin(cleared))

  var s: State

  action init = s' = initial

  action step = {
    nondet op = Set("put", "name", "flush", "release", "log", "publish", "checkpoint", "pin", "read", "unpin",
      "delete", "crash", "begin", "finish").oneOf()
    nondet blob = Set(1, 2).oneOf()
    all { allowed(s, op, blob), s' = apply(s, op, blob) }
  }

  // A logged commit names only stored blobs.
  val LoggedResolve = s.logged.subseteq(s.stored)

  // A transaction between its flush and its publication has its blobs.
  val PendingResolve = s.flushed.subseteq(s.stored)

  // Every long field a row holds can be read.
  val RowsResolve = s.rows.subseteq(s.stored)

  // So can every settled output no row holds.
  val SettledResolve = s.settled.subseteq(s.stored)

  // And everything a held snapshot reads.
  val SnapshotsResolve = s.reading.subseteq(s.stored)

  val Safe = LoggedResolve and PendingResolve and RowsResolve and SettledResolve and SnapshotsResolve

  // Witness: the last sweep deleted a blob a delete took off the head.
  val witnessReclaimed = s.swept.intersect(s.retired).size() > 0

  // Witness: a sweep spared a blob named, and published, only since its cut.
  val witnessNamedDuringSweep = and {
    s.cut, s.rows.contains(1), not(s.live.contains(1)), not(s.young.contains(1)), not(s.held.contains(1)),
  }

  // Witness: a sweep left a settled output that is old and out of memory.
  val witnessColdSettledKept = and {
    s.passed, s.settled.contains(2), s.stored.contains(2),
    not(s.young.contains(2)), not(s.resident.contains(2)),
  }
}

// Replays what a real home reported. Each state is one public operation and
// the blobs the store held after it. A home commits in one call, so a
// `commit` is the put, flush, log and publication of one transaction.
module ColumnSpillTrace {
  import ColumnSpill(FLUSH_BEFORE_LOG = true, TRACE_ROWS = true, TRACE_SETTLED = true,
    HOLD_UNTIL_PUBLISHED = true, SPARE_PINNED_SINCE = true).* from "./BlobStagingGc"

  type Observation = { op: str, blob: int, stored: Set[int] }

  pure def committed(st: State, blob: int): State =
    apply(apply(apply(apply(st, "put", blob), "flush", blob), "log", blob), "publish", blob)

  action start = s' = initial

  action replay(o: Observation): bool =
    if (o.op == "commit") all { fresh(s, o.blob), s' = committed(s, o.blob) }
    else all { allowed(s, o.op, o.blob), s' = apply(s, o.op, o.blob) }

  def matches(o: Observation): bool = s.stored == o.stored and Safe
}
