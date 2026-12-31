// Assumptions & Code-Path Map
// Two writers on one owner, one clean bridge and a dirty range reader.
// A step releases one supplier, publishes its posting or closes a donor.
// OrderedReady::frontier (crates/worth-relational/src/commit/settle/ready.rs)
// checks the transitive mask. Publication::wave advances the rows and indexes
// together, Pending::unfinished includes the donor until the name sweep.
// The hidden move has no disclosed callback. Abstracts IDs, purity, row data
// and the footprint DAG. Mutants bypass each guard separately.
// ITF trace completion_frontier.itf.json
// Rust witnesses:
//   crates/worth-query-host/tests/suite/settlement_indexes/settlement_plan/settlement_order.rs::the_last_deletion_empties_the_range
//   crates/worth-query-host/tests/suite/settlement_indexes/settlement_plan.rs::a_clean_bridge_still_waits
module Frontier {
  const fault: str
  type S = { target: int, rows: int, busy: int, donor: bool, bridge: bool,
             opened: bool, seen: int, publicRuns: int, hidden: bool }
  pure def begin(n: int): S = { target: n, rows: if (n == 2) 0 else n+1, busy: 2,
    donor: true, bridge: false, opened: false, seen: -1, publicRuns: 0, hidden: false }
  pure def advance(s: S, op: int): S = {
    val busy = if (op == 1 and s.busy > 0) s.busy - 1 else s.busy
    val rows = if (busy == 0 and (s.target > 0 or fault != "delete")) s.target else s.rows
    val donor = s.donor and not(busy == 0 and op == 2)
    val bridge = if (s.busy > 0 and busy == 0) true else s.bridge and not(op == 3)
    val ready = (busy == 0 or fault == "direct") and not(bridge) and (not(donor) or fault == "names" or fault == "direct")
    val fire = op == 4 and ready and not(s.opened)
    val extra = if (op == 5 and fault == "hidden") 1 else 0
    { target: s.target, rows: rows, busy: busy, donor: donor, bridge: bridge,
      opened: s.opened or fire, seen: if (fire) rows else s.seen,
      publicRuns: s.publicRuns + (if (fire) 1 else 0) + extra, hidden: s.hidden or op == 5 }
  }
  var s: S
  action init = { nondet n = Set(0,1,2).oneOf()
    s' = begin(n) }
  action step = { nondet op = Set(1,2,3,4,5).oneOf()
    s' = advance(s, op) }
  val NoEarlyOpen = not(s.opened) or (s.busy == 0 and not(s.bridge))
  val NamesBeforeReaders = not(s.opened) or not(s.donor)
  val LastWithdrawalSeen = not(s.opened) or s.seen == s.target
  val HiddenWorkIsSilent = s.publicRuns == (if (s.opened) 1 else 0)
  val Safe = NoEarlyOpen and NamesBeforeReaders and LastWithdrawalSeen and HiddenWorkIsSilent
  val witnessLast = s.target == 0 and s.opened
  val witnessLate = s.busy == 0 and s.donor and not(s.opened)
  val witnessSilent = s.hidden and s.publicRuns == 0
}
module Completion { import Frontier(fault = "").* }
module DirectOnly { import Frontier(fault = "direct").* }
module EarlyNames { import Frontier(fault = "names").* }
module DropLast { import Frontier(fault = "delete").* }
module CountHidden { import Frontier(fault = "hidden").* }
module CompletionTrace {
  import Frontier(fault = "") as M
  type Observation = { seen: int, runs: int }
  var model: M::S
  action start = model' = M::begin(2)
  action init = start
  action step = model' = model
  action replay(o: Observation): bool = all {
    model.target > 0,
    model' = List(1,1,2,3,4).foldl(M::begin(if (model.opened) model.target-1 else 2),
      (s, op) => M::advance(s,op))
  }
  def matches(o: Observation): bool = model.opened and o.seen == model.seen and o.runs == model.publicRuns
}
