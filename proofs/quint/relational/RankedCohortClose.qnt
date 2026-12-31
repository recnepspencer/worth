// Assumptions & Code-Path Map
// System guarantee (Safe). NoPrematureContest and NoDuplicateHolder protect
// an owner key. DeadlockFreeTransfer requires a releasing handoff to commit
// within eight transitions. NoUnsweptDeparture and NoUnboundExposure cover
// the authored bookmark and the binding of visible rows.
// Environment: one visible partition, one opening holder, one claim and a
// single possible probe wake. Each run chooses one of two 2x2 stage layouts.
// Raise(0,1) precedes Layout(1,0), or Scout(1,0) precedes Layout(1,1).
// Only length 4 fills the recorded probe. A separate unranked note edit
// withdraws n1 and retains n2, with or without republication of the stud.
// The receipt edit reads the immediate line's source while a separate
// summary set is frozen. Absent tables have zero rows in the observation.
// Each enabled stage runs in one transition. The tick and callback order
// are ghost observations. Refused attempts preserve the opening pin.
// Modeled Rust paths and assumptions:
// crates/worth-relational/src/commit/emissions/boundary.rs Pending::boundary
// supplies partition minima and current positions. The ordered wake and
// provisional guards in crates/worth-relational/src/kernel/cohort_close.rs
// are exercised by CompareRankOnlyMutant and JudgeProvisionalMutant.
// crates/worth-relational/src/commit/emissions/cohort.rs Cohort::ranked_contenders
// includes the standing holder (SkipArrivalHolderWakeMutant). Cohort::partition
// judges only closed claims (DuplicateHolderMutant), and Pending::close
// binds before publication. Ranked proposals stay out of Cohort::waiting
// (CircularHoldMutant). Exact owner and key equality is supplied by
// crates/worth-relational/src/constraints/unique.rs address_holder.
// crates/worth-relational/src/commit/settle/names.rs Stages::settle_boundary
// and Stages::settle_last recheck work after close. Final departures need
// crates/worth-relational/src/commit/emissions/handoff.rs Pending::sweep and
// crates/worth-relational/src/commit/detach.rs Tx::detach_unplaced
// (SkipPostFinalCloseSweepMutant). Independent immediate links bind in
// crates/worth-relational/src/commit/settle/materialize.rs materialize
// even during collection (EarlyExposureMutant).
// Unmodeled: discovery duplicates, multi-owner visibility, WAL, merge,
// concurrent transactions, arbitrary wake chains, name allocation and OCC.
// ITF trace ranked_cohort_close.itf.json. One public edit per observation.
// Rust witnesses:
// crates/worth-query-open/tests/suite/rank_stage_holds/cross_stage/quint_traces.rs::ranked_cohort_close
// crates/worth-query-open/tests/suite/keyed_outputs/immediate_links.rs::immediate_links_reach_the_next_emitter_while_an_unrelated_set_is_frozen
module RankedCohortClose {
  const defect: str
  type St = { op:str, input:int, pc:int, ticks:int, pending:bool, awake:bool,
    old:bool, installed:bool, refused:bool, committed:bool,
    frozen:bool, departed:bool, bookmark:bool, exposed:bool, bound:bool,
    nameHold:bool, proposal:bool, ran:bool, released:bool }

  pure def initial(op:str, input:int): St = {
    op:op, input:input, pc:0, ticks:0, pending:false, awake:false,
    old:op != "receipt", installed:false, refused:false, committed:false,
    frozen:false, departed:false, bookmark:op == "withdraw",
    exposed:false, bound:false, nameHold:false, proposal:false, ran:false, released:false
  }
  pure def transfer(s:St):bool = s.op == "raise" or s.op == "scout"
  pure def earlier(s:St):bool = {
    val rank = if (s.op == "raise") 0 else 1
    val stage = if (s.op == "raise") 1 else 0
    val holderStage = if (s.op == "raise") 0 else 1
    rank < 1 or (defect != "rank" and rank == 1 and stage < holderStage)
  }
  pure def running(s:St):bool =
    s.awake or (s.pending and earlier(s) and defect != "departures")
  pure def publish(s:St):St =
    if (s.op == "receipt") { ...s, frozen:false }
    else { ...s, frozen:false, departed:true, exposed:true, bound:true }
  pure def sweep(s:St):St =
    { ...s, bookmark:s.bookmark and not(s.departed) }
  pure def close(s:St):St = {
    // Republishing a stud replaces that writer's own opening claim.
    val replacing = s.op == "withdraw" and s.proposal
    if (s.old and s.proposal and not(replacing) and defect != "duplicate")
      { ...s, refused:true, pc:8 }
    else {
      val ready = if (s.frozen) publish(s) else s
      { ...ready, old:s.old and not(replacing), installed:s.proposal, proposal:false, pc:7 }
    }
  }

  pure def provisional(s:St, resume:int):St = {
    val settled = { ...s, nameHold:false, pc:resume }
    if (s.proposal and defect == "provisional") close(settled)
    else if (s.frozen and not(s.proposal)) publish(settled)
    else settled
  }
  pure def advance(s:St):St = {
    val t = { ...s, ticks:s.ticks+1 }
    if (s.pc == 0)
      // Collect. An independent ready row can already be read.
      { ...t, pc:1, pending:transfer(s), frozen:not(transfer(s)),
        nameHold:transfer(s), proposal:transfer(s) or (s.op == "withdraw" and s.input == 1),
        exposed:s.op != "withdraw",
        bound:s.op != "withdraw" and not(s.op == "receipt" and defect == "early") }
    else if (s.pc == 1) provisional(t,2)
    else if (s.pc == 2) {
      val cleaned = sweep(t)
      if (running(s)) { ...cleaned, pc:3 } else close(cleaned)
    }
    else if (s.pc == 3)
      // Only the name plan holds the earlier writer. A claim cannot.
      if (s.nameHold or (defect == "spin" and s.proposal)) t
      else { ...t, pc:4, pending:false, ran:true, awake:s.input == 4 }
    else if (s.pc == 4)
      // A hit wakes the second layout. Publication releases the opening key.
      { ...t, pc:5, old:s.old and not(s.awake), released:s.awake, nameHold:s.awake, awake:false }
    else if (s.pc == 5) provisional(t,6)
    else if (s.pc == 6) close(sweep(t))
    else if (s.pc == 7) {
      val cleaned = if (defect == "sweep") t else sweep(t)
      { ...cleaned, pc:8, committed:true }
    }
    else s
  }

  pure def timely(s:St):bool = not(s.refused) or (not(s.pending) and not(s.awake) and s.ran)
  pure def unique(s:St):bool = not(s.committed and s.old and s.installed)
  pure def progress(s:St):bool =
    not(transfer(s) and s.input == 4) or
      (not(s.refused) and (s.ticks < 8 or (s.committed and s.released and s.installed)))
  pure def clean(s:St):bool = not(s.committed and s.departed and s.bookmark)
  pure def linked(s:St):bool = (not(s.exposed) or s.bound) and
    (not(s.committed) or (not(s.frozen) and s.bound))
  pure def safe(s:St):bool = timely(s) and unique(s) and progress(s) and clean(s) and linked(s)
  var state: St
  action init = {
    nondet op = Set("raise","scout","withdraw","receipt").oneOf()
    nondet bit = Set(0,1).oneOf()
    state' = initial(op, if (op == "receipt") 0 else if (op == "withdraw") bit else 4+bit)
  }
  action step = state' = advance(state)
  val NoPrematureContest = timely(state)
  val NoDuplicateHolder = unique(state)
  val DeadlockFreeTransfer = progress(state)
  val NoUnsweptDeparture = clean(state)
  val NoUnboundExposure = linked(state)
  val Safe = NoPrematureContest and NoDuplicateHolder and DeadlockFreeTransfer and NoUnsweptDeparture and NoUnboundExposure
  val witnessCrossRank = state.op == "raise" and state.released and state.committed and state.installed
  val witnessSameRank = state.op == "scout" and state.released and state.committed and state.installed
  val witnessDetach = state.op == "withdraw" and state.input == 1 and state.committed and state.departed and not(state.bookmark) and state.bound
  val witnessMixedWave = state.op == "receipt" and state.frozen and state.exposed and state.bound
  val witnessContest = state.refused and state.ran and state.old and state.input == 5
}
module RankedClose { import RankedCohortClose(defect="").* }
module CompareRankOnlyMutant { import RankedCohortClose(defect="rank").* }
module SkipArrivalHolderWakeMutant { import RankedCohortClose(defect="departures").* }
module SkipPostFinalCloseSweepMutant { import RankedCohortClose(defect="sweep").* }
module JudgeProvisionalMutant { import RankedCohortClose(defect="provisional").* }
module DuplicateHolderMutant { import RankedCohortClose(defect="duplicate").* }
module CircularHoldMutant { import RankedCohortClose(defect="spin").* }
module EarlyExposureMutant { import RankedCohortClose(defect="early").* }

module RankedCloseTrace {
  import RankedCohortClose(defect="") as M
  type State = { op:str, input:int, callbacks:List[str], changed:bool, contested:bool,
    holders:int, position:int, notes:int, bookmarks:int, bound:bool }
  var model: M::St
  var valid: bool
  action start = all { model' = M::initial("withdraw",0), valid' = true }
  action init = start
  action step = all { model' = model, valid' = valid }
  action replay(o:State):bool = {
    val begin = M::initial(o.op,o.input)
    val history = [1,2,3,4,5,6,7,8].foldl({st:begin, ok:true}, (acc,i) => {
      val updated = M::advance(acc.st)
      { st:updated, ok:acc.ok and M::safe(updated) }
    })
    all {
      (o.op.in(Set("raise","scout")) and o.input.in(Set(4,5))) or
        (o.op == "withdraw" and o.input.in(Set(0,1))) or (o.op == "receipt" and o.input == 0),
      model' = history.st, valid' = history.ok
    }
  }
  def matches(o:State):bool = {
    val moving = M::transfer(model)
    val events = if (moving) ["layout"] else []
    val calls = if (model.ran) events.append(model.op) else events
    and {
      valid, M::safe(model), model.pc == 8, model.op == o.op, model.input == o.input,
      o.callbacks == (if (model.released) calls.append("layout") else calls),
      o.changed == model.committed, o.contested == model.refused,
      o.holders == (if (model.old) 1 else 0) + (if (model.installed) 1 else 0),
      o.position == (if (moving) (if (model.old) 1 else 0) else model.input),
      o.notes == (if (model.op != "withdraw") 0 else if (model.departed) 1 else 2),
      o.bookmarks == (if (model.bookmark) 1 else 0), o.bound == model.bound
    }
  }
}
