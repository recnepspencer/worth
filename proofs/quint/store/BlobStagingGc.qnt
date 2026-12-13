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
//      `BlobStore::reclaim_within_budget` (crates/worth-store/src/blob/gc.rs);
//      mutant `IgnoresLeases`.
//   A3 Collection spares every blob committed since the last checkpoint:
//      `state.young` checked in `reclaim_within_budget`, filled by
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
//      crates/worth-store/src/blob/gc.rs includes pins in live_keys. Mutant
//      IgnoresReaders, witness witnessReaderAlone. Model first open and last close
//      per object.
//   A6 Environment: callers pass as `live` every blob they reference, and
//      reference only blobs committed since the last checkpoint (the model's
//      `reference` guard); two writers, three chunks, two blobs.
//   Reachability: `witnessLeaseSurvivesSweep` (a sweep that deletes chunks
//   while a lease holds a chunk no object needs) is witnessed by
//   `run_quint.py witness`. Conformance: `BlobStagingGcTrace` replays
//   `blob_gc.itf.json`, recorded by
//   crates/worth-store/tests/suite/quint_traces.rs from a real store on a crashing
//   `RamDisk`.
//
// Modeled Rust paths:
//   crates/worth-store/src/blob/store.rs: BlobStore::writer, resume,
//     abort_staged
//   crates/worth-store/src/blob/read.rs: BlobStore::contains
//   crates/worth-store/src/blob/writer.rs: BlobWriter::push (flush),
//     commit, abort
//   crates/worth-store/src/blob/recover.rs: BlobStore::scan, and
//     crates/worth-store/src/blob/index_file.rs: load (index recovery)
//   crates/worth-store/src/blob/gc.rs: BlobStore::reclaim_within_budget
//     with `ReclaimLimits::UNBOUNDED`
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
