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
//   A4 Environment: a crash loses exactly what was not durable
//      (`committed` falls back to `durable`); `atomic_replace` is atomic.
//   Reachability: `witnessPublishedAndRetired` (a published checkpoint past
//   LSN 0 whose retired segments are deleted) is witnessed by
//   `run_quint.py witness`. Conformance: `UnifiedCheckpointTrace` replays
//   `checkpoint.itf.json`, recorded by
//   crates/worth-store/tests/suite/quint_traces.rs from a real store, including
//   crashes injected just before the manifest publication and just after it.
//
// Modeled Rust paths:
//   crates/worth-store/src/checkpoint.rs: Store::checkpoint
//   crates/worth-store/src/wal/group_commit.rs: write_round (segment rolls),
//     seal
//   crates/worth-store/src/wal/group_commit/cursor.rs: retirement, forget
//   crates/worth-store/src/wal/segments.rs: create_segment, retirable
//   crates/worth-store/src/recovery/mod.rs: reserve,
//     remove_unpublished_indexes (stale segments and unpublished page indexes
//     go; `UnifiedCheckpointTrace` only)
//
// Unmodeled Rust paths (outside this model's boundary):
//   the page table itself (roots, page write-back, slot retirement and
//   reuse in crates/worth-store/src/pages/**, PagedTreeStoreRefinement.lean);
//   pinned roots; frame contents and checksums; the epoch reservation
//   (DoubleCrashRecovery.qnt); deletion failures after publication (left as
//   stale files for the next recovery); the WAL tail budget and in-memory
//   tail spills.
module UnifiedCheckpoint {
  // The checkpoint's stages, in the order they run.
  const ORDER: List[str]
  // Extra LSNs a segment may run past the cutoff and still be retired.
  const RETIRE_SLACK: int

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
  }

  var s: State

  pure val idle: Pending = { stage: 0, through: 0, generation: 0, keep: 0 }

  pure val initial: State = {
    committed: 0, durable: 0, segments: [{ index: 1, first: 1 }],
    manifest: { checkpoint: 0, firstSegment: 1, pageIndex: 0 }, indexes: Set(0), pending: idle,
  }

  pure def last(st: State): Segment = st.segments[length(st.segments) - 1]

  // A new segment, created durably before any frame lands in it.
  pure def rolled(st: State): State =
    if (st.committed >= last(st).first)
      { ...st, segments: st.segments.append({ index: last(st).index + 1, first: st.committed + 1 }) }
    else st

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
      all { s.pending.stage == 0, s' = { ...s, committed: s.committed + 1 } },
      all { s.pending.stage == 0, s' = rolled(s) },
      all { s.pending.stage == 0, s' = { ...s, durable: s.committed } },
      all {
        s.pending.stage == 0,
        through >= s.manifest.checkpoint,
        s' = { ...s, pending: { stage: 1, through: through, generation: s.manifest.pageIndex + 1, keep: 0 } },
      },
      all { s.pending.stage > 0, s' = advanced(s) },
      s' = { ...s, committed: s.durable, pending: idle },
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

  // Witness: a checkpoint past LSN 0 was published and the segments it
  // retired are gone.
  val witnessPublishedAndRetired = and {
    s.pending.stage == 0,
    s.manifest.checkpoint >= 1,
    s.segments[0].index > 1,
    s.segments[0].index == s.manifest.firstSegment,
  }
}

// Replays what the real store reported: each state is one public operation
// (a strict or memory-only commit, a checkpoint through `through`, a power
// loss and reopen, or a checkpoint stopped just before or just after its
// manifest publication followed by a power loss and reopen) and what the
// store showed after it: the last LSN, the WAL segments on the media, the
// published checkpoint and the page index generation on the media.
module UnifiedCheckpointTrace {
  import UnifiedCheckpoint(ORDER = ["seal", "index", "publish", "delete"], RETIRE_SLACK = 0).*

  type Observation = {
    op: str, through: int, committed: int, segments: List[int], checkpoint: int, pageIndex: int,
  }

  // A commit made durable at once; it rolls first when the real WAL rolled
  // (the model's roll is an environment step the trace resolves).
  pure def strict(st: State, rolls: bool): State = {
    val r = if (rolls) rolled(st) else st
    { ...r, committed: r.committed + 1, durable: r.committed + 1 }
  }

  pure def memory(st: State): State = { ...st, committed: st.committed + 1 }

  pure def begun(st: State, through: int): State =
    { ...st, pending: { stage: 1, through: through, generation: st.manifest.pageIndex + 1, keep: 0 } }

  pure def staged(st: State, n: int): State = 1.to(n).fold(st, (acc, _) => advanced(acc))

  // A power loss, then recovery, which removes the segments the manifest
  // retired but a crash left on the media (`recover`'s stale removal).
  pure def reopened(st: State): State = {
    val crashed = { ...st, committed: st.durable, pending: idle }
    { ...crashed, segments: crashed.segments.select(seg => seg.index >= crashed.manifest.firstSegment) }
  }

  action start = s' = initial

  action replay(o: Observation): bool = {
    val checkpointing = o.op == "checkpoint" or o.op == "crashBeforePublish" or o.op == "crashAfterPublish"
    all {
      checkpointing implies (o.through >= s.manifest.checkpoint and o.through <= s.committed),
      s' =
        if (o.op == "strict") strict(s, length(o.segments) > length(s.segments))
        else if (o.op == "memory") memory(s)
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
    Recoverable,
  }
}
