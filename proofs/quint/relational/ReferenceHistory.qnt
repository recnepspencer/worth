// Assumptions & Code-Path Map
// NoSilentRebind, ColdEqualsSealed. The initial posted lot has key 1 and
// life 1. Keeper changes only the key, recreation changes only the life.
// Transfer changes its subject. A clear permits subsequent deletion.
// crates/worth-relational/src/constraints/withdrawal.rs::withdrawn and
// crates/worth-relational/src/commit/stage.rs::stage_commit check the same
// incident edge across a commit and recovery. Mutants skip the key, the
// generation or the cold incidence check. Environment provides an intact
// prior head. No concurrency, disclosure or torn writes modeled.
// ITF trace reference_history.itf.json
// Rust witnesses:
//   crates/worth-query-host/tests/suite/stock_ledger.rs::cannot_withdraw_a_posted_lot
module ReferenceHistory {
  const defect: str
  type State = { key: int, life: int, request: bool, linked: int, subject: int,
                 sealed: int, cold: bool, refused: bool }
  pure val initial: State = { key:1, life:1, request:true, linked:1, subject:1,
                               sealed:1, cold:false, refused:false }
  pure def evolve(s:State, op:str): State = {
    val key = if (op == "withdraw") 0 else if (op == "keeper") 2 else s.key
    val life = if (op == "withdraw") 0 else if (op == "recreate") 2 else s.life
    val request = s.request and op != "clear"
    val accept = not(request) or ((key == 1 or defect == "key") and (life == s.linked or defect == "life"))
    if (op == "restore")
      { ...s, cold:true, linked: if (defect == "cold") 0 else s.sealed, refused:false }
    else if (not(accept)) { ...s, refused:true, cold:false }
    else { ...s, key:key, life:life, request:request, linked:if(request) life else 0,
           sealed:if(request) life else 0, subject:if(op == "transfer") 2 else s.subject,
           cold:false, refused:false }
  }
  var s: State
  action init = s' = initial
  action step = {
    nondet op = Set("withdraw","keeper","recreate","transfer","clear","restore").oneOf()
    s' = evolve(s,op)
  }
  pure def safe(x:State): bool = not(x.request) or (x.key == 1 and x.life == 1 and x.linked == x.life)
  val NoSilentRebind = safe(s)
  val ColdEqualsSealed = not(s.cold) or s.linked == s.sealed
  val Safe = NoSilentRebind and ColdEqualsSealed
  val witnessTransfer = s.request and s.subject == 2
  val witnessWithdrawal = s.request and s.refused
  val witnessRecovery = s.request and s.cold
  val witnessRelease = not(s.request) and s.life == 0
}
module History { import ReferenceHistory(defect = "").* }
module WatchIdOnly { import ReferenceHistory(defect = "key").* }
module IgnoreLife { import ReferenceHistory(defect = "life").* }
module LoseEdge { import ReferenceHistory(defect = "cold").* }
module HistoryTrace {
  import ReferenceHistory(defect = "") as M
  type Observation = { op:str, linked:bool, same:bool, refused:bool }
  var view: M::State
  action start = view' = M::initial
  action init = start
  action step = view' = view
  action replay(o:Observation): bool = view' = M::evolve(view,o.op)
  def matches(o:Observation): bool = and {
    M::safe(view), view.linked == view.sealed,
    (view.linked != 0) == o.linked, (view.life == 1) == o.same, view.refused == o.refused,
  }
}
