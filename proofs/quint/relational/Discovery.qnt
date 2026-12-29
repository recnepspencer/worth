// Assumptions & Code-Path Map
// discovered_footprint_settlement_equals_fresh checks the two predicates
// of a rank-three reader, a preview competing with a move, and cold reopen.
// Bound 4. One visible partition, ranks and labels equal. The first wave
// reads before insertion. The second predicate still misses on the rerun.
// crates/worth-relational/src/derived/wave/dag/honesty.rs Discoveries::record
// checks strict rank (NoGuard). crates/worth-relational/src/commit/settle/dag.rs Publication::drain
// reissues the reader after the writer. crates/worth-relational/src/schema/producer_reads/rank.rs
// DerivedReads::read_partition retains misses (LostEmpty). crates/worth-relational/src/commit/settle/reads.rs
// fence_reads and the host Session::publish_preview prevent stale release
// (StalePreview). The environment supplies an intact checkpoint and WAL.
// Output and calls are observed in crates/worth-query-host/tests/suite/settlement_indexes/footprint/discovery.rs.
// Unmodeled: media failures, disclosure, names, exact intervals and threads.
//
// ITF trace discovery.itf.json
// ITF trace refusal.itf.json
// Rust witnesses:
//   crates/worth-query-host/tests/suite/settlement_indexes/footprint/discovery.rs::discovered_footprint_settlement_equals_fresh
//   crates/worth-query-host/tests/suite/settlement_indexes/footprint/discovery/refusal.rs::deferred_attempts_match_the_prefix_trace
module Discovery {
  const defect: str
  type St = { pc: int, writer: int, edge: bool, watched: bool, moved: bool,
              stored: int, answer: int, runs: int, stale: int }
  pure val initial: St = { pc: 0, writer: 0, edge: false, watched: false,
    moved: false, stored: 0, answer: 0, runs: 0, stale: 0 }
  pure def advance(s: St, writer: int, move: bool): St = {
    val legal = writer < 3 or defect == "guard"
    val retry = s.watched and move
    val value = if (retry) s.stored + 2 else s.stored
    if (s.pc == 0)
      { ...s, pc: if (legal) 1 else 5, writer: writer, edge: legal,
        stored: if (legal) 3 + writer else 0, watched: legal and defect != "empty",
        answer: if (legal) 3 + writer else 0, runs: if (legal) 2 else 1 }
    else if (s.pc == 1)
      { ...s, pc: 2, answer: s.stored + 1, runs: 2 }
    else if (s.pc == 2) {
      val denied = move and defect != "fence"
      val landed = if (denied) value else s.answer
      { ...s, pc: 3, moved: move, stored: landed, answer: landed,
        stale: if (denied) 1 else 0, runs: if (retry) 2 else 0 }
    }
    else if (s.pc == 3) { ...s, pc: 4, answer: s.stored, runs: 0 }
    else s
  }
  pure def safe(s: St): bool = and {
    s.pc == 0 or s.edge == (s.writer < 3),
    s.pc != 5 or s.stored == 0,
    s.pc < 1 or s.pc > 4 or
      s.stored == 3 + s.writer + (if (s.moved) 2 else if (s.pc >= 3) 1 else 0),
    s.pc != 4 or (s.runs == 0 and s.answer == s.stored)
  }
  var state: St
  action init = state' = initial
  action step = {
    nondet writer = 1.to(4).oneOf()
    nondet move = Bool.oneOf()
    state' = advance(state, writer, move)
  }
  val discovered_footprint_settlement_equals_fresh = safe(state)
  val Safe = discovered_footprint_settlement_equals_fresh
  val witnessReopen = state.pc == 4 and state.moved and state.stale == 1 and state.answer == 6
  val witnessBackEdge = state.pc == 5 and state.writer == 4
}
module Discover { import Discovery(defect = "").* }
module NoGuard { import Discovery(defect = "guard").* }
module LostEmpty { import Discovery(defect = "empty").* }
module StalePreview { import Discovery(defect = "fence").* }

module DiscoveryTrace {
  import Discovery(defect = "") as M
  type Observation = { answer: int, runs: int, stale: int }
  var model: M::St
  action start = model' = M::initial
  action init = start
  action step = model' = model
  action replay(o: Observation): bool = all {
    model.pc < 4,
    model' = M::advance(model,1,true)
  }
  def matches(o: Observation): bool = and {
    M::safe(model), model.answer == o.answer, model.runs == o.runs, model.stale == o.stale
  }
}

// Assumptions & Code-Path Map
// Bound 4. In one visible partition rank 1 emits at 50. Rank 2 needs
// rank 1 (hinted or blocked on a tracked node) and emits at 20 or 30.
// Rank 3 refuses if both 10 and 20 miss. Zero encodes a final refusal.
// crates/worth-relational/src/commit/settle/publish.rs Publication::publish
// isolates the attempt. crates/worth-relational/src/commit/settle/dag/prefix.rs
// Publication::wait_for_prefix orders the retry behind rank 2. EarlyRefusal
// skips that wait in crates/worth-relational/src/commit/settle/dag.rs.
// Trace from crates/worth-query-host/tests/suite/settlement_indexes/footprint/discovery/refusal.rs.
// Each observation covers a whole independent edit. No crashes or rebase.
module PendingWriter {
  const early: bool
  type Attempt = { hinted: bool, hit: bool, pending: bool, refused: bool,
                   done: bool, answer: int, writerRuns: int, readerRuns: int }
  pure def begin(hinted: bool, hit: bool): Attempt = {
    hinted: hinted, hit: hit, pending: true, refused: false,
    done: false, answer: 0, writerRuns: 0, readerRuns: 0
  }
  pure def advance(s: Attempt): Attempt = {
    if (s.done) s
    else if (s.readerRuns == 0)
      { ...s, refused: true, readerRuns: 1, writerRuns: if (s.hinted) 0 else 1 }
    else if (s.pending)
      if (early and s.refused) { ...s, done: true }
      else { ...s, pending: false, writerRuns: s.writerRuns + 1 }
    else
      { ...s, done: true, refused: not(s.hit), readerRuns: s.readerRuns + 1,
        answer: if (s.hit) 3 + 2 else 0 }
  }
  pure def fresh(s: Attempt): bool = not(s.done) or and {
    s.refused == not(s.hit), s.answer == (if (s.hit) 5 else 0)
  }
  pure def safe(s: Attempt): bool = fresh(s) and not(s.done and s.pending)
  var state: Attempt
  action init = {
    nondet hinted = Bool.oneOf()
    nondet hit = Bool.oneOf()
    state' = begin(hinted, hit)
  }
  action step = state' = advance(state)
  val Fresh = fresh(state)
  val Safe = safe(state)
  val witnessHint = state.done and state.hinted and state.answer == 5
  val witnessWait = state.done and not(state.hinted) and state.answer == 5
  val witnessMiss = state.done and state.refused and not(state.pending)
}
module DeferredRefusal { import PendingWriter(early = false).* }
module EarlyRefusal { import PendingWriter(early = true).* }

module RefusalTrace {
  import PendingWriter(early = false) as M
  type Observation = { answer: int, writerRuns: int, readerRuns: int }
  var model: M::Attempt
  var index: int
  action start = all { model' = M::begin(true, true), index' = 0 }
  action init = start
  action step = all { model' = model, index' = index }
  action replay(o: Observation): bool = all {
    index < 4,
    index' = index + 1,
    model' = M::advance(M::advance(M::advance(M::begin(index % 2 == 0, index < 2))))
  }
  def matches(o: Observation): bool = and {
    M::safe(model), model.done, model.answer == o.answer,
    model.writerRuns == o.writerRuns, model.readerRuns == o.readerRuns
  }
}
