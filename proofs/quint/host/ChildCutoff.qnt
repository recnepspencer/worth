// Assumptions & Code-Path Map
// System guarantee: NoStaleRelease, NoRevokedRelease, NoOrphanParent,
// StoppedLeavesNothing and NoWaitCycle under one in-flight root.
// Modeled Rust paths: crates/worth-query-host/src/read/memo/engine/settle.rs
// Engine::settle and Engine::advance, and
// crates/worth-query-host/src/read/memo/engine/publish.rs Engine::publish. Eviction and crossing
// in crates/worth-relational/src/readings/branch.rs propagate suspicion.
// crates/worth-query-host/src/read/memo/persisted.rs Slot::save publishes one
// batch. The two ancestors forward the price band returned by one leaf.
// Assumptions: the pin is immutable; the environment may move a witness
// between validation and release. The clock and grants are one fence.
// A parent may use an existing durable child or include its fresh child in
// the same batch. The orphan mutant publishes before flushing the child.
// Mutants lose propagation, the final fence, child coverage, abort or the
// active-stack check. Witnesses cover each transition, including eviction.
// Unmodeled Rust paths: codecs, grant evaluation and inter-batch scheduling.
// Rust witnesses:
// crates/worth-query-host/tests/suite/footprint_memo/asked/conformance.rs::home_trace_matches_child_cutoff
// ITF trace child_cutoff.itf.json
module CutoffProtocol {
  const defect: int
  type State = { phase: int, band: int, old: int, dirty: bool, resident: bool,
    held: int, runs: int, value: int, authorized: bool, leaked: bool,
    child: bool, parent: bool, stopped: bool, staged: int, cycle: bool,
    refused: bool, evicted: bool, retried: bool }
  var s: State
  action init = s' = { phase: 0, band: 0, old: -1, dirty: true, resident: false,
    held: -1, runs: 0, value: -1, authorized: true, leaked: false,
    child: false, parent: false, stopped: false, staged: 0, cycle: false,
    refused: false, evicted: false, retried: false }
  action edit(b: int): bool = all {
    s.phase == 0, s' = { ...s, band: b, dirty: true, value: -1 } }
  action evict = all { s.phase == 0, s.resident,
    s' = { ...s, resident: false, evicted: true, value: -1 } }
  action begin = all { s.phase == 0, s.authorized,
    s' = { ...s, phase: 1, stopped: false, runs: 0, value: -1, refused: false } }
  action recurse = all { s.phase == 1,
    s' = { ...s, phase: 0, runs: 1, refused: defect != 5, cycle: defect == 5 } }
  val mustRun = not(s.resident) or (s.dirty and defect != 1)
  val answer = if (mustRun) s.band else s.old
  action settle = all { s.phase == 1,
    s' = { ...s, phase: 2, held: answer, staged: if (mustRun) 1 else 0,
      retried: s.evicted and mustRun,
      runs: if (answer != s.old) 3 else if (mustRun) 1 else 0 } }
  action stop = all { s.phase == 2, s' = { ...s, phase: 0, stopped: true,
    staged: if (defect == 4) s.staged else 0, runs: 2 } }
  action revoke = all { s.phase == 2, s.authorized, s' = { ...s, authorized: false } }
  action finish = all { s.phase == 2,
    if (s.authorized or defect == 2)
    s' = { ...s, phase: 0, resident: true, old: s.held, dirty: false,
      value: s.held, leaked: not(s.authorized), staged: 0,
      parent: true, child: s.child or (s.staged > 0 and defect != 3), evicted: false }
    else s' = { ...s, phase: 0, refused: true, staged: 0 }
  }
  action step = any { edit(0), edit(1), evict, begin, recurse, settle,
    stop, revoke, finish, s' = s }
  val NoStaleRelease = s.value == -1 or s.value == s.band
  val NoRevokedRelease = not(s.leaked)
  val NoOrphanParent = not(s.parent) or s.child
  val StoppedLeavesNothing = not(s.stopped) or (s.staged == 0 and s.value == -1)
  val NoWaitCycle = not(s.cycle)
  val safety = NoStaleRelease and NoRevokedRelease and NoOrphanParent and StoppedLeavesNothing and NoWaitCycle
  val witnessCut = s.value >= 0 and s.runs == 1
  val witnessRevoke = not(s.authorized) and s.refused
  val witnessSaved = s.child and s.parent
  val witnessStop = s.stopped
  val witnessCycle = s.refused and s.authorized
  val witnessEviction = s.retried and s.value >= 0
}
module ChildCutoff { import CutoffProtocol(defect = 0).* }
module CutoffStale { import CutoffProtocol(defect = 1).* }
module CutoffRevoked { import CutoffProtocol(defect = 2).* }
module CutoffOrphan { import CutoffProtocol(defect = 3).* }
module CutoffStop { import CutoffProtocol(defect = 4).* }
module CutoffWait { import CutoffProtocol(defect = 5).* }
module CutoffTrace {
  import CutoffProtocol(defect = 0).*
  type Observation = { op: str, runs: int, value: int, staged: int, refused: bool }
  action start = init
  action replay(o: Observation): bool = any {
    all { o.op == "cycle", begin.then(recurse) },
    all { o.op == "stop", begin.then(settle).then(stop) },
    all { o.op == "save", begin.then(settle).then(finish) },
    all { o.op == "inside", edit(0).then(begin).then(settle).then(finish) },
    all { o.op == "cross", edit(1).then(begin).then(settle).then(finish) }
  }
  def matches(o: Observation): bool = safety and o.value == s.value and o.runs == s.runs
    and o.staged == s.staged and o.refused == (s.refused or s.stopped)
}
