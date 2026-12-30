// Assumptions & Code-Path Map
// Safe compares wave count and published result with a fresh two-root run.
// crates/worth-relational/src/schema/stages.rs bind orders the source
// (LooseStage). crates/worth-relational/src/commit/settle/dag.rs Publication::ranked_wave waits for all lower
// ranks of the prerequisite stage (Premature), then crates/worth-relational/src/derived/wave/dag.rs
// FootprintIndex::plan checks both closed images (MissedEdge, DropRetired).
// Op 8 edits only labels. Op 9 runs the independent cold emitted-index
// fixture in crates/worth-query-host/tests/suite/settlement_indexes/footprint/edits.rs
// vacated. Its old writer would contaminate the later probe until publication.
// Ops 10..12 run crates/worth-query-host/tests/suite/settlement_indexes/footprint/stock.rs.
// crates/worth-relational/src/commit/settle/dag/prefix.rs Publication::select_prefix
// holds back dependent ranks (SkipStock). Publication::ranked_wave projects the siblings
// from its later-stage scalar and emitted posting. The first two kernels
// exercise a cross-image dependency (LostStockRetraction). The other six
// are disjoint, except for the optional fourth-rank barrier (SkipBarrier).
// DerivedReads::check_rank in crates/worth-relational/src/schema/producer_reads/rank/point.rs and
// settled_ranks in crates/worth-relational/src/schema/producer_reads/rank.rs admit strict lower ranks.
// Publication::ranked_wave and Publication::wave retry blocked reads (Swallow).
// crates/worth-relational/src/derived/wave/dag/history.rs FootprintIndex::sync_keys and crates/worth-relational/src/derived/wave/dag/index/wire.rs
// FootprintIndex::take restore the selected image (UndoOld, SkipLog,
// StaleOpen). Witnesses exercise each edit, recovery and refusal.
// Op 13 includes a clean middle root blocked by stock in the authored
// graph (SkipCleanRank). Its unknown new image delays a dirty successor.
// crates/worth-query-host/tests/suite/settlement_indexes/footprint/stock/cascade.rs
// supplies the measured edit. The Rust courts also cover repeated wakes,
// adjacency ranges and projection replacement, outside this finite model.
// Environment: one partition, two observed reader ranks, one history cell.
// For stock operations, six other ranks contribute only to the wave count.
// Size and orientation are binary. A kernel reads an earlier cut iff they meet.
// Recovery actions abstract an authoritative WAL or checkpoint image.
// Unmodeled: encoding, disclosure, multiple writers and storage failure.
// The ghost op and wave count allow replay of the public host observations.
//
// ITF trace refined.itf.json
// Rust witnesses:
//   crates/worth-query-host/tests/suite/settlement_indexes/footprint/edits.rs::moving_into_a_vacated_box_sees_the_retracted_index
//   crates/worth-query-host/tests/suite/settlement_indexes/footprint/stock.rs::eight_dependent_features_share_a_wave_after_the_stock_has_published
//   crates/worth-query-host/tests/suite/settlement_indexes/footprint/stock/cascade.rs::a_clean_blocked_placement_holds_back_a_dirty_later_rank
//   crates/worth-query-host/tests/suite/settlement_indexes/footprint/refinement/conformance.rs::rotated_envelopes_and_refusals_follow_the_selected_revision
module Refined {
  const defect: str
  type St = { op: int, wide: bool, turn: bool, prevSize: bool, prevTurn: bool,
    resolved: bool, posting: bool, waves: int, result: int, refused: bool,
    source: int, accepted: bool }
  pure val initial: St = { op: 0, wide: false, turn: false, prevSize: false, prevTurn: false,
    resolved: false, posting: false, waves: 0, result: 2, refused: false,
    source: 0, accepted: true }
  pure def meets(x: int, y: int): bool = x <= y + 1 and y <= x + 1
  pure def orders(a: int, b: int, x: int, y: int): bool =
    meets(x, y) or (defect != "retired" and (meets(a, b) or meets(a, y) or meets(x, b)))
  pure def left(wide: bool, turn: bool): int = if (turn) 8 else if (wide) 4 else 0
  pure def right(wide: bool, turn: bool): int = if (turn) 9 else if (wide) 5 else 3
  // [0,1] moves to [10,11] while the reader moves from [4,5] to [0,1].
  // The existing span has label 1. The new reader contributes 2 itself.
  pure val vacated: St = {
    val wait = orders(0, 4, 10, 0)
    val visible = if (wait) 10 else 0
    { ...initial, op: 9, waves: if (wait) 3 else 2,
      result: if (meets(visible, 0)) 3 else 2 }
  }
  // The stock emits its dimension in the second stage. In the next
  // prefix the first stage reads it, then eight kernels run in stage two.
  pure def firstCut(span: int): int = if (span == 4) 0 else span
  pure def nextCut(span: int): int = if (span == 4) span else 0
  pure def stock(s: St, op: int): St = {
    val dimension = if (op == 11) 10 else 4
    val prior = if (s.op == 10) 4 else 0
    val published = if (defect == "prefix") prior else dimension
    val x = firstCut(published)
    val y = nextCut(published)
    val wait = op == 11 and defect != "lost" and orders(firstCut(prior), nextCut(prior), x, y)
    val fallback = op == 12 and defect != "barrier"
    val stale = op == 11 and not(wait) and meets(firstCut(prior), y)
    { ...initial, op: op, waves: 3 + (if (fallback) 3 else if (wait) 2 else 1),
      result: if (stale) 3 else 2, resolved: published == dimension, posting: x == dimension or y == dimension }
  }
  // A clean placement used to be at 8. Only the stock and the last
  // placement are edited. The first kernel now contributes to the second.
  pure val bridge: St = {
    val blocked = defect != "skipClean"
    val earlier = if (blocked) 2 else 8
    val conflict = meets(earlier, 2)
    { ...initial, op: 13, resolved: blocked, posting: conflict,
      waves: 3 + (if (conflict) 2 else 1), result: if (conflict) 3 else 2 }
  }
  pure def advance(s: St, op: int, src: int): St = {
    val allowed = if (defect == "loose") src <= 1 else src < 1
    val restore = op == 3 or op == 4
    val wide = if (op == 7) true else if (restore) s.prevSize else if (op == 1) not(s.wide) else s.wide
    val turn = if (op == 7) false else if (restore) s.prevTurn else if (op == 2) not(s.turn) else s.turn
    val hit = wide or turn
    val edited = op == 1 or op == 2
    val stale = (edited and defect == "early") or (restore and defect == "undo")
    val envelope = if (stale) s.resolved else hit
    val expired = (op == 5 and defect == "wal") or (op == 6 and defect == "open")
    val image = if (expired) (s.prevSize or s.prevTurn) else envelope
    val wait = orders(left(s.wide, s.turn), right(s.wide, s.turn),
      left(wide, turn), right(wide, turn))
    val edge = wait and defect != "miss" and op != 7
    val discovered = hit and not(edge) and defect != "swallow"
    if (op == 13 and allowed) bridge
    else if (op >= 10 and allowed) stock(s, op)
    else if (op == 9 and allowed) vacated
    else if (not(allowed))
      { ...s, op: op, source: src, accepted: allowed, refused: true, waves: 0 }
    else { op: op, wide: wide, turn: turn, source: src, accepted: allowed,
      prevSize: if (edited or restore) s.wide else s.prevSize,
      prevTurn: if (edited or restore) s.turn else s.prevTurn,
      resolved: envelope, posting: image, refused: false,
      waves: if (edited or op == 7) (if (edge or discovered) 3 else 2)
        else if (op == 8) (if (edge) 2 else 1) else 0,
      result: if (hit and (edge or discovered)) 3 else 2 }
  }
  pure def safe(s: St): bool =
    if (s.op == 13) and {
      s.resolved, s.posting, not(s.refused), s.result == 3, s.waves == 5
    } else if (s.op >= 10) and {
      s.source == 0, s.resolved, s.posting, not(s.refused), s.result == 2,
      s.waves == (if (s.op == 10) 4 else if (s.op == 11) 5 else 6)
    } else and {
    s.accepted == (s.source < 1),
    s.resolved == (s.wide or s.turn), s.posting == s.resolved,
    s.result == (if (s.wide or s.turn) 3 else 2),
    s.refused == (s.source >= 1),
    s.waves == (if (not(s.accepted)) 0
      else if (s.op == 9) 3
      else if (s.op == 8) (if (s.posting) 2 else 1)
      else if (s.op == 1 or s.op == 2 or s.op == 7)
        (if (s.prevSize or s.prevTurn or s.wide or s.turn) 3 else 2) else 0)
  }
  var state: St
  action init = state' = initial
  action step = {
    nondet op = 1.to(13).oneOf()
    nondet src = 0.to(2).oneOf()
    all { op != 7 or (state.op < 10 and state.resolved), op < 10 or src == 0,
      op != 11 or state.op == 10,
      state' = advance(if (state.op >= 10 and op != 11) initial else state, op, src) }
  }
  val Safe = safe(state)
  val witnessBridge = state.op == 13 and state.waves == 5
  val witnessStock = state.op == 10 and state.waves == 4
  val witnessShift = state.op == 11 and state.waves == 5
  val witnessMixed = state.op == 12 and state.waves == 6
  val witnessResize = state.op == 1 and state.waves == 3
  val witnessRotate = state.op == 2 and state.waves == 3
  val witnessParallel = state.op == 8 and state.waves == 1
  val witnessRetraction = state.op == 1 and state.prevSize and not(state.posting) and state.waves == 3
  val witnessVacated = state.op == 9 and state.waves == 3 and state.result == 2
  val witnessDiscovery = state.op == 7 and state.accepted and state.waves == 3
  val witnessInvalid = state.source == 1 and state.refused
  val witnessUndo = state.op == 3 and state.prevTurn and not(state.posting) and state.accepted
  val witnessWal = state.op == 5 and state.posting and state.accepted
  val witnessOpen = state.op == 6 and state.posting and state.accepted
}
module Refines { import Refined(defect = "").* }
module SkipCleanRank { import Refined(defect = "skipClean").* }
module SkipStock { import Refined(defect = "prefix").* }
module LostStockRetraction { import Refined(defect = "lost").* }
module SkipBarrier { import Refined(defect = "barrier").* }
module LooseStage { import Refined(defect = "loose").* }
module Premature { import Refined(defect = "early").* }
module MissedEdge { import Refined(defect = "miss").* }
module DropRetired { import Refined(defect = "retired").* }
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
    1 <= o.op, o.op <= 13, o.op != 7 or model.resolved,
    o.op != 11 or model.op == 10,
    model' = M::advance(if (model.op >= 10 and o.op != 11) M::initial else model, o.op, 0)
  }
  def matches(o: Observation): bool = and {
    M::safe(model), model.op == o.op, model.waves == o.waves,
    o.left == (if (model.op == 13) 2 else if (model.op >= 10) M::firstCut(if (model.op == 11) 10 else 4) else if (model.op == 9) 10 else M::left(model.wide, model.turn)),
    o.right == (if (model.op == 13) 2 else if (model.op >= 10) M::nextCut(if (model.op == 11) 10 else 4) else if (model.op == 9) 0 else M::right(model.wide, model.turn)),
    o.result == model.result, o.refused == (if (model.refused) 1 else 0)
  }
}
