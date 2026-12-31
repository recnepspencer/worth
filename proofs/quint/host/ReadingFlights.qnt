// Assumptions & Code-Path Map
// System guarantee: NoLostWaiter, OneLeader, NoWaitCycle, SavedOnce,
// ValueHasNode and EntriesWithinBudget, checked together as safety.
// Three callers, two concurrent produce keys and two ordered save slots.
// Each branch's head ranges over four positions. Land, failure and drop
// are atomic. The bounded wait graph projects the two active leaders.
// Modeled Rust paths: crates/worth-signal/src/edge/election.rs,
// crates/worth-query-runtime/src/memo/store.rs MemoStore::acquire and Leader::drop,
// crates/worth-query-host/src/memo/answers/persisted.rs Slot::save,
// crates/worth-query-runtime/src/memo/resident.rs MemoStore::reserve and record.
// Unmodeled Rust paths: OS scheduling, disclosure and storage IO.
// The six configuration switches remove the corresponding guards. The
// witnesses below exercise waiting, unwind, refusal, save, drop and staging.
//
// ITF trace readings.itf.json
// Rust witnesses:
//   crates/worth-query-open/tests/suite/host_quint_trace/readings.rs::reading_elections_saves_and_branch_lifetimes_match_the_model
//   crates/worth-signal/tests/suite/flight_elections.rs::the_host_reading_trace_replays_on_the_election_table
module ReadingFlights {
  const checkCycle: bool
  const clearLeader: bool
  const separate: bool
  const ordered: bool
  const retire: bool
  const reserve: bool
  type State = { owner: int, second: int, waiter: int, reverse: bool,
    refused: bool, unwound: bool, abandoned: int, firstSave: int, lastSave: int,
    saved: bool, saveKey: int, basis: int, node: int, value: int, staged: int,
    dropped: bool, leftHead: int, rightHead: int }
  var s: State
  pure val empty = { owner: 0, second: 0, waiter: 0, reverse: false,
    refused: false, unwound: false, abandoned: 0, firstSave: 0, lastSave: 0,
    saved: false, saveKey: 0, basis: 0, node: 0, value: 0, staged: 0,
    dropped: false, leftHead: 0, rightHead: 0 }
  action init = s' = empty
  action lead(t: int): bool = all { s.owner == 0, s' = { ...s, owner: t, abandoned: 0, basis: s.leftHead } }
  action another(t: int): bool = all { s.second == 0, t != s.owner,
    s' = { ...s, second: t } }
  action join(t: int): bool = all { s.owner != 0, t != s.owner, s.waiter == 0,
    s' = { ...s, waiter: t } }
  action back = all { s.second != 0, s.owner != s.second, s.waiter == s.second,
    s' = { ...s, refused: checkCycle, reverse: not(checkCycle) } }
  action unwind = all { s.owner != 0,
    s' = { ...s, unwound: true, owner: if (clearLeader) 0 else s.owner,
      abandoned: s.owner, waiter: 0, reverse: false, firstSave: 0, lastSave: 0 } }
  action first = all { s.owner != 0, s.firstSave == 0,
    s' = { ...s, firstSave: s.owner, saveKey: if (separate) 2 else 1 } }
  action last = all { s.firstSave != 0, s.lastSave == 0,
    s' = { ...s, lastSave: s.owner, saved: true } }
  action competing = all { s.second != 0, s.rightHead == s.leftHead, s.firstSave != 0, s.lastSave == 0,
    s' = { ...s, lastSave: if (ordered) 0 else s.second } }
  val publishing = if (s.lastSave != 0) 2 else 1
  action publish = all { s.owner != 0, s.basis == s.leftHead, s.staged + publishing <= 2,
    s' = { ...s, owner: 0, waiter: 0, reverse: false, firstSave: 0, lastSave: 0,
      node: publishing, value: publishing } }
  action evict = all { s.value > 0,
    s' = { ...s, value: 0, node: if (retire) 0 else s.node, dropped: true } }
  val held = s.staged + s.value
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
  val NoLostWaiter = (s.owner == 0 or s.owner != s.abandoned) and (s.waiter == 0 or s.owner != 0)
  val OneLeader = (s.firstSave == 0 or s.saveKey != 1) and (s.owner == 0 or s.owner != s.waiter)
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
  type Observation = { op: str, value: int, nodes: int, staged: int }
  var result: int
  action start = all { init, result' = 0 }
  action replay(o: Observation): bool = any {
    all { o.op == "wait", lead(1).then(another(2)).then(join(2)), result' = 2 },
    all { o.op == "refuse", back, result' = 1 },
    all { o.op == "unwind", unwind, result' = 0 },
    all { o.op == "batch", lead(1).then(first).then(last).then(publish), result' = 2 },
    all { o.op == "drop", evict, result' = 0 },
    all { o.op == "full", stage.then(stage), result' = 2 }
  }
  def matches(o: Observation): bool = safety and o.value == result and
    o.nodes == s.node and o.staged == s.staged and
    (o.op != "wait" or witnessWait) and (o.op != "refuse" or witnessRefusal) and
    (o.op != "unwind" or witnessUnwind) and (o.op != "batch" or witnessBatch) and
    (o.op != "drop" or witnessDrop) and (o.op != "full" or witnessFull)
}
