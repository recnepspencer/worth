// Assumptions & Code-Path Map
// VisibleClosed, SingleHolder, NoEarlyReader, NoStoppedSeal, TwinTranscript.
// Two independent callbacks reserve the two ends in either order. The seal
// publishes once. crates/worth-relational/src/commit/emissions/cohort.rs Pending::close, Cohort::judge,
// crates/worth-relational/src/constraints/unique.rs address_holder and crates/worth-relational/src/commit/settle.rs Stages::advance
// supply this boundary. Faults model an early read, double claim, lost
// cancellation, or a visible charge for a hidden request. Scope and durable
// storage are environment inputs. No merge, lineage or WAL faults modeled.
// ITF trace reference_cohort.itf.json
// Rust witnesses:
//   crates/worth-query-host/tests/suite/bank_world/linked_ledger/transfers.rs::reference_cohort_trace
//   crates/worth-query-host/tests/suite/keyed_outputs/cyclic_references.rs::rim_closes_before_inspection
module ReferenceCohort {
  const defect: str
  type St = { left: int, right: int, bound: bool, stopped: bool,
              visible: int, shown: bool, spent: int, public: int }
  pure val initial: St = {left:0,right:0,bound:false,stopped:false,visible:0,shown:false,spent:0,public:0}
  pure def evolve(s: St, op: str): St =
    if (op == "left") { ...s, left: 1, shown: defect == "early" }
    else if (op == "right") { ...s, right: 1 }
    else if (op == "duplicate") { ...s, left: if (defect == "collision") 2 else s.left }
    else if (op == "hidden") { ...s, spent: s.spent + (if (defect == "charge") 1 else 0) }
    else if (op == "bind") { ...s, bound: s.left == 1 and s.right == 1, spent: s.spent+2, public: s.public+2 }
    else if (op == "stop") { ...s, stopped:true }
    else if (op == "seal" and s.bound and (not(s.stopped) or defect == "stop"))
      { ...s, visible:2, shown:true }
    else s

  pure def closed(s: St): bool = s.visible == 0 or (s.bound and s.visible == 2)
  var s: St
  action init = s' = initial
  action step = {
    nondet op = Set("left","right","duplicate","hidden","bind","stop","seal").oneOf()
    all { s.visible == 0 or op == "hidden", s' = evolve(s,op) }
  }
  val VisibleClosed = closed(s)
  val SingleHolder = s.left <= 1 and s.right <= 1
  val NoEarlyReader = not(s.shown) or s.visible == 2
  val NoStoppedSeal = not(s.stopped) or s.visible == 0
  val TwinTranscript = s.spent == s.public
  val Safe = VisibleClosed and SingleHolder and NoEarlyReader and NoStoppedSeal and TwinTranscript
  val witnessCyclic = s.visible == 2 and s.shown
  val witnessStopped = s.bound and s.stopped and s.visible == 0
}
module References { import ReferenceCohort(defect = "").* }
module EarlyReader { import ReferenceCohort(defect = "early").* }
module DoubleClaim { import ReferenceCohort(defect = "collision").* }
module StopsSeal { import ReferenceCohort(defect = "stop").* }
module HiddenCharge { import ReferenceCohort(defect = "charge").* }
module ReferenceTrace {
  import ReferenceCohort(defect = "") as Model
  type State = { op: str, visible: int, paired: bool }
  var model: Model::St
  action start = model' = Model::initial
  action init = start
  action step = model' = model
  action replay(o: State): bool = {
    val left = Model::evolve(model, "left")
    val candidate = if (o.op == "pair") Model::evolve(left, "right") else left
    model' = Model::evolve(Model::evolve(candidate,"bind"),"seal")
  }
  def matches(o: State): bool = and {
    Model::closed(model), model.visible == o.visible,
    model.shown == o.paired, not(model.stopped),
    model.spent == model.public, model.left <= 1, model.right <= 1,
  }
}
