// Assumptions & Code-Path Map
// PublishedReadsHold and NoEffectsFromRefusedAttempt cover one attempt at
// publication, including a home intent. Progress requires a lawful disjoint
// rebase to land even when the prefix differs from its base.
// crates/worth-relational/src/commit/group.rs Tx::group_total (read, restore,
// witnessTwoReads), crates/worth-relational/src/commit/probes.rs probes_hold
// (IgnoreEmpty, CompareCandidate, DropDeparture),
// crates/worth-relational/src/commit/fence.rs admit_prepared (SkipHome). See
// group_draft ITF. Assume exact measured roots (GroupSum), one owner, branch and
// schema, and committed grant stamps for L. R has stable authority. Omit page
// faults, WAL, expiry and rewinds. Teller L edits B. Teller R reads then
// atomically stages and publishes a disjoint change to A or C while L is open. No
// intervening third writer.
// At most two L reads per attempt. Ghost before/effectsBefore capture the
// pre-publication state. Reads retain their actual prefix through rollback.
//
// ITF trace group_draft.itf.json
// Rust witnesses:
//   crates/worth-home/tests/suite/quint_traces/group_draft.rs::group_draft_replays_the_prefix_seen_before_losing_and_retrying
module GroupDraft {
  const defect: str
  // A starts in 7 at 100, B in 7 at zero. C's bucket 0 means absent.
  type Rows = { a: int, b: int, price: int, c: int, credit: int }
  pure val seed: Rows = { a: 7, b: 7, price: 0, c: 0, credit: 0 }
  type Pair = { count: int, sum: int }
  pure val zero: Pair = { count: 0, sum: 0 }
  pure def add(p: Pair, present: bool, amount: int): Pair =
    if (present) { count: p.count + 1, sum: p.sum + amount } else p
  pure def foldRows(r: Rows, k: int): Pair =
    add(add(add(zero, r.a == k, 100), r.b == k, r.price), r.c == k, r.credit)
  pure def prefix(r: Rows, edit: str): Rows =
    if (edit == "move") { ...r, b: 8 }
    else if (edit == "stage") { ...r, price: -60 } else r
  type Read = { k: int, edit: str, seen: Pair, answer: Pair }
  pure val none: Read = { k: 0, edit: "", seen: zero, answer: zero }
  type St = { phase: str, head: Rows, base: Rows, edit: str, x: Read, y: Read,
    right: Read, granted: bool, revoked: bool, effects: int, before: Rows,
    effectsBefore: int, last: str, out: Pair }
  pure val initial: St = { phase: "idle", head: seed, base: seed, edit: "",
    x: none, y: none, right: none, granted: true, revoked: false, effects: 0,
    before: seed, effectsBefore: 0, last: "start", out: zero }
  pure def choices(s: St): Set[str] =
    if (s.phase == "done") Set("idle")
    else if (not(s.granted)) Set("authorize", "abort", "publish").exclude(
      if (s.phase == "prepared") Set("abort") else Set("publish"))
    else if (s.phase == "idle") Set("begin")
    else if (s.phase == "lost") Set("retry", "abort")
    else {
      val rival = if (s.head != seed) Set()
        else if (s.right.k == 0) Set("rightRead") else Set("zero", "credit", "depart")
      rival.union(Set("revoke")).union(if (s.phase == "prepared") Set("publish")
        else Set("abort").union(if (s.x.k != 0) Set("prepare") else Set())
          .union(if (s.y.k == 0) Set("read7", "read8") else Set())
          .union(if (s.edit == "") Set("stage", "move") else Set("restore")))
    }

  pure def holds(r: Read, s: St): bool =
    r.k == 0 or (defect == "empty" and r.seen.count == 0) or
    (defect == "departure" and s.head.a != s.base.a and r.k == s.base.a) or
    foldRows(s.head, r.k) == (if (defect == "candidate") r.answer else r.seen)

  pure def advance(s: St, op: str): St = {
    val n = { ...s, last: op, out: zero, before: s.head, effectsBefore: s.effects }
    if (op == "begin" or op == "retry")
      { ...n, phase: "open", base: s.head, edit: "", x: none, y: none, revoked: false }
    else if (op == "revoke") { ...n, granted: false, revoked: true }
    else if (op == "authorize") { ...n, granted: true }
    else if (op == "abort") { ...n, phase: "done" }
    else if (op == "prepare") { ...n, phase: "prepared" }
    else if (op == "stage" or op == "move") { ...n, edit: op }
    else if (op == "restore") { ...n, edit: "" }
    else if (op == "rightRead") {
      val p = foldRows(s.head, 7)
      { ...n, right: { k: 7, edit: "", seen: p, answer: p }, out: p }
    } else if (op == "zero" or op == "credit" or op == "depart")
      { ...n, head: if (op == "depart") { ...s.head, a: 8 }
        else { ...s.head, c: if (op == "zero") 8 else 7, credit: if (op == "zero") 0 else 60 } }
    else if (op == "read7" or op == "read8") {
      val k = if (op == "read7") 7 else 8
      val result = foldRows(prefix(s.base, s.edit), k)
      val r = { k: k, edit: s.edit, seen: foldRows(s.base, k), answer: result }
      if (s.x.k == 0) { ...n, x: r, out: result } else { ...n, y: r, out: result }
    } else if (op == "publish") {
      val home = s.edit == ""
      val admit = not(s.revoked) and (s.head == s.base or (home and defect == "home") or
        (holds(s.x, s) and holds(s.y, s)))
      if (admit) { ...n, phase: "done", head: prefix(s.head, s.edit),
        effects: s.effects + (if (home) 1 else 0) }
      else { ...n, phase: "lost" }
    } else n
  }

  // Replay each recorded observation over the receiving source rows with
  // the edit in force THEN, independently of the probe comparison.
  pure def valid(r: Read, rows: Rows): bool =
    r.k == 0 or r.answer == foldRows(prefix(rows, r.edit), r.k)
  pure def published(s: St): bool = s.last == "publish" and s.phase == "done"
  pure def lawful(s: St): bool =
    not(s.revoked) and valid(s.x, s.before) and valid(s.y, s.before)
  pure def readsHold(s: St): bool = not(published(s)) or lawful(s)
  pure def clean(s: St): bool = {
    val refused = s.last == "abort" or s.phase == "lost" or
      (s.last == "publish" and not(lawful(s)))
    not(refused) or (s.before == s.head and s.effectsBefore == s.effects)
  }
  pure def progress(s: St): bool = s.last != "publish" or not(lawful(s)) or published(s)
  var s: St
  action init = s' = initial
  action step = {
    nondet op = choices(s).oneOf()
    s' = advance(s, op)
  }
  val PublishedReadsHold = readsHold(s)
  val NoEffectsFromRefusedAttempt = clean(s)
  val Progress = progress(s)
  val Safe = PublishedReadsHold and NoEffectsFromRefusedAttempt and Progress
  val witnessTwoReads = s.phase == "open" and s.x.k == 7 and s.right.k == 7 and s.head == seed
  val witnessNegative = s.phase == "lost" and s.x.k == 8 and s.x.seen == zero and
    s.head.c == 8 and not(s.revoked)
  val witnessLosing = s.phase == "lost" and s.x.k == 7 and s.head.a == 8 and not(s.revoked)
  val witnessRebase = published(s) and s.base == seed and s.head.c == 8 and
    s.x.k == 7 and s.head.price == -60
  val witnessProgress = witnessRebase and s.x.answer.sum == 40
}
module DraftReads { import GroupDraft(defect = "").* }
module IgnoreEmpty { import GroupDraft(defect = "empty").* }
module CompareCandidate { import GroupDraft(defect = "candidate").* }
module DropDeparture { import GroupDraft(defect = "departure").* }
module SkipHome { import GroupDraft(defect = "home").* }

module GroupDraftTrace {
  import GroupDraft(defect = "") as M
  type State = { op: str, phase: str, count: int, sum: int,
    count7: int, sum7: int, count8: int, sum8: int }
  var model: M::St
  action start = model' = M::initial
  action init = start
  action step = model' = model
  action replay(o: State): bool = all {
    M::choices(model).contains(o.op),
    model' = M::advance(model, o.op)
  }
  def matches(o: State): bool = and {
    M::readsHold(model), M::clean(model), M::progress(model),
    model.last == o.op, model.phase == o.phase,
    model.out == { count: o.count, sum: o.sum },
    M::foldRows(model.head, 7) == { count: o.count7, sum: o.sum7 },
    M::foldRows(model.head, 8) == { count: o.count8, sum: o.sum8 }
  }
}
