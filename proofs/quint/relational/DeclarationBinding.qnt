// Assumptions & Code-Path Map
// Safe: only a matching installation can open a durable prefix. Each open
// includes crash/drop of the old process. A refusal leaves that prefix alone.
// crates/worth-home/src/open.rs rebuild checks the first WAL
// record and every incarnation (SkipWal, AllowUnbound, witnessWal). A plain
// suffix inherits crates/worth-home/src/checkpoint.rs open_manifest's admission
// (SkipTop, witnessSuffix). Seed and normal checkpoint use the same flush.
// Declarations::installed binds the checked ProgramDecl::name from
// Lowered::lower or the distinct unnamed schema. "program" changes only
// that identity (IgnoreProgram, witnessProgram). Compatible versions map
// to "open". Name validation and versioned memo/rollout are not modeled.
// Index and output fields distinguish independently changed slots, an
// insertion and a same-count swap in the final decl_numbers order
// (IgnoreIndex, IgnoreOrder, IgnoreCount, witnessSwap). We assume collision
// resistance and the store's authenticated durable prefix. Missing initial
// incarnation and foreign later incarnation model malformed input.
// Out of scope: producer code, page and wire decoding, slot contents, clocks,
// atomicity inside the store. The original installation is unnamed with (1, 2, 1).
//
// ITF trace declaration_binding.itf.json
// Rust witnesses:
//   crates/worth-home/tests/suite/quint_traces/declaration_binding.rs::each_recovery_prefix_binds_the_program_slots_and_producer_ordinals
module DeclarationBinding {
  const defect: str
  type St = { top: bool, wal: bool, suffix: bool, rows: int, accepted: bool, correct: bool, last: str }
  pure val initial: St = { top: false, wal: false, suffix: false, rows: 0,
    accepted: true, correct: true, last: "start" }

  pure def apply(st: St, op: str): St =
    if (op == "write") { ...st, rows: st.rows + 1, suffix: true, last: op }
    else if (op == "checkpoint") { ...st, top: true, wal: false, suffix: false, last: op }
    else {
      val index = if (op == "index") 2 else 1
      val count = if (op == "insert") 3 else 2
      val first = if (op == "swap") 2 else 1
      val compatible = and {
        op != "program" or defect == "program",
        index == 1 or defect == "index",
        count == 2 or defect == "count",
        first == 1 or defect == "order",
      }
      val allowed = and {
        not(st.top) or compatible or defect == "top",
        not(st.wal) or compatible or defect == "wal",
        op != "foreign" or defect == "wal",
        op != "unbound" or defect == "unbound",
      }
      { ...st, wal: st.wal or allowed, accepted: allowed,
        correct: allowed == (op == "open"), last: op }
    }

  var s: St
  action init = s' = initial
  action step = {
    nondet op = Set("open", "write", "checkpoint", "program", "index", "swap", "insert", "unbound", "foreign").oneOf()
    all {
      if (not(s.wal or s.top)) op == "open" or op == "unbound"
      else op != "unbound" and (s.accepted or (op != "write" and op != "checkpoint")),
      s' = apply(s, op),
    }
  }
  val Safe = s.correct
  val witnessWal = not(s.top) and s.rows > 0 and s.last == "index" and not(s.accepted)
  val witnessProgram = s.top and s.suffix and s.last == "program" and not(s.accepted)
  val witnessSwap = s.top and not(s.wal) and s.last == "swap" and not(s.accepted)
  val witnessSuffix = s.top and s.suffix and s.last == "open" and s.accepted
}

module BindsDeclarations { import DeclarationBinding(defect = "").* }
module SkipWal { import DeclarationBinding(defect = "wal").* }
module SkipTop { import DeclarationBinding(defect = "top").* }
module IgnoreOrder { import DeclarationBinding(defect = "order").* }
module IgnoreCount { import DeclarationBinding(defect = "count").* }
module IgnoreProgram { import DeclarationBinding(defect = "program").* }
module IgnoreIndex { import DeclarationBinding(defect = "index").* }
module AllowUnbound { import DeclarationBinding(defect = "unbound").* }

module DeclarationTrace {
  import DeclarationBinding(defect = "") as Model
  type State = { op: str, accepted: bool, rows: int, checkpoint: bool }
  var model: Model::St
  action start = model' = Model::initial
  action init = start
  action step = model' = model
  action replay(o: State): bool = model' = Model::apply(model, o.op)
  def matches(o: State): bool = and {
    model.correct, model.last == o.op, model.accepted == o.accepted,
    (if (model.accepted) model.rows else -1) == o.rows,
    (model.accepted and model.top) == o.checkpoint,
  }
}
