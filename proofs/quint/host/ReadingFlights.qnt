// Assumptions & Code-Path Map
// System guarantee: NoLostWaiter, OneLeader, NoWaitCycle, SavedOnce,
// ValueHasNode and EntriesWithinBudget, checked together as safety.
// Three callers, two concurrent produce keys and two ordered save slots.
// Each branch's head ranges over four positions. Land, failure and drop
// are atomic. The bounded wait graph projects the two active leaders.
// Modeled Rust paths: crates/worth-signal/src/edge/election.rs,
// crates/worth-query-host/src/memo/store.rs MemoStore::acquire and Leader::drop,
// crates/worth-query-host/src/read/memo/persisted.rs Slot::save,
// crates/worth-query-host/src/memo/resident.rs MemoStore::reserve and record.
// Unmodeled Rust paths: OS scheduling, disclosure and storage IO.
// The six configuration switches remove the corresponding guards. The
// witnesses below exercise waiting, unwind, refusal, save, drop and staging.
module ReadingFlights {
  const checkCycle: bool
  const clearLeader: bool
  const separate: bool
  const ordered: bool
  const retire: bool
  const reserve: bool
  type State = { owner: int, second: int, waiter: int, reverse: bool,
    refused: bool, unwound: bool, dead: bool, firstSave: int, lastSave: int,
    saved: bool, duplicate: bool, node: bool, value: bool, staged: int,
    dropped: bool, leftHead: int, rightHead: int }
  var s: State
  pure val empty = { owner: 0, second: 0, waiter: 0, reverse: false,
    refused: false, unwound: false, dead: false, firstSave: 0, lastSave: 0,
    saved: false, duplicate: false, node: false, value: false, staged: 0,
    dropped: false, leftHead: 0, rightHead: 0 }
  action init = s' = empty
  action lead(t: int): bool = all { s.owner == 0, s' = { ...s, owner: t } }
  action another(t: int): bool = all { s.second == 0, t != s.owner,
    s' = { ...s, second: t } }
  action join(t: int): bool = all { s.owner != 0, t != s.owner, s.waiter == 0,
    s' = { ...s, waiter: t } }
  action back = all { s.second != 0, s.waiter == s.second,
    s' = { ...s, refused: checkCycle, reverse: not(checkCycle) } }
  action unwind = all { s.owner != 0,
    s' = { ...s, unwound: true, owner: if (clearLeader) 0 else s.owner,
      dead: not(clearLeader), waiter: 0, reverse: false, firstSave: 0, lastSave: 0 } }
  action first = all { s.owner != 0, s.firstSave == 0,
    s' = { ...s, firstSave: s.owner, duplicate: not(separate) } }
  action last = all { s.firstSave != 0, s.lastSave == 0,
    s' = { ...s, lastSave: s.owner, saved: true } }
  action competing = all { s.second != 0, s.firstSave != 0, s.lastSave == 0,
    s' = { ...s, lastSave: if (ordered) 0 else s.second } }
  action publish = all { s.owner != 0, s.staged < 2,
    s' = { ...s, owner: 0, waiter: 0, reverse: false, firstSave: 0, lastSave: 0,
      node: true, value: true } }
  action evict = all { s.value,
    s' = { ...s, value: false, node: not(retire), dropped: true } }
  val held = s.staged + (if (s.value) 1 else 0)
  action stage = all { held < 2 or not(reserve), s' = { ...s, staged: s.staged + 1 } }
  action release = all { s.staged > 0, s' = { ...s, staged: s.staged - 1 } }
  action move = any {
    all { s.leftHead < 3, s' = { ...s, leftHead: s.leftHead + 1 } },
    all { s.rightHead < 3, s' = { ...s, rightHead: s.rightHead + 1 } }
  }
  action step = {
    nondet t = Set(1, 2, 3).oneOf()
    any { lead(t), another(t), join(t), back, unwind, first, last, competing,
          publish, evict, stage, release, move, s' = s }
  }
  val NoLostWaiter = not(s.dead) and (s.waiter == 0 or s.owner != 0)
  val OneLeader = not(s.duplicate) and (s.owner == 0 or s.owner != s.waiter)
  val NoWaitCycle = not(s.reverse and s.waiter == s.second)
  val SavedOnce = s.lastSave == 0 or s.lastSave == s.firstSave
  val ValueHasNode = s.value == s.node
  val EntriesWithinBudget = held <= 2
  val safety = NoLostWaiter and OneLeader and NoWaitCycle and SavedOnce and ValueHasNode and EntriesWithinBudget
  val witnessWait = s.waiter != 0
  val witnessUnwind = s.unwound and s.owner == 0
  val witnessRefusal = s.refused
  val witnessBatch = s.saved
  val witnessDrop = s.dropped
  val witnessFull = held == 2 and s.staged > 0
}
module ReadingTrace {
  import ReadingFlights(checkCycle = true, clearLeader = true, separate = true,
    ordered = true, retire = true, reserve = true).*
  type Observation = { op: str, value: int, nodes: int, runs: int }
  var runs: int
  action start = all { init, runs' = 0 }
  action replay(o: Observation): bool = any {
    all { o.op == "produce", not(s.value), all { lead(1), runs' = runs + 1 }.then(all { publish, runs' = runs }) },
    all { o.op == "reuse", s.value, s' = s, runs' = runs }
  }
  def matches(o: Observation): bool = safety and s.node and o.nodes == 1 and
    o.value == 7 and o.runs == runs
}
