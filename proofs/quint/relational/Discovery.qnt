// Assumptions & Code-Path Map
// discovered_footprint_settlement_equals_fresh checks the two predicates
// of a rank-three reader, a preview competing with a move, and cold reopen.
// Bound 4. One visible partition, ranks and labels equal. The first wave
// reads before insertion. The second predicate still misses on the rerun.
// crates/worth-relational/src/derived/wave/dag/honesty.rs Discoveries::record
// checks strict rank (NoGuard). crates/worth-relational/src/commit/settle/dag.rs Publication::drain
// reissues the reader after the writer. crates/worth-relational/src/derived/subscriptions.rs
// Subscriptions::replace retains misses (LostEmpty). crates/worth-relational/src/commit/settle/reads.rs
// fence_reads and the host Session::publish_preview prevent stale release
// (StalePreview). The environment supplies an intact checkpoint and WAL.
// Output and calls are observed in crates/worth-query-host/tests/suite/settlement_indexes/footprint/discovery.rs.
// Unmodeled: media failures, disclosure, names, exact intervals and threads.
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
