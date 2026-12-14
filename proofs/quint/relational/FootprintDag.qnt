// Assumptions & Code-Path Map
// System guarantee Safe checks two-wave serial values, readiness and
// refusal before visibility. Bounded to three steps (plan and two waves).
// Modeled Rust paths under crates/worth-relational/src
// crates/worth-relational/src/derived/wave/dag/overlap.rs connect, intersections and crates/worth-relational/src/derived/wave/dag.rs
// Dag::edge order a dirty pair by overlap or named input (MissingOverlap).
// crates/worth-relational/src/commit/settle/dag.rs Publication::drain and Frontier::enqueue reject a
// pending producer read or a re-mark from crates/worth-relational/src/derived/advance.rs commit_phase
// (UncheckedReader). Dag::release enables the second wave.
// Assumptions from the environment: one partition, six independent
// producers returning their ranks, rank seven reads rank one if hit.
// Declared collision, explicit reference and actual read are independent.
// Ghost width records the first dispatch. witnessConcurrent and
// witnessRefusal exercise both paths. Trace fixes the honest collision.
// crates/worth-relational/src/derived/wave/dag/honesty.rs DerivedState::verify_footprints
// checks reads across stages. FootprintIndex::plan follows forward reachable
// clean postings. BridgeGrowth models a dirty pair separated by a clean
// producer that wakes on publication. LostBridge runs its dependent early.
// Unmodeled Rust paths include spatial encoding, schema binding, row
// identities, disclosure, cancellation and storage codecs.
module FootprintDag {
  const defect: str
  type St = { pc: int, overlap: bool, named: bool, hit: bool, edge: bool,
    refused: bool, waves: int, width: int, calls: int, retries: int, last: int }
  pure val initial: St = { pc: 0, overlap: false, named: false, hit: false, edge: false,
    refused: false, waves: 0, width: 0, calls: 0, retries: 0, last: 0 }
  pure def plan(box: bool, ref: bool, reads: bool): St =
    { ...initial, pc: 1, overlap: box, named: ref, hit: reads,
      edge: (box and defect != "omit") or ref }
  pure def first(s: St): St = {
    val width = if (s.edge) 6 else 7
    val bad = s.hit and not(s.edge) and defect != "unchecked"
    { ...s, pc: if (s.edge) 2 else 3, width: width, waves: 1,
      refused: bad, calls: width, last: if (s.edge or bad) 0 else 7 }
  }
  pure def nextWave(s: St): St =
    if (s.pc == 1) first(s)
    else if (s.pc == 2) { ...s, pc: 3, calls: s.calls + 1, waves: s.waves + 1,
      last: if (s.hit) 7 + 1 else 7 }
    else s
  pure def safe(s: St): bool = and {
    s.pc < 2 or s.width == (if (s.overlap or s.named) 6 else 7),
    s.pc < 2 or s.refused == (s.hit and not(s.overlap or s.named)),
    s.pc != 2 or (s.last == 0 and s.calls == 6),
    s.pc != 3 or (s.calls == 7 and s.retries == 0 and
      s.last == (if (s.refused) 0 else if (s.hit) 8 else 7))
  }
  var state: St
  action init = state' = initial
  action step = {
    nondet box = Bool.oneOf()
    nondet ref = Bool.oneOf()
    nondet reads = Bool.oneOf()
    state' = if (state.pc == 0) plan(box, ref, reads) else nextWave(state)
  }
  val Safe = safe(state)
  val witnessConcurrent = state.pc == 3 and state.overlap and state.hit and not(state.named)
    and state.width == 6 and state.waves == 2 and state.retries == 0 and state.last == 8
  val witnessRefusal = state.pc == 3 and state.refused and state.last == 0
}
module DirtyWaves { import FootprintDag(defect = "").* }
module MissingOverlap { import FootprintDag(defect = "omit").* }
module UncheckedReader { import FootprintDag(defect = "unchecked").* }
module BridgeGrowth {
  const bridge: bool
  // All three start at zero. Only the two ends need work initially.
  // The middle reader becomes dirty only on an actual change of the first.
  var firstDone: bool
  var middleDirty: bool
  var middle: int
  var result: int
  action init = all { firstDone' = false, middleDirty' = false, middle' = 0, result' = 0 }
  action step = all {
    firstDone' = true,
    middleDirty' = not(firstDone),
    middle' = if (middleDirty) 2 else middle,
    result' = if (result == 0 and (not(bridge) or (firstDone and not(middleDirty))))
                middle + 1 else result
  }
  val Safe = result == 0 or (middle == 2 and result == 3)
  val witnessGrowth = firstDone and middleDirty and result == 0
  val witnessSettled = result == 3
}
module GrowingFrontier { import BridgeGrowth(bridge = true).* }
module LostBridge { import BridgeGrowth(bridge = false).* }
module FootprintTrace {
  import FootprintDag(defect = "") as M
  type Observation = { waves: int, width: int, calls: int, retries: int, last: int,
    refused: int, layered: int }
  pure def finish(cells: int): int = 2 * ((cells + 3) + (cells + 4))
  var model: M::St
  action start = model' = M::initial
  action init = start
  action step = model' = model
  action replay(o: Observation): bool = all {
    model.pc == 0,
    model' = M::nextWave(M::first(M::plan(true, false, true)))
  }
  def matches(o: Observation): bool = and {
    M::safe(model), model.pc == 3, model.waves == o.waves, model.width == o.width,
    model.calls == o.calls, model.retries == o.retries, model.last == o.last,
    M::first(M::plan(false, false, true)).refused == (o.refused == 1),
    finish(1) == o.layered,
  }
}
