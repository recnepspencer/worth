// Assumptions & Code-Path Map
// GroupPublication.Safe: one exact measured root per published or recovered
// source image, including refusal and loss of a process. Rust replay in
// crates/worth-home/tests/suite/quint_traces/groups.rs (see GroupSum.md).
// In crates/worth-relational/src (see GroupSum.md for the full ledger):
// crates/worth-relational/src/commit/feed.rs feed_indexes,
// crates/worth-relational/src/commit/stage.rs stage_commit (LeavesDeparture,
// KeepsPrice, KeepsEqualPair, EarlyRoot, WalLeaks; witnessSwap, witnessMerge,
// witnessWaiting). crates/worth-relational/src/constraints/disclosure.rs
// check_classes/check_entity (TrustsField, TrustsEdge; witnessField, witnessEdge).
// crates/worth-home/src/merging.rs merge_branch (UsesParent; witnessMerge).
// crates/worth-home/src/checkpoint.rs open_manifest and
// crates/worth-home/src/open.rs rebuild (DropsTail, TornRoot; witnessRecovery,
// witnessWal). Assume authenticated durable prefixes, fixed installed declaration,
// one granted class, no aggregate rule. Branch selection and release: GroupPin.
// Omitted: page internals, wire/arithmetic bounds, writer races, effects. Ghost
// expected is the last admitted source image. No tree feeds it.
//
// ITF trace group_sum.itf.json
// Rust witnesses:
//   crates/worth-home/tests/suite/quint_traces/groups.rs::group_sum_observes_only_committed_images_including_after_crash
module GroupSum {
  const defect: str

  // A can move between 7 and 8. B stays in 7. 999 denotes absence,
  // distinct from every admitted amount including zero and negative holds.
  type Rows = { pocket: int, a: int, b: int, owner: int, via: int }
  type Leaves = { a7: int, b7: int, a8: int }
  type Image = { rows: Rows, tree: Leaves }
  type Pair = { count: int, sum: int }
  pure val empty: Image = {
    rows: { pocket: 7, a: 999, b: 999, owner: 1, via: 1 },
    tree: { a7: 999, b7: 999, a8: 999 }
  }
  pure def one(x: int): int = if (x == 999) 0 else 1
  pure def cents(x: int): int = if (x == 999) 0 else x
  pure def seven(t: Leaves): Pair =
    { count: one(t.a7) + one(t.b7), sum: cents(t.a7) + cents(t.b7) }
  pure def eight(t: Leaves): Pair = { count: one(t.a8), sum: cents(t.a8) }

  // Source oracle visits live rows by predicate, never uses leaf construction.
  pure def sourceTotal(r: Rows, k: int): Pair = {
    val a = r.a != 999 and r.pocket == k
    val b = r.b != 999 and k == 7
    { count: (if (a) 1 else 0) + (if (b) 1 else 0),
      sum: (if (a) r.a else 0) + (if (b) r.b else 0) }
  }
  pure def exact(i: Image): bool = {
    val r = i.rows
    val t = i.tree
    and {
      r.owner == 1, r.via == r.owner,
      t.a7 == (if (r.pocket == 7) r.a else 999),
      t.a8 == (if (r.pocket == 8) r.a else 999), t.b7 == r.b,
      seven(t) == sourceTotal(r, 7), eight(t) == sourceTotal(r, 8)
    }
  }

  // Source winners of a split-field merge: target already moved to 8,
  // sibling fork of (7,100) repriced to 70. Neither parent's root suffices.
  pure def edit(r: Rows, op: str): Rows =
    if (op == "birth") { ...r, a: 100, pocket: 7 }
    else if (op == "zero") { ...r, b: 0 }
    else if (op == "price") { ...r, a: -60 }
    else if (op == "move") { ...r, pocket: 8 }
    else if (op == "merge") { ...r, a: 70 }
    else if (op == "swap") { ...r, a: r.b, b: r.a }
    else if (op == "delete") { ...r, a: 999 }
    else if (op == "field") { ...r, owner: 2 }
    else { ...r, via: 2 }

  pure def feed(base: Image, r: Rows, op: str): Leaves = {
    val old = base.tree
    val gone = base.rows.pocket != r.pocket or r.a == 999
    val cleared = if (gone and defect != "departure")
      { ...old, a7: 999, a8: 999 } else old
    val inserted = { a7: if (r.pocket == 7) r.a else cleared.a7,
      b7: r.b, a8: if (r.pocket == 8) r.a else cleared.a8 }
    if ((defect == "price" and op == "price") or (defect == "parent" and op == "merge")) old
    else if (defect == "pair" and seven(old) == seven(inserted) and eight(old) == eight(inserted)) old
    else inserted
  }

  type St = { head: Image, pending: Image, top: Image, tail: Image, suffix: bool,
    phase: str, last: str, intent: str, expected: Rows, verdict: bool, lost: str }
  pure val initial: St = { head: empty, pending: empty, top: empty, tail: empty,
    suffix: false, phase: "idle", last: "start", intent: "", expected: empty.rows, verdict: true, lost: "" }

  pure def choices(s: St): Set[str] = {
    val r = s.head.rows
    if (s.phase == "down") Set("reopen")
    else if (s.phase == "durable") Set("publish", "crash")
    else if (s.phase == "pending") Set("commit", "abort", "crash", "wal")
    else if (r.a == 999) Set("birth", "checkpoint", "crash")
    else Set("field", "edge", "delete", "price", "checkpoint", "crash")
      .union(if (r.pocket == 7) Set("move") else Set())
      .union(if (r.pocket == 8 and r.a == 100) Set("merge") else Set())
      .union(if (r.b == 999) Set("zero") else if (r.pocket == 7) Set("swap") else Set())
  }

  pure def advance(s: St, op: str): St = {
    val clean = { ...s, pending: empty, phase: "idle", last: op }
    val p = s.pending
    if (op == "crash") { ...clean, head: empty, phase: "down", lost: s.phase }
    else if (op == "checkpoint") { ...clean, top: s.head, suffix: false, tail: empty }
    else if (op == "reopen") {
      val restored = if (s.suffix and defect != "tail") s.tail else s.top
      { ...clean, head: restored }
    } else if (op == "abort") clean
    else if (op == "publish") { ...clean, head: p }
    else if (op == "commit" or op == "wal") {
      val valid = (p.rows.owner == 1 or defect == "field") and
                  (p.rows.via == 1 or defect == "edge")
      val durable = if (defect == "torn") { ...p, tree: s.head.tree } else p
      if (not(valid)) { ...clean, last: "refused" }
      else if (op == "wal") { ...s, tail: durable, suffix: true, last: op, phase: "durable",
        head: if (defect == "walLeak") p else s.head }
      else { ...clean, head: p, tail: durable, suffix: true }
    } else {
      val r = edit(s.head.rows, op)
      val candidate = { rows: r, tree: feed(s.head, r, op) }
      { ...s, pending: candidate, intent: op, phase: "pending", last: op,
        head: if (defect == "early") candidate else s.head }
    }
  }

  // The source history consumes only accepted input commands. WAL durability
  // precedes release, so crash after WAL must include the pending command.
  pure def nextState(s: St, op: str): St = {
    val deciding = op == "commit" or op == "wal"
    val invalid = s.intent == "field" or s.intent == "edge"
    val result = advance(s, op)
    { ...result, verdict: and {
        (result.last == "refused") == (deciding and invalid),
        op != "wal" or result.head == s.head
      },
      expected: if (deciding and not(invalid)) edit(s.expected, s.intent) else s.expected }
  }
  pure def safe(s: St): bool = and {
    exact(s.head),
    if (s.phase == "down") s.head == empty
    else if (s.phase == "durable") s.pending.rows == s.expected
    else s.head.rows == s.expected,
    s.phase == "pending" or s.phase == "durable" or s.pending == empty,
    s.verdict
  }

  var s: St
  action init = s' = initial
  action step = {
    nondet op = choices(s).oneOf()
    s' = nextState(s, op)
  }
  val Safe = safe(s)
  val witnessSwap = s.last == "commit" and s.intent == "swap" and
    s.head.tree.a7 == 0 and s.head.tree.b7 == 100
  val witnessMerge = s.last == "commit" and s.intent == "merge" and
    s.head.tree.a8 == 70 and s.head.tree.a7 == 999
  val witnessField = s.last == "refused" and s.intent == "field" and s.head.rows.a == 100
  val witnessEdge = s.last == "refused" and s.intent == "edge" and s.head.rows.a == 100
  val witnessRecovery = s.last == "reopen" and s.top.rows.a == 100 and
    s.suffix and s.head.tree.a7 == -60
  val witnessWaiting = s.phase == "durable" and s.head == empty and s.pending.tree.a7 == 100
  val witnessAbort = s.last == "abort" and s.intent == "move" and s.head.tree.a7 == 100
  val witnessWal = s.last == "reopen" and s.head.tree.a7 == 100 and s.suffix and s.lost == "durable"
  val witnessRollback = s.last == "reopen" and s.lost == "pending" and s.head == empty
}

module GroupPublication { import GroupSum(defect = "").* }
module LeavesDeparture { import GroupSum(defect = "departure").* }
module KeepsPrice { import GroupSum(defect = "price").* }
module KeepsEqualPair { import GroupSum(defect = "pair").* }
module EarlyRoot { import GroupSum(defect = "early").* }
module WalLeaks { import GroupSum(defect = "walLeak").* }
module TrustsField { import GroupSum(defect = "field").* }
module TrustsEdge { import GroupSum(defect = "edge").* }
module UsesParent { import GroupSum(defect = "parent").* }
module DropsTail { import GroupSum(defect = "tail").* }
module TornRoot { import GroupSum(defect = "torn").* }

// Input op selects an enabled command or an externally injected fault.
// Observe head rows via independent reads and BOTH measured ranges. The
// process-down marker has empty placeholders, never a successful read.
module GroupSumTrace {
  import GroupSum(defect = "") as M
  type State = { op: str, outcome: str, online: bool, pocket: int, a: int, b: int,
    count7: int, sum7: int, count8: int, sum8: int }
  var model: M::St
  action start = model' = M::initial
  action init = start
  action step = model' = model
  action replay(o: State): bool = all {
    M::choices(model).contains(o.op),
    model' = M::nextState(model, o.op)
  }
  def matches(o: State): bool = and {
    M::safe(model), o.outcome == model.last, o.online == (model.phase != "down"),
    o.pocket == model.head.rows.pocket, o.a == model.head.rows.a, o.b == model.head.rows.b,
    { count: o.count7, sum: o.sum7 } == M::seven(model.head.tree),
    { count: o.count8, sum: o.sum8 } == M::eight(model.head.tree)
  }
}
