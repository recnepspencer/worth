// Assumptions & Code-Path Map
// Safe compares wave count and published result with a fresh two-root run.
// crates/worth-relational/src/schema/stages.rs bind orders the source
// (LooseStage). crates/worth-relational/src/commit/settle/dag.rs Publication::dag waits for all lower
// ranks of the prerequisite stage (Premature), then crates/worth-relational/src/derived/wave/dag.rs
// Layer::plan uses the new closed boxes (MissedEdge). Frontier::enqueue
// and Publication::drain reject a blocked same-wave read (Swallow).
// crates/worth-relational/src/derived/wave/dag/history.rs FootprintIndex::refresh and crates/worth-relational/src/derived/wave/dag/index/wire.rs
// FootprintIndex::take restore the selected image (UndoOld, SkipLog,
// StaleOpen). Witnesses exercise each edit, recovery and refusal.
// Environment: one partition, two reader ranks, one history cell. Size
// and orientation are binary. One earlier-ranked read iff the boxes meet.
// Recovery actions abstract an authoritative WAL or checkpoint image.
// Unmodeled: encoding, disclosure, multiple writers and storage failure.
// The ghost op and wave count allow replay of the public host observations.
module Refined {
  const defect: str
  type St = { op: int, wide: bool, turn: bool, prevSize: bool, prevTurn: bool,
    resolved: bool, posting: bool, waves: int, result: int, refused: bool,
    source: int, accepted: bool }
  pure val initial: St = { op: 0, wide: false, turn: false, prevSize: false, prevTurn: false,
    resolved: false, posting: false, waves: 0, result: 2, refused: false,
    source: 0, accepted: true }
  pure def advance(s: St, op: int, src: int): St = {
    val allowed = if (defect == "loose") src <= 1 else src < 1
    val restore = op == 3 or op == 4
    val wide = if (restore) s.prevSize else if (op == 1) not(s.wide) else s.wide
    val turn = if (restore) s.prevTurn else if (op == 2) not(s.turn) else s.turn
    val hit = wide or turn
    val edited = op == 1 or op == 2
    val stale = (edited and defect == "early") or (restore and defect == "undo")
    val envelope = if (stale) s.resolved else hit
    val expired = (op == 5 and defect == "wal") or (op == 6 and defect == "open")
    val image = if (expired) (s.prevSize or s.prevTurn) else envelope
    val edge = image and defect != "miss" and op != 7
    val bad = hit and not(edge) and defect != "swallow" and (edited or op == 7)
    if (not(allowed) or bad)
      { ...s, op: op, source: src, accepted: allowed, refused: true, waves: 0 }
    else { op: op, wide: wide, turn: turn, source: src, accepted: allowed,
      prevSize: if (edited or restore) s.wide else s.prevSize,
      prevTurn: if (edited or restore) s.turn else s.prevTurn,
      resolved: envelope, posting: image, refused: false,
      waves: if (edited) (if (edge) 3 else 2) else 0,
      result: if (hit) 3 else 2 }
  }
  pure def safe(s: St): bool = and {
    s.accepted == (s.source < 1),
    s.resolved == (s.wide or s.turn), s.posting == s.resolved,
    s.result == (if (s.wide or s.turn) 3 else 2),
    s.refused == (s.source >= 1 or (s.op == 7 and (s.wide or s.turn))),
    s.waves == (if (s.accepted and (s.op == 1 or s.op == 2))
      (if (s.wide or s.turn) 3 else 2) else 0)
  }
  var state: St
  action init = state' = initial
  action step = {
    nondet op = 1.to(7).oneOf()
    nondet src = 0.to(2).oneOf()
    all { op != 7 or state.resolved, state' = advance(state, op, src) }
  }
  val Safe = safe(state)
  val witnessResize = state.op == 1 and state.waves == 3
  val witnessRotate = state.op == 2 and state.waves == 3
  val witnessParallel = state.waves == 2
  val witnessRefusal = state.op == 7 and state.accepted and state.refused
  val witnessInvalid = state.source == 1 and state.refused
  val witnessUndo = state.op == 3 and state.prevTurn and not(state.posting) and state.accepted
  val witnessWal = state.op == 5 and state.posting and state.accepted
  val witnessOpen = state.op == 6 and state.posting and state.accepted
}
module Refines { import Refined(defect = "").* }
module LooseStage { import Refined(defect = "loose").* }
module Premature { import Refined(defect = "early").* }
module MissedEdge { import Refined(defect = "miss").* }
module Swallow { import Refined(defect = "swallow").* }
module UndoOld { import Refined(defect = "undo").* }
module SkipLog { import Refined(defect = "wal").* }
module StaleOpen { import Refined(defect = "open").* }
module RefinedTrace {
  import Refined(defect = "") as M
  type Observation = { op: int, left: int, right: int, waves: int, result: int, refused: int }
  var model: M::St
  action start = model' = M::initial
  action init = start
  action step = model' = model
  action replay(o: Observation): bool = all {
    1 <= o.op, o.op <= 7, o.op != 7 or model.resolved,
    model' = M::advance(model, o.op, 0)
  }
  def matches(o: Observation): bool = and {
    M::safe(model), model.op == o.op, model.waves == o.waves,
    o.left == (if (model.turn) 8 else if (model.wide) 4 else 0),
    o.right == (if (model.turn) 9 else if (model.wide) 5 else 3),
    o.result == model.result, o.refused == (if (model.refused) 1 else 0)
  }
}
