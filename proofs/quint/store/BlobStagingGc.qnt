// Content-addressed blob staging and collection in worth-store.
//
// Blob 1 is chunks {1, 2}; blob 2 is chunks {2, 3}, so the blobs share a
// chunk. Writers stage chunks under durable leases (a chunk is stored once,
// whoever stages it), commit objects, abort, crash and resume. A caller
// references a blob it committed before the next checkpoint; collection
// deletes objects outside the references that are older than the last
// checkpoint, and chunks no kept object names and no lease holds.
module BlobStagingGc {
  // Whether an abort deletes the lease's chunks as well as the lease.
  const ABORT_DELETES_CHUNKS: bool
  // Whether collection honours staging leases.
  const HONOUR_LEASES: bool
  // Whether collection spares objects committed since the last checkpoint.
  const SPARE_YOUNG: bool

  type State = {
    present: Set[int],
    objects: Set[int],
    young: Set[int],
    refs: Set[int],
    leases: int -> Set[int],
  }

  pure val chunksOf: int -> Set[int] = Map(1 -> Set(1, 2), 2 -> Set(2, 3))
  pure val writers = Set(1, 2)

  var s: State

  action init = s' = {
    present: Set(), objects: Set(), young: Set(), refs: Set(), leases: Map(1 -> Set(), 2 -> Set()),
  }

  action stage(writer: int, chunk: int): bool = s' = {
    ...s,
    present: s.present.union(Set(chunk)),
    leases: s.leases.set(writer, s.leases.get(writer).union(Set(chunk))),
  }

  action commit(writer: int, blob: int): bool = all {
    s.leases.get(writer) == chunksOf.get(blob),
    s' = {
      ...s,
      objects: s.objects.union(Set(blob)),
      young: s.young.union(Set(blob)),
      leases: s.leases.set(writer, Set()),
    },
  }

  action abort(writer: int): bool = s' = {
    ...s,
    present: if (ABORT_DELETES_CHUNKS) s.present.exclude(s.leases.get(writer)) else s.present,
    leases: s.leases.set(writer, Set()),
  }

  action reference(blob: int): bool = all { s.young.contains(blob), s' = { ...s, refs: s.refs.union(Set(blob)) } }

  action unreference(blob: int): bool = s' = { ...s, refs: s.refs.exclude(Set(blob)) }

  action checkpoint = s' = { ...s, young: Set() }

  // Leases are durable records: a crash keeps them (to resume or reap) and
  // forgets only what was in memory.
  action crash = s' = { ...s, young: Set() }

  action reap(writer: int): bool = s' = { ...s, leases: s.leases.set(writer, Set()) }

  action collect = {
    val kept = s.objects.filter(o => s.refs.contains(o) or (SPARE_YOUNG and s.young.contains(o)))
    val needed = kept.map(o => chunksOf.get(o)).flatten()
    val owed = if (HONOUR_LEASES) writers.map(w => s.leases.get(w)).flatten() else Set()
    s' = { ...s, objects: kept, present: s.present.filter(c => needed.contains(c) or owed.contains(c)) }
  }

  action step = {
    nondet writer = writers.oneOf()
    nondet chunk = Set(1, 2, 3).oneOf()
    nondet blob = Set(1, 2).oneOf()
    any {
      stage(writer, chunk),
      commit(writer, blob),
      abort(writer),
      reference(blob),
      unreference(blob),
      checkpoint,
      crash,
      reap(writer),
      collect,
    }
  }

  // Every stored object can be read whole.
  val CommittedBlobsWhole = s.objects.forall(o => chunksOf.get(o).subseteq(s.present))

  // Every blob a caller references is stored.
  val ReferencesResolve = s.refs.subseteq(s.objects)

  // Every staged chunk is there to resume from.
  val StagedChunksPresent = writers.forall(w => s.leases.get(w).subseteq(s.present))

  val Safe = CommittedBlobsWhole and ReferencesResolve and StagedChunksPresent
}
