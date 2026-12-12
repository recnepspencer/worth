// Assumptions & Code-Path Map
// Safe: a covered ref never overdraws, and acknowledged rows and roots agree.
// commit/group.rs and constraints/scoped.rs check the changed source groups
// (DestinationOnly), commit/probes.rs probes_hold fences blind writes (Blind).
// home/merging.rs merge_branch and merge_preview.rs merged consume resolved
// members (AddParents). Local ref movement preserves coverage (StampHistory).
// A durable record publishes rows and index together (SplitRoot, GroupSum).
// One class, admitted actor, fixed amounts. The two independent holds start
// at zero. Forks edit different holds or resolve a conflicting credit field.
// Abstract away grants, page layout, genealogy and failures within one record.
// covered tracks the floor stamp independently of the installed release.
// commit/seal.rs::seal and commit/fence.rs::restamped invalidate it on
// rollback writes (CarryForeign). home/reconcile.rs::Home::reconcile_branch
// checks a pending head. The ITF observes the race, repair, release switches,
// lost process and refusal. Abstract away other digests and unchanged writes.
module GroupFloor {
  const defect: str
  type Rows = { credit: int, moved: bool, left: int, right: int }
  pure val base: Rows = { credit: 100, moved: false, left: 0, right: 0 }
  pure def sum(r: Rows): int = (if (r.moved) 0 else r.credit) + r.left + r.right
  pure def other(r: Rows): int = if (r.moved) r.credit else 0
  type St = { head: Rows, root: int, covered: bool, floor: bool, phase: str, last: str,
    pending: Rows, source: Rows, result: str }
  pure val initial: St = { head: base, root: 100, covered: true, floor: true, phase: "open",
    last: "start", pending: base, source: base, result: "ok" }
  pure def choices(s: St): Set[str] =
    if (s.phase == "open") Set("prepare", "fork", "undo", "conflict", "rollback")
    else if (s.phase == "old") Set("debit")
    else if (s.phase == "written") Set("forward")
    else if (s.phase == "returned") Set("reconcile")
    else if (s.phase == "recovered") Set("rollback", "crash")
    else if (s.phase == "forked") Set("merge", "adopt", "move")
    else if (s.phase == "conflict") Set("resolve")
    else if (s.phase == "history") Set("reconcile", "redo")
    else if (s.phase == "prepared") Set("rival", "crash")
    else if (s.phase == "race") Set("publish")
    else if (s.phase == "lost") Set("retry")
    else if (s.phase == "repair") Set("zero")
    else if (s.phase == "crashed") Set("recover")
    else Set("crash")
  pure def land(s: St, r: Rows, phase: str): St =
    { ...s, head: r, phase: phase, result: "ok",
      root: if (defect == "split") s.root else sum(r) }
  pure def advance(s: St, op: str): St = {
    val n = { ...s, last: op, result: "ok" }
    val l = { ...base, left: -60 }
    val r = { ...base, right: -60 }
    if (op == "prepare") { ...n, pending: l, phase: "prepared" }
    else if (op == "rival") land(n, r, "race")
    else if (op == "publish")
      if (defect == "blind" or sum(s.head) == sum(base))
        land(n, { ...s.head, left: s.pending.left }, "done")
      else { ...n, phase: "lost", result: "lost" }
    else if (op == "fork") land({ ...n, source: r }, l, "forked")
    else if (op == "conflict")
      land({ ...n, source: { ...base, credit: 40 } }, { ...l, credit: 90 }, "conflict")
    else if (op == "undo")
      land({ ...n, covered: defect == "stamp" }, { ...l, credit: 0 }, "history")
    else if (op == "redo") land({ ...n, covered: true }, base, "done")
    else if (op == "crash") { ...n, pending: base, phase: "crashed" }
    else if (op == "recover") { ...n, phase: if (s.covered) "recovered" else "done" }
    else if (op == "rollback") { ...n, floor: false, phase: "old" }
    else if (op == "debit")
      land({ ...n, covered: s.covered and (s.floor or defect == "carry") },
        { ...s.head, left: -101 }, "written")
    else if (op == "forward") { ...n, floor: true, phase: "returned" }
    else if (op == "reconcile" and s.covered) { ...n, phase: "done" }
    else {
      val candidate = if (op == "move") { ...s.head, moved: true }
        else if (op == "resolve") { ...s.head, credit: s.source.credit }
        else if (op == "retry" or op == "zero")
          { ...s.head, left: if (op == "zero") -40 else -60 }
        else if (op == "reconcile") s.head
        else { ...s.head, right: s.source.right }
      val checked = if (op == "move" and defect == "destination") other(candidate)
        else if (op == "merge" and defect == "add") sum(s.head) + sum(s.source)
        else sum(candidate)
      if (checked >= 0 and other(candidate) >= 0)
        land({ ...n, covered: true }, candidate, "done")
      else { ...n, phase: if (op == "retry") "repair" else "done", result: "floor" }
    }
  }
  pure def safe(s: St): bool = s.root == sum(s.head) and
    (not(s.floor and s.covered) or (sum(s.head) >= 0 and other(s.head) >= 0))
  var s: St
  action init = s' = initial
  action step = {
    nondet op = choices(s).oneOf()
    s' = advance(s, op)
  }
  val Safe = safe(s)
  val witnessParents = s.last == "merge" and s.result == "floor" and s.head != s.source
  val witnessResolution = s.last == "resolve" and s.result == "floor"
  val witnessAdoption = s.last == "adopt" and s.result == "floor"
  val witnessDeparture = s.last == "move" and s.result == "floor"
  val witnessHistory = s.last == "reconcile" and s.head.credit == 0 and not(s.covered) and s.result == "floor"
  val witnessRecoveredZero = s.last == "recover" and s.root == 0
  val witnessRollForward = s.last == "reconcile" and s.floor and s.head.left == -101
    and not(s.covered) and s.result == "floor"
}
module FloorMoves { import GroupFloor(defect = "").* }
module DestinationOnly { import GroupFloor(defect = "destination").* }
module AddParents { import GroupFloor(defect = "add").* }
module Blind { import GroupFloor(defect = "blind").* }
module StampHistory { import GroupFloor(defect = "stamp").* }
module CarryForeign { import GroupFloor(defect = "carry").* }
module SplitRoot { import GroupFloor(defect = "split").* }
module GroupFloorTrace {
  import GroupFloor(defect = "") as M
  type State = { op: str, result: str, sum7: int, sum8: int, floor: bool, covered: bool }
  var model: M::St
  action start = model' = M::initial
  action init = start
  action step = model' = model
  action replay(o: State): bool = all {
    M::choices(model).contains(o.op),
    model' = M::advance(model, o.op)
  }
  def matches(o: State): bool = and {
    M::safe(model), model.last == o.op, model.result == o.result,
    model.floor == o.floor, model.covered == o.covered,
    model.root == o.sum7, M::other(model.head) == o.sum8
  }
}
