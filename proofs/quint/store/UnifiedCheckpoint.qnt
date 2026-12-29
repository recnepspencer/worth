// The one worth-store checkpoint: seal the WAL, write the page index, publish
// the manifest with one atomic replace, then delete the WAL segments wholly
// at or below the cutoff. A crash may fall between any two stages.
//
// Assumptions & Code-Path Map
//
// System guarantee: after a crash between any two checkpoint stages,
// recovery finds the page index the manifest names, the retained segments
// hold every durable record after the manifest's checkpoint, and the
// checkpoint never claims records that are not durable (`Recoverable`).
//
// Assumptions:
//   A1 Stage order seal, index, publish, delete: `Store::checkpoint`
//      (crates/worth-store/src/checkpoint.rs) calls `wal.seal`, then
//      `pages.checkpoint` (which durably writes the index), then the
//      manifest `atomic_replace`, and only then removes retired segments;
//      mutants `DeletesBeforePublishing`, `PublishesBeforeTheIndex`,
//      `PublishesUnsealed`.
//   A2 Only segments wholly at or below the cutoff retire:
//      `retirement` / `retirable` over the verified `retirable_segments`
//      kernel (crates/worth-store/src/wal/group_commit/cursor.rs,
//      crates/worth-store/src/wal/segments.rs); mutant `RetiresPastTheCutoff`.
//   A3 A segment is created durably before any frame lands in it:
//      `create_segment` (crates/worth-store/src/wal/segments.rs), called by
//      `write_round` and `seal` (crates/worth-store/src/wal/group_commit.rs). On
//      reopen, crates/worth-store/src/recovery/mod.rs::reserve syncs retained
//      segment names before publishing the recovered cut.
//   A5 A chunked record lands whole in one segment: `write_round`
//      (crates/worth-store/src/wal/group_commit.rs) rolls on the record's
//      whole wire length before its Begin chunk, so every frame of an LSN,
//      Begin through End, lands in the one segment that holds the LSN
//      (`ChunkFramesInOneSegment`, over where each frame is placed) and
//      segment first LSNs strictly increase (`LsnsInOneSegment`); mutant
//      `SplitLsnAcrossSegments` places the Begin in the old segment, rolls,
//      and places the Continue and End in the new one.
//   A4 Environment: a crash loses exactly what was not durable
//      (`committed` falls back to `durable`); `atomic_replace` is atomic.
//   A6 A published checkpoint is what makes a blob old and a long field
//      cold. The store releases the blobs committed before it only once the
//      manifest is replaced: `Store::checkpoint`
//      (crates/worth-store/src/checkpoint.rs) through
//      `BlobStore::checkpointed`. The home then reads its trees back from
//      the pages it published, so a field spilled to a blob is held as its
//      reference alone: `cold_root` (crates/worth-home/src/checkpoint.rs).
//      `CheckpointSpill` states both; `ColumnSpill` (BlobStagingGc.qnt)
//      takes its checkpoint from it.
//   Reachability: `witnessPublishedAndRetired` (a published checkpoint past
//   LSN 0 whose retired segments are deleted) is witnessed by
//   `run_quint.py witness`. Conformance: `UnifiedCheckpointTrace` replays
//   `checkpoint.itf.json`, recorded by
//   crates/worth-store/tests/suite/quint_traces/checkpoint.rs from a real
//   store, including crashes injected just before the manifest publication and
//   just after it.
//
// Modeled Rust paths:
//   crates/worth-store/src/checkpoint.rs: Store::checkpoint
//   crates/worth-store/src/wal/group_commit.rs: write_round (segment rolls),
//     seal
//   crates/worth-store/src/wal/group_commit/cursor.rs: retirement, forget
//   crates/worth-store/src/wal/segments.rs: create_segment, retirable
//   crates/worth-store/src/recovery/mod.rs: reserve
//   crates/worth-store/src/recovery/repair.rs: find_indexes (stale segments
//     and unpublished page indexes no snapshot reader shares go;
//     `UnifiedCheckpointTrace` only)
//
// Unmodeled Rust paths (outside this model's boundary):
//   the page table itself (roots, pins, page write-back, slot retirement and
//   reuse, proofs/quint/PinnedPageReuse.qnt; its abstraction,
//   PagedTreeStoreRefinement.lean); page checksums; the epoch reservation
//   (DoubleCrashRecovery.qnt); deletion failures after publication (left as
//   stale files for the next recovery); the WAL tail budget and in-memory
//   tail spills.
//
// Rust witnesses:
//   crates/worth-store/tests/suite/quint_traces.rs::blob_gc_trace_matches_the_committed_model_trace
//   crates/worth-store/tests/suite/quint_traces/checkpoint.rs::checkpoint_trace_matches_the_committed_model_trace
module UnifiedCheckpoint {
  // The checkpoint's stages, in the order they run.
  const ORDER: List[str]
  // Extra LSNs a segment may run past the cutoff and still be retired.
  const RETIRE_SLACK: int
  // Whether a chunked record's chunks may straddle a segment roll.
  const SPLIT_CHUNKS: bool

  type Segment = { index: int, first: int }
  type Manifest = { checkpoint: int, firstSegment: int, pageIndex: int }
  type Pending = { stage: int, through: int, generation: int, keep: int }
  type State = {
    committed: int,
    durable: int,
    segments: List[Segment],
    manifest: Manifest,
    indexes: Set[int],
    pending: Pending,
    // Frame placement (frames land in LSN order): `placedLo..placedHi` are
    // the LSNs with a frame in the open segment, empty while
    // `placedHi < placedLo`; `closedHi` is the highest LSN with a frame in
    // any segment that is no longer open.
    placedLo: int,
    placedHi: int,
    closedHi: int,
  }

  var s: State

  pure val idle: Pending = { stage: 0, through: 0, generation: 0, keep: 0 }

  pure val initial: State = {
    committed: 0, durable: 0, segments: [{ index: 1, first: 1 }],
    manifest: { checkpoint: 0, firstSegment: 1, pageIndex: 0 }, indexes: Set(0), pending: idle,
    placedLo: 1, placedHi: 0, closedHi: 0,
  }

  pure def last(st: State): Segment = st.segments[length(st.segments) - 1]

  pure def max(a: int, b: int): int = if (a > b) a else b
  pure def min(a: int, b: int): int = if (a < b) a else b

  // The open segment closes and a new one starting at `first` opens empty.
  pure def opened(st: State, first: int): State = {
    ...st,
    segments: st.segments.append({ index: last(st).index + 1, first: first }),
    closedHi: if (st.placedLo <= st.placedHi) max(st.closedHi, st.placedHi) else st.closedHi,
    placedLo: first, placedHi: first - 1,
  }

  // A new segment, created durably before any frame lands in it.
  pure def rolled(st: State): State =
    if (st.committed >= last(st).first) opened(st, st.committed + 1) else st

  // Frames of `lsn` land in the segment being written.
  pure def placed(st: State, lsn: int): State =
    if (st.placedHi < st.placedLo) { ...st, placedLo: lsn, placedHi: lsn } else { ...st, placedHi: lsn }

  // The next record, every frame of it in the segment being written.
  pure def appended(st: State): State = {
    val c = { ...st, committed: st.committed + 1 }
    placed(c, c.committed)
  }

  // A record wider than one frame. The real WAL rolls on its whole wire
  // length first, so Begin, Continue and End land in one segment; the
  // mutant places the Begin, rolls, and places the Continue and End in the
  // new segment, which starts at the record's own LSN.
  pure def chunked(st: State): State =
    if (SPLIT_CHUNKS) {
      val begun = appended(st)
      placed(opened(begun, begun.committed), begun.committed)
    } else appended(rolled(st))

  // A crash keeps only durable frames: the torn tail is cut.
  pure def crashed(st: State): State = {
    ...st, committed: st.durable, pending: idle,
    placedHi: min(st.placedHi, st.durable), closedHi: min(st.closedHi, st.durable),
  }

  // The first segment a checkpoint through `cutoff` keeps: every earlier one
  // holds only LSNs at or below the cutoff (plus the slack a mutant allows).
  pure def firstKept(segments: List[Segment], cutoff: int): int = {
    val retired = segments.indices().filter(i =>
      i + 1 < length(segments) and segments[i + 1].first <= cutoff + 1 + RETIRE_SLACK)
    segments[retired.size()].index
  }

  pure def stage(st: State, name: str): State =
    if (name == "seal") {
      val sealed = rolled({ ...st, durable: st.committed })
      { ...sealed, pending: { ...st.pending, keep: firstKept(sealed.segments, st.pending.through) } }
    } else if (name == "index") { ...st, indexes: st.indexes.union(Set(st.pending.generation)) }
    else if (name == "publish") {
      ...st,
      manifest: { checkpoint: st.pending.through, firstSegment: st.pending.keep,
                  pageIndex: st.pending.generation },
    }
    else { ...st, segments: st.segments.select(seg => seg.index >= st.pending.keep) }

  pure def advanced(st: State): State = {
    val staged = stage(st, ORDER[st.pending.stage - 1])
    val done = st.pending.stage == length(ORDER)
    { ...staged, pending: if (done) idle else { ...staged.pending, stage: st.pending.stage + 1 } }
  }

  action init = s' = initial

  action step = {
    nondet through = 0.to(s.committed).oneOf()
    any {
      all { s.pending.stage == 0, s' = appended(s) },
      all { s.pending.stage == 0, s' = rolled(s) },
      all { s.pending.stage == 0, s' = chunked(s) },
      all { s.pending.stage == 0, s' = { ...s, durable: s.committed } },
      all {
        s.pending.stage == 0,
        through >= s.manifest.checkpoint,
        s' = { ...s, pending: { stage: 1, through: through, generation: s.manifest.pageIndex + 1, keep: 0 } },
      },
      all { s.pending.stage > 0, s' = advanced(s) },
      s' = crashed(s),
    }
  }

  // After any crash, recovery finds the page index the manifest names, and
  // the retained segments hold every durable record after its checkpoint.
  val Recoverable = and {
    s.indexes.contains(s.manifest.pageIndex),
    s.segments.indices().exists(i =>
      s.segments[i].index == s.manifest.firstSegment and s.segments[i].first <= s.manifest.checkpoint + 1),
    s.manifest.checkpoint <= s.durable,
  }

  // Every LSN lives in exactly one segment.
  val LsnsInOneSegment = s.segments.indices().forall(i =>
    i + 1 < length(s.segments) implies s.segments[i].first < s.segments[i + 1].first)

  // Every frame of an LSN, Begin through End, lies in one segment: no LSN
  // with a frame in the open segment also has one in a closed segment.
  val ChunkFramesInOneSegment = s.placedLo <= s.placedHi implies s.closedHi < s.placedLo

  val Safe = Recoverable and LsnsInOneSegment and ChunkFramesInOneSegment

  // Witness: a checkpoint past LSN 0 was published and the segments it
  // retired are gone.
  val witnessPublishedAndRetired = and {
    s.pending.stage == 0,
    s.manifest.checkpoint >= 1,
    s.segments[0].index > 1,
    s.segments[0].index == s.manifest.firstSegment,
  }
}

// Replays what the real store reported
// (crates/worth-store/tests/suite/quint_traces/checkpoint.rs): each state is
// one public operation (a strict, memory-only or 17 MiB strict chunked
// commit, a checkpoint through `through`, a power loss and reopen, or a
// checkpoint stopped just before or just after its manifest publication
// followed by a power loss and reopen) and what the store showed after it:
// the last LSN, the WAL segments on the media, the published checkpoint, the
// page index generation on the media, and where the frames landed, walked
// from the WAL frame headers: the lowest and highest LSN with a frame in the
// open segment (`openLo`, `openHi`, both 0 when it holds none) and the
// highest LSN with a frame in an earlier segment still on the media
// (`closedHi`, 0 when none). A memory-only commit's frame may not have landed,
// so its placement is not checked.
module UnifiedCheckpointTrace {
  import UnifiedCheckpoint(ORDER = ["seal", "index", "publish", "delete"], RETIRE_SLACK = 0,
    SPLIT_CHUNKS = false).*

  type Observation = {
    op: str, through: int, committed: int, segments: List[int], checkpoint: int, pageIndex: int,
    openLo: int, openHi: int, closedHi: int,
  }

  // A commit made durable at once; it rolls first when the real WAL rolled
  // (the model's roll is an environment step the trace resolves).
  pure def strict(st: State, rolls: bool): State = {
    val r = appended(if (rolls) rolled(st) else st)
    { ...r, durable: r.committed }
  }

  pure def memory(st: State): State = appended(st)

  // A strict chunked commit: the model's chunked record, made durable.
  pure def wide(st: State): State = {
    val r = chunked(st)
    { ...r, durable: r.committed }
  }

  pure def begun(st: State, through: int): State =
    { ...st, pending: { stage: 1, through: through, generation: st.manifest.pageIndex + 1, keep: 0 } }

  pure def staged(st: State, n: int): State = 1.to(n).fold(st, (acc, _) => advanced(acc))

  // A power loss, then recovery, which removes the segments the manifest
  // retired but a crash left on the media (`recover`'s stale removal).
  pure def reopened(st: State): State = {
    val down = crashed(st)
    { ...down, segments: down.segments.select(seg => seg.index >= down.manifest.firstSegment) }
  }

  action start = s' = initial

  action replay(o: Observation): bool = {
    val checkpointing = o.op == "checkpoint" or o.op == "crashBeforePublish" or o.op == "crashAfterPublish"
    all {
      checkpointing implies (o.through >= s.manifest.checkpoint and o.through <= s.committed),
      s' =
        if (o.op == "strict") strict(s, length(o.segments) > length(s.segments))
        else if (o.op == "memory") memory(s)
        else if (o.op == "chunked") wide(s)
        else if (o.op == "checkpoint") staged(begun(s, o.through), length(ORDER))
        else if (o.op == "crashBeforePublish") reopened(staged(begun(s, o.through), 2))
        else if (o.op == "crashAfterPublish") reopened(staged(begun(s, o.through), 3))
        else reopened(s),
    }
  }

  def matches(o: Observation): bool = and {
    s.committed == o.committed,
    s.segments.foldl([], (found, seg) => found.append(seg.index)) == o.segments,
    s.manifest.checkpoint == o.checkpoint,
    s.manifest.pageIndex == o.pageIndex,
    o.op != "memory" implies and {
      if (o.openLo == 0) s.placedHi < s.placedLo
      else s.placedLo == o.openLo and s.placedHi == o.openHi,
      o.closedHi == (if (length(s.segments) > 1) s.closedHi else 0),
    },
    Safe,
  }
}

// What a published checkpoint leaves of the blobs committed before it and of
// the long fields held in memory (A6 above).
module CheckpointSpill {
  /// The blobs still too new for a trace to cover: none.
  pure def released(young: Set[int]): Set[int] = young.filter(blob => false)

  /// The long fields whose bytes stay in memory: those of transactions the
  /// checkpoint did not publish.
  pure def evicted(resident: Set[int], unpublished: Set[int]): Set[int] = resident.intersect(unpublished)
}
