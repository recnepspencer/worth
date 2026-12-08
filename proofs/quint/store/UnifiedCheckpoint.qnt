// The one worth-store checkpoint: seal the WAL, write the page index, publish
// the manifest with one atomic replace, then delete the WAL segments wholly
// at or below the cutoff. A crash may fall between any two stages.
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
}
