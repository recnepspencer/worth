// Assumptions & Code-Path Map
// System guarantee. Safe compares cached membership and downstream value with
// fresh evaluation and checks refusal and sibling silence after each step.
// Modeled Rust paths and assumptions.
// * crates/worth-relational/src/schema/producer_reads/rank/predecessor.rs
//   DerivedReads::predecessor sees the authored diamond from ranks 4 to 2
//   and 3. The environment fixes that graph and a single disclosure owner.
//   crates/worth-relational/src/constraints/laws.rs check_added_edge refuses
//   the edge from 1 to 5 because 5 already reaches 1 (PermitBackEdge).
// * crates/worth-relational/src/indexes/settlement.rs RowRegion::select and
//   crates/worth-relational/src/regions.rs in_reach and crosses
//   restrict hits and wakes to root 2 (BothArms, WakeSibling). Both images
//   of its closed span must be tested (LoseArrival, LoseDeparture).
// * crates/worth-query-open/tests/suite/branching_document/conformance.rs records the
//   visible results, whether the join ran and the refusal. Input operations
//   select transitions. Witnesses cover overlap, retraction, return and refusal.
// Unmodeled Rust paths. Physical indexes, name lineage, grants, IO, order
// inside settlement and merge. Each step is one atomic candidate.
//
// ITF trace predecessor.itf.json
// Rust witnesses:
//   crates/worth-query-open/tests/suite/branching_document/conformance.rs::scoped_wakes_and_refusal_match_quint_trace
module Predecessor {
  const defect: str
  type St = { op: int, a: int, b: int, result: int, last: int, ran: int, refused: int }
  pure val initial: St = { op: 0, a: 12, b: 12, result: 0, last: 0, ran: 0, refused: 0 }
  pure def hit(x: int): bool = x <= 5 and 5 <= x + 2
  // 1 seed, 2 move B, 3 move A away, 4 restore A, 5 try the back edge.
  pure def change(s: St, op: int): St = {
    val a = if (op == 1 or op == 4) 4 else if (op == 3) 12 else s.a
    val b = if (op == 1) 4 else if (op == 2) 12 else s.b
    val leaves = hit(s.a) and not(hit(a)) and defect != "departure"
    val enters = not(hit(s.a)) and hit(a) and defect != "arrival"
    val wake = op == 1 or leaves or enters or (op == 2 and defect == "wake")
    val selected = (if (hit(a)) 6 else 0) + (if (hit(b) and defect == "both") 3 else 0)
    val result = if (wake) selected else s.result
    { op: op, a: a, b: b, result: result, last: result + 1, ran: if (wake) 1 else 0,
      refused: if (op == 5 and defect != "cycle") 1 else 0 }
  }
  pure def safe(s: St): bool = s.op == 0 or and {
    s.result == (if (s.a == 4) 6 else 0), s.last == s.result + 1,
    s.refused == (if (s.op == 5) 1 else 0), s.op != 2 or s.ran == 0
  }
  var state: St
  action init = state' = initial
  action step = {
    nondet op = Set(2,3,4,5).oneOf()
    state' = change(state, if (state.op == 0) 1 else op)
  }
  val Safe = safe(state)
  val witnessOverlap = state.a == 4 and state.b == 4 and state.result == 6
  val witnessRetraction = state.op == 3 and state.ran == 1 and state.result == 0
  val witnessReturn = state.op == 4 and state.ran == 1 and state.result == 6
  val witnessRefusal = state.op == 5 and state.refused == 1
}
module ScopedReads { import Predecessor(defect = "").* }
module BothArms { import Predecessor(defect = "both").* }
module WakeSibling { import Predecessor(defect = "wake").* }
module LoseArrival { import Predecessor(defect = "arrival").* }
module LoseDeparture { import Predecessor(defect = "departure").* }
module PermitBackEdge { import Predecessor(defect = "cycle").* }
module PredecessorTrace {
  import Predecessor(defect = "") as M
  type Observation = { op: int, result: int, last: int, ran: int, refused: int }
  var model: M::St
  action start = model' = M::initial
  action init = start
  action step = model' = model
  action replay(o: Observation): bool = all {
    if (model.op == 0) o.op == 1 else Set(2,3,4,5).contains(o.op),
    model' = M::change(model, o.op)
  }
  def matches(o: Observation): bool = and {
    M::safe(model), model.op == o.op, model.result == o.result,
    model.last == o.last, model.ran == o.ran, model.refused == o.refused
  }
}
