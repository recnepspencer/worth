// Assumptions & Code-Path Map
// System guarantee Safe compares both committed boundaries to a serial fold
// and checks isolation at each intermediate step. Two ranks after stock, one
// potential intersection, six steps through convergence. Ghost peak records
// simultaneously active kernels. The Rust trace measures real overlap.
// Modeled Rust paths under crates/worth-relational/src, with guarding mutants
//   crates/worth-relational/src/commit/settle/ready/window.rs OrderedReady::speculation_window
//   and crates/worth-exec/src/ordered.rs Work::speculate_ordered_waves
//   schedule ready ranks in order (RunsDeferred).
//   crates/worth-relational/src/commit/tx/open.rs Tx::settlement_overlay and crates/worth-relational/src/commit/settle/speculate.rs
//   evaluate_chain give each kernel just its own plan and settled stock
//   (LeakedOverlay). Publication::speculate_undeclared and apply_chain preserve the
//   waiting suffix through child preemption (DiscardOnRescan).
//   crates/worth-relational/src/commit/settle/speculate/stage.rs translate_stage, rebind_stage and accept_stage
//   recheck the kernel's own probe after the other boundary (TrustPlan).
//   crates/worth-relational/src/commit/settle/publish.rs Publication::publish and crates/worth-relational/src/commit/emissions.rs materialize publish only in
//   frontier order. EarlyBoundary reverses that visibility.
// Assumptions from the environment are deterministic callbacks, all graph
// checks passing, distinct subjects and one stock value of 1 in each box.
// Unmodeled paths include graph rebinding, clock expiry, policy and naming
// failures, crash recovery and the internal tree. Support copies the kernel.
// Trace inputs choose independent disjoint/intersecting commits on fresh stock.
// All outputs including counts are checked against the same transitions.
//
// ITF trace speculative_waves.itf.json
// Rust witnesses:
//   crates/worth-relational/tests/suite/producer_fences/ranked_waves/chains/formal_vectors.rs::published_boundaries_and_retained_work_match_the_verified_runs
module SpeculativeWaves {
  const defect: str
  type St = { pc: int, collision: bool, deferred: bool, width: int, peak: int,
    planA: int, planB: int, a: int, b: int, seen: int, cached: bool,
    left: int, right: int, accepted: int, rejected: int, retained: int, calls: int }
  pure val initial: St = { pc: 0, collision: false, deferred: false, width: 0,
    peak: 0, planA: 0, planB: 0, a: 0, b: 0, seen: 0, cached: false,
    left: 0, right: 0, accepted: 0, rejected: 0, retained: 0, calls: 0 }
  pure def position(hit: bool): int = if (hit) 20 else 30
  pure def probe(hit: bool, boundary: int): int = 1 + (if (hit) boundary else 0)

  pure def plans(hit: bool, wait: bool): St = {
    val ready = not(wait) or defect == "eager"
    { ...initial, pc: 1, collision: hit, deferred: wait, planA: 20,
      planB: if (ready) position(hit) else 0, width: if (ready) 2 else 1 }
  }
  pure def speculate_multi_stage(s: St): St = {
    val first = s.planA + 1
    val read = probe(s.collision, if (defect == "leak") first else s.left)
    { ...s, pc: 2, a: first, peak: s.width, cached: s.width == 2,
      seen: read, b: if (s.width == 2) s.planB + read else 0, calls: s.width - 1,
      right: if (defect == "early") s.planB + read else 0 }
  }
  // Accept the first plan. Its new child preempts the second plan.
  pure def rescan_retain(s: St): St =
    { ...s, pc: 3, cached: s.cached and defect != "discard",
      accepted: if (s.cached) 1 else 0 }
  // Commit the first kernel, support and boundary, then the second plan.
  pure def accept_in_order(s: St): St =
    { ...s, pc: 4, left: s.a, planB: position(s.collision),
      accepted: s.accepted + (if (s.cached) 4 else 0), retained: if (s.cached) 1 else 0 }
  pure def reject_on_conflict(s: St): St = {
    val actual = probe(s.collision, s.left)
    val reuse = s.cached and (s.seen == actual or defect == "plan")
    { ...s, pc: 5, b: if (reuse) s.b else s.planB + actual,
      accepted: s.accepted + (if (reuse) 3 else 0),
      rejected: if (s.cached and not(reuse)) 3 else 0,
      retained: s.retained + (if (reuse) 3 else 0),
      calls: s.calls + (if (reuse) 0 else 1) }
  }
  pure def converge(s: St): St = { ...s, pc: 6, right: s.b }
  pure def advance(s: St): St =
    if (s.pc == 1) speculate_multi_stage(s)
    else if (s.pc == 2) rescan_retain(s)
    else if (s.pc == 3) accept_in_order(s)
    else if (s.pc == 4) reject_on_conflict(s)
    else converge(s)

  pure def safe(s: St): bool = and {
    s.pc < 1 or not(s.deferred) or s.width == 1,
    s.pc < 2 or s.seen == 1,
    s.pc < 3 or s.deferred or s.cached,
    s.left == (if (s.pc >= 4) 21 else 0),
    s.right == (if (s.pc == 6) (if (s.collision) 20 + 1 + 21 else 30 + 1) else 0),
    s.pc != 6 or s.deferred or s.accepted + s.rejected == 8,
  }
  var state: St
  action init = state' = initial
  action step = {
    nondet hit = Bool.oneOf()
    nondet wait = Bool.oneOf()
    state' = if (state.pc == 0) plans(hit, wait) else advance(state)
  }
  val Safe = safe(state)
  val witnessOverlap = state.pc == 6 and state.peak == 2 and state.retained == 4 and state.calls == 1
  val witnessConflict = state.pc == 6 and state.rejected == 3 and state.retained == 1 and state.calls == 2
  val witnessDeferred = state.pc == 6 and state.deferred and state.collision and state.calls == 1
}
module RankedWaves { import SpeculativeWaves(defect = "").* }
module TrustPlan { import SpeculativeWaves(defect = "plan").* }
module LeakedOverlay { import SpeculativeWaves(defect = "leak").* }
module DiscardOnRescan { import SpeculativeWaves(defect = "discard").* }
module RunsDeferred { import SpeculativeWaves(defect = "eager").* }
module EarlyBoundary { import SpeculativeWaves(defect = "early").* }

module WavesTrace {
  import SpeculativeWaves(defect = "") as M
  type State = { collision: bool, left: int, right: int, accepted: int, rejected: int,
    retained: int, calls: int, peak: int, width: int }
  var model: M::St
  action start = model' = M::initial
  action init = start
  action step = model' = model
  action replay(o: State): bool = all {
    (model.pc == 0 and not(o.collision)) or (model.pc == 6 and not(model.collision) and o.collision),
    model' = M::converge(M::reject_on_conflict(M::accept_in_order(
      M::rescan_retain(M::speculate_multi_stage(M::plans(o.collision, false))))))
  }
  def matches(o: State): bool = and {
    M::safe(model), model.pc == 6, model.collision == o.collision,
    model.left == o.left, model.right == o.right, model.accepted == o.accepted,
    model.rejected == o.rejected, model.retained == o.retained, model.calls == o.calls,
    model.peak == o.peak, model.width == o.width,
  }
}
