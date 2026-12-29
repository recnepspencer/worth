// Assumptions & Code-Path Map
// Semantic git of `worth_relational`: concurrent commits under the writer
// fence, undo and redo, forks and structural merges, as `Home::commit`,
// `Home::undo`/`redo`, `Home::fork` and `Home::merge_branch` implement them.
//
// Two keys hold counters. A transaction prepared on main reads one key and
// writes it incremented; the fence admits it only if the key's stamp is
// unchanged (`CHECK_READS`) and the branch was not rewound since it was
// prepared (`CHECK_REWINDS`) — an undo, redo or fast-forward bumps
// `rewinds`. A merge is three-way against the last merge base and refuses
// when both sides changed a key differently (`SURFACE_CONFLICTS`).
//
// Safety: no increment is ever lost (`noLostUpdate`), an undo is discarded
// only by a commit prepared after it (`undoNotSilentlyDiscarded`), and a merge
// never overwrites a concurrent edit (`mergeKeepsConcurrentEdits`).
//
// Assumptions & Code-Path Map
//
// System guarantee: `Safe` — no lost update under the writer fence, no
// silently discarded undo, no merge overwriting a concurrent edit.
//
// Assumptions:
//   A1 The writer fence re-validates every read stamp at commit:
//      `Home::commit` (crates/worth-home/src/session.rs) through the
//      commit fence (crates/worth-relational/src/commit/fence.rs); mutant
//      `AdmitsStaleReads`.
//   A2 Undo, redo and fast-forward move the branch's rewind counter
//      (`BranchRef::rewinds`, crates/worth-relational/src/git/branch_ref.rs) and a
//      transaction prepared before a rewind is refused by the commit fence
//      (crates/worth-relational/src/commit/fence.rs,
//      crates/worth-relational/src/commit/tx.rs): `Home::undo`, `Home::redo`
//      (crates/worth-home/src/git.rs); mutant `IgnoresRewinds`.
//   A3 A merge is three-way against the recorded merge base and surfaces a
//      conflict when both sides changed a key differently:
//      `Home::merge_branch` (crates/worth-home/src/merging.rs); mutant
//      `MergesOverConflicts`.
//   A4 Environment: two keys, two transactions, one fork; values are
//      counters, so "changed" is value inequality against the base.
//   Reachability: `witnessThreeWayMerge`, `witnessMergeConflict`,
//   `witnessStaleCommitFenced` and `witnessRewoundCommitFenced` are
//   witnessed by `run_quint.py witness`.
//
// Modeled Rust paths:
//   crates/worth-home/src/session.rs: Home::commit
//   crates/worth-relational/src/commit/fence.rs: the read-stamp and rewind
//     fence
//   crates/worth-home/src/git.rs: Home::undo, Home::redo
//   crates/worth-home/src/noted.rs: Home::fork
//   crates/worth-home/src/merging.rs: Home::merge_branch
//   (driven by crates/worth-home/tests/suite/quint_traces.rs, whose
//   trace `SemanticGitTrace` replays from `conformance/semantic_git.itf.json`)
//
// Unmodeled Rust paths (outside this model's boundary):
//   rebase: worth-relational exposes no rebase; the closest path,
//   `Home::cherry_pick` (crates/worth-home/src/replay.rs), is unmodeled, as are
//   head-expecting commits (`Tx::expect_head`,
//   crates/worth-relational/src/commit/expect.rs), protected and environment forks,
//   structural (schema, index, derived) merges beyond two counter keys, branch
//   protection and merge governance (crates/worth-authz/src/governance),
//   durability policies and persistence across reopen, and authorization of
//   the writer.
//
// Conformance: `crates/worth-home/tests/suite/quint_traces.rs` drives a
// real home through a fixed script and requires its ITF trace to equal
// `conformance/semantic_git.itf.json`; `run_quint.py trace` replays that
// file through `SemanticGitTrace`.
//
// ITF trace history_heads.itf.json
// ITF trace reviewed_revert.itf.json
// ITF trace scope_move.itf.json
// Rust witnesses:
//   crates/worth-home/tests/suite/quint_traces.rs::semantic_git_history_matches_the_quint_trace
//   crates/worth-home/tests/suite/quint_traces/scope_move.rs::the_scope_move_trace_matches_both_cluster_placements_and_merge_outcomes
//   crates/worth-home/tests/suite/reviewed_revert/trace.rs::both_media_match_every_review_transition
module SemanticGitVerify {
  const CHECK_READS: bool
  const CHECK_REWINDS: bool
  const SURFACE_CONFLICTS: bool

  // A tip: counter values, the increments it holds (ghost), the stamp
  // of each key's last write, and the commits in its history.
  type Snap = { v1: int, v2: int, c1: int, c2: int, s1: int, s2: int, line: Set[int] }
  type Branch = { tip: Snap, undo: List[Snap], redo: List[Snap], rewinds: int }
  type Tx = { live: bool, key: int, seenValue: int, seenStamp: int, rewinds: int }
  type St = {
    main: Branch, fork: Branch, forked: bool, base: Snap,
    t1: Tx, t2: Tx, clock: int, serial: int, outcome: str,
    redoLost: bool, mergeBad: bool,
    // Ghost: the operation that produced this state.
    last: str,
  }

  pure val noTx: Tx = { live: false, key: 0, seenValue: 0, seenStamp: 0, rewinds: 0 }
  pure val start: Snap = { v1: 0, v2: 0, c1: 0, c2: 0, s1: 1, s2: 2, line: Set(0) }
  pure val fresh: Branch = { tip: start, undo: List(), redo: List(), rewinds: 0 }
  pure val initial: St = {
    main: fresh, fork: fresh, forked: false, base: start, t1: noTx, t2: noTx,
    clock: 2, serial: 1, outcome: "none", redoLost: false, mergeBad: false, last: "open",
  }

  pure def value(s: Snap, k: int): int = if (k == 1) s.v1 else s.v2
  pure def stampOf(s: Snap, k: int): int = if (k == 1) s.s1 else s.s2

  // Writes `v` at key `k`, counting `counted` more increments.
  pure def write(s: Snap, k: int, v: int, counted: int, stamp: int, id: int): Snap =
    val written = { ...s, line: s.line.union(Set(id)) }
    if (k == 1) { ...written, v1: v, c1: s.c1 + counted, s1: stamp }
    else { ...written, v2: v, c2: s.c2 + counted, s2: stamp }

  pure def commitOn(b: Branch, tip: Snap): Branch =
    { ...b, tip: tip, undo: b.undo.append(b.tip), redo: List() }

  pure def tx(st: St, t: int): Tx = if (t == 1) st.t1 else st.t2
  pure def setTx(st: St, t: int, x: Tx): St = if (t == 1) { ...st, t1: x } else { ...st, t2: x }

  pure def act(st: St, k: int): St =
    val tip = write(st.main.tip, k, value(st.main.tip, k) + 1, 1, st.clock + 1, st.serial)
    { ...st, main: commitOn(st.main, tip), clock: st.clock + 1, serial: st.serial + 1, outcome: "ok" }

  pure def actOnFork(st: St, k: int): St =
    if (not(st.forked)) { ...st, outcome: "none" }
    else
      val tip = write(st.fork.tip, k, value(st.fork.tip, k) + 1, 1, st.clock + 1, st.serial)
      { ...st, fork: commitOn(st.fork, tip), clock: st.clock + 1, serial: st.serial + 1, outcome: "ok" }

  pure def prepare(st: St, t: int, k: int): St =
    val h = st.main.tip
    setTx({ ...st, outcome: "ok" }, t,
      { live: true, key: k, seenValue: value(h, k), seenStamp: stampOf(h, k), rewinds: st.main.rewinds })

  pure def commit(st: St, t: int): St =
    val x = tx(st, t)
    val done = setTx(st, t, noTx)
    if (not(x.live)) { ...st, outcome: "none" }
    else if (CHECK_REWINDS and x.rewinds != st.main.rewinds) { ...done, outcome: "rewound" }
    else if (CHECK_READS and stampOf(st.main.tip, x.key) != x.seenStamp) { ...done, outcome: "stale" }
    else
      val tip = write(st.main.tip, x.key, x.seenValue + 1, 1, st.clock + 1, st.serial)
      val lost = st.main.redo.length() > 0 and x.rewinds != st.main.rewinds
      { ...done, main: commitOn(st.main, tip), clock: st.clock + 1, serial: st.serial + 1, outcome: "ok",
        redoLost: st.redoLost or lost }

  pure def undo(st: St): St =
    val b = st.main
    if (b.undo.length() == 0) { ...st, outcome: "none" }
    else
      val back = b.undo[b.undo.length() - 1]
      { ...st, outcome: "ok", main: { tip: back, undo: b.undo.slice(0, b.undo.length() - 1),
        redo: b.redo.append(b.tip), rewinds: b.rewinds + 1 } }

  pure def redo(st: St): St =
    val b = st.main
    if (b.redo.length() == 0) { ...st, outcome: "none" }
    else
      val again = b.redo[b.redo.length() - 1]
      { ...st, outcome: "ok", main: { tip: again, undo: b.undo.append(b.tip),
        redo: b.redo.slice(0, b.redo.length() - 1), rewinds: b.rewinds + 1 } }

  // A fork starts at main's tip with main's history.
  pure def forkMain(st: St): St =
    { ...st, outcome: "ok", forked: true, base: st.main.tip,
      fork: { tip: st.main.tip, undo: st.main.undo, redo: List(), rewinds: 0 } }

  pure def changed(s: Snap, base: Snap, k: int): bool = value(s, k) != value(base, k)

  pure def conflicted(ours: Snap, theirs: Snap, base: Snap, k: int): bool =
    changed(ours, base, k) and changed(theirs, base, k) and value(ours, k) != value(theirs, k)

  // Takes the source's change of key `k`, or keeps main's.
  pure def mergedKey(into: Snap, ours: Snap, theirs: Snap, base: Snap, k: int, stamp: int, id: int): Snap =
    if (changed(theirs, base, k)) write(into, k, value(theirs, k), 0, stamp, id) else into

  pure def merge(st: St): St =
    val ours = st.main.tip
    val theirs = st.fork.tip
    if (not(st.forked) or theirs.line.subseteq(ours.line)) { ...st, outcome: "none" }
    else if (ours.line.subseteq(theirs.line))
      // Fast-forward: main takes the source tip and its history.
      { ...st, outcome: "ok", base: theirs,
        main: { tip: theirs, undo: st.fork.undo, redo: List(), rewinds: st.main.rewinds + 1 } }
    else if (SURFACE_CONFLICTS and (conflicted(ours, theirs, st.base, 1) or conflicted(ours, theirs, st.base, 2)))
      { ...st, outcome: "conflict" }
    else
      val one = mergedKey(ours, ours, theirs, st.base, 1, st.clock + 1, st.serial)
      val both = mergedKey(one, ours, theirs, st.base, 2, st.clock + 1, st.serial)
      val tip = { ...both, c1: both.v1, c2: both.v2, line: ours.line.union(theirs.line).union(Set(st.serial)) }
      val bad = Set(1, 2).exists(k => changed(ours, st.base, k) and value(tip, k) != value(ours, k)
        and value(theirs, k) != value(ours, k))
      { ...st, outcome: "ok", base: theirs, main: commitOn(st.main, tip), clock: st.clock + 1,
        serial: st.serial + 1, mergeBad: st.mergeBad or bad }

  pure def apply(st: St, op: str, key: int, t: int): St = { ...applied(st, op, key, t), last: op }

  pure def applied(st: St, op: str, key: int, t: int): St =
    if (op == "act") act(st, key)
    else if (op == "prepare") prepare(st, t, key)
    else if (op == "commit") commit(st, t)
    else if (op == "undo") undo(st)
    else if (op == "redo") redo(st)
    else if (op == "fork") forkMain(st)
    else if (op == "fact") actOnFork(st, key)
    else merge(st)

  var s: St

  action init = s' = initial
  action step = {
    nondet op = Set("act", "prepare", "commit", "undo", "redo", "fork", "fact", "merge").oneOf()
    nondet key = Set(1, 2).oneOf()
    nondet t = Set(1, 2).oneOf()
    s' = apply(s, op, key, t)
  }

  pure def noLostUpdate(st: St): bool = st.main.tip.v1 == st.main.tip.c1 and st.main.tip.v2 == st.main.tip.c2
  pure def undoNotSilentlyDiscarded(st: St): bool = not(st.redoLost)
  pure def mergeKeepsConcurrentEdits(st: St): bool = not(st.mergeBad)
  pure def safe(st: St): bool = noLostUpdate(st) and undoNotSilentlyDiscarded(st) and mergeKeepsConcurrentEdits(st)
  val Safe = safe(s)

  // Witnesses: a true three-way merge (not a fast-forward), a merge refused
  // over a conflict, and a prepared commit fenced for a stale read and for
  // a rewind (undo, redo or fast-forward) since it was prepared.
  val witnessThreeWayMerge = s.last == "merge" and s.outcome == "ok" and s.main.tip != s.fork.tip
  val witnessMergeConflict = s.last == "merge" and s.outcome == "conflict"
  val witnessStaleCommitFenced = s.last == "commit" and s.outcome == "stale"
  val witnessRewoundCommitFenced = s.last == "commit" and s.outcome == "rewound"
}

module SemanticGit {
  import SemanticGitVerify(CHECK_READS = true, CHECK_REWINDS = true, SURFACE_CONFLICTS = true).*
}

module AdmitsStaleReads {
  import SemanticGitVerify(CHECK_READS = false, CHECK_REWINDS = true, SURFACE_CONFLICTS = true).*
}

module IgnoresRewinds {
  import SemanticGitVerify(CHECK_READS = true, CHECK_REWINDS = false, SURFACE_CONFLICTS = true).*
}

module MergesOverConflicts {
  import SemanticGitVerify(CHECK_READS = true, CHECK_REWINDS = true, SURFACE_CONFLICTS = false).*
}

// Replays what a real home reported: each state is one operation, its
// outcome, and main's and the fork's counter values after it.
module SemanticGitTrace {
  import SemanticGitVerify(CHECK_READS = true, CHECK_REWINDS = true, SURFACE_CONFLICTS = true) as Model
  type State = { op: str, key: int, tx: int, outcome: str, v1: int, v2: int, f1: int, f2: int }
  var model: Model::St
  var trace: State
  pure def observe(st: Model::St, op: str, key: int, t: int): State = {
    op: op, key: key, tx: t, outcome: st.outcome, v1: st.main.tip.v1, v2: st.main.tip.v2,
    f1: if (st.forked) st.fork.tip.v1 else 0, f2: if (st.forked) st.fork.tip.v2 else 0,
  }
  action start = all {
    model' = Model::initial,
    trace' = observe(Model::initial, "open", 0, 0),
  }
  action init = start
  action step = all { model' = model, trace' = trace }
  action replay(o: State): bool = {
    val after = Model::apply(model, o.op, o.key, o.tx)
    all { model' = after, trace' = observe(after, o.op, o.key, o.tx) }
  }
  def matches(o: State): bool = trace == o and Model::safe(model)
}

// Assumptions & Code-Path Map
// Safe checks directory agreement with both physical clusters and the
// outcome of a concurrent edit. One branch edits a field while the other
// moves a row. Scopes 0 and 1 share cluster 0, scope 2 uses cluster 1.
// Each nonempty bundle holds presence, one authored and one derived row.
// Environment: one fork at base, no deletion, fixed schema and authority.
// Tx::move_scope (crates/worth-relational/src/commit/tx_scope.rs) removes every
// old row (LeavesOldRows). Placements::decide
// (crates/worth-relational/src/git/placement.rs) refuses a concurrent edit only
// across clusters (IgnoresPlacement, RefusesLocalEdit). merge_rows in
// crates/worth-relational/src/git/merge.rs takes the source directory and keeps
// the target edit. ScopeMoveTrace replays the observations of
// crates/worth-home/tests/suite/quint_traces/scope_move.rs. Both merge witnesses
// and the move witness exercise these rules. The model excludes manual
// resolutions, other field policies and recovery.
module ScopeMoveVerify {
  const CLEAR_OLD: bool
  const CHECK_PLACEMENT: bool
  const REFUSE_LOCAL: bool
  type Bundle = { scope: int, left: int, right: int, value: int }
  type Pair = { main: Bundle, fork: Bundle, outcome: str }
  pure val base: Bundle = { scope: 0, left: 3, right: 0, value: 1 }
  pure val initial: Pair = { main: base, fork: base, outcome: "open" }

  pure def move(row: Bundle, dest: int): Bundle =
    if (dest == 1) { ...row, scope: dest }
    else { ...row, scope: dest, left: if (CLEAR_OLD) 0 else row.left, right: row.left }

  pure def merge(st: Pair): Pair =
    val rekey = st.fork.right != base.right
    val edited = st.main.value != base.value
    if (edited and ((rekey and CHECK_PLACEMENT) or (not(rekey) and REFUSE_LOCAL)))
      { ...st, outcome: "PlacementConflict" }
    else
      val merged = if (rekey) st.fork else { ...st.main, scope: st.fork.scope }
      { ...st, main: merged, outcome: "merged" }

  pure def apply(st: Pair, op: str, dest: int): Pair =
    if (op == "open") initial
    else if (op == "MoveScope") { ...st, fork: move(st.fork, dest), outcome: "moved" }
    else if (op == "edit") { ...st, main: { ...st.main, value: 2 }, outcome: "edited" }
    else merge(st)

  var s: Pair
  action init = s' = initial
  action MoveScope = {
    nondet dest = Set(1, 2).oneOf()
    all { s.fork.scope == 0, s' = apply(s, "MoveScope", dest) }
  }
  action step = any {
    MoveScope,
    all { s.main.value == 1, s' = apply(s, "edit", 0) },
    all { s.fork.scope != 0, s.main.value == 2, s.outcome != "merged",
          s' = apply(s, "merge", 0) },
    init,
  }
  pure def placed(row: Bundle): bool =
    if (row.scope == 2) row.left == 0 and row.right == 3
    else row.left == 3 and row.right == 0
  pure def safe(st: Pair): bool = all {
    placed(st.main), placed(st.fork),
    st.outcome == "merged" implies (st.fork.scope == 1 and st.main.scope == 1 and st.main.value == 2),
    st.outcome == "PlacementConflict" implies (st.fork.scope == 2 and st.main.scope == 0 and st.main.value == 2),
  }
  val Safe = safe(s)
  val witnessClusterRekey = s.fork.scope == 2 and s.fork.left == 0
  val witnessLocalMerge = s.outcome == "merged"
  val witnessPlacementConflict = s.outcome == "PlacementConflict"
}

module ScopeMove {
  import ScopeMoveVerify(CLEAR_OLD = true, CHECK_PLACEMENT = true, REFUSE_LOCAL = false).*
}
module LeavesOldRows {
  import ScopeMoveVerify(CLEAR_OLD = false, CHECK_PLACEMENT = true, REFUSE_LOCAL = false).*
}
module IgnoresPlacement {
  import ScopeMoveVerify(CLEAR_OLD = true, CHECK_PLACEMENT = false, REFUSE_LOCAL = false).*
}
module RefusesLocalEdit {
  import ScopeMoveVerify(CLEAR_OLD = true, CHECK_PLACEMENT = true, REFUSE_LOCAL = true).*
}
module ScopeMoveTrace {
  import ScopeMoveVerify(CLEAR_OLD = true, CHECK_PLACEMENT = true, REFUSE_LOCAL = false) as Model
  type State = { op: str, dest: int, outcome: str, scope: int, left: int, right: int, value: int,
                 forkScope: int, forkLeft: int, forkRight: int, forkValue: int }
  var model: Model::Pair
  var trace: State
  pure def observe(st: Model::Pair, op: str, dest: int): State = {
    op: op, dest: dest, outcome: st.outcome, scope: st.main.scope, left: st.main.left,
    right: st.main.right, value: st.main.value, forkScope: st.fork.scope,
    forkLeft: st.fork.left, forkRight: st.fork.right, forkValue: st.fork.value,
  }
  action start = all {
    model' = Model::initial, trace' = observe(Model::initial, "open", 0),
  }
  action init = start
  action step = all { model' = model, trace' = trace }
  action replay(o: State): bool = {
    val after = Model::apply(model, o.op, o.dest)
    all { model' = after, trace' = observe(after, o.op, o.dest) }
  }
  def matches(o: State): bool = trace == o and Model::safe(model)
}

// Assumptions & Code-Path Map
// Safe: a published reversal preserves the competing writer's sibling,
// inspected choice, first parent and origin. Home::review_revert and
// RevertPlan::choose/inspect (crates/worth-home/src/replay/review.rs) issue the
// target generation and the private answer. Submission::decide (crates/worth-home/src/session.rs)
// rechecks generation (IgnoresReviewGeneration, witnessReturnedHeadRefusal)
// and custody_admits (crates/worth-home/src/replay.rs, SkipsDeliveryCheck, witnessCustodyRefusal).
// witnessResolvedAppend exercises CommitPreview publication and recovery.
// Two writers, one selected edit with a pending effect, one later edit,
// authorized principal, fixed schema. Frame is the durable, still private
// splice. Public land observes cut and installation in one synchronous call.
// Restart takes an intact durable prefix. No hardware, grants, codec, or
// producer model here. Real RAM/Directory observations in worth-home
// crates/worth-home/tests/suite/reviewed_revert/trace.rs normalize generation to the first row.
module RevertProtocol {
  const GENERATION: bool
  const CUSTODY: bool
  type St = { phase:int, head:int, gen:int, seen:int, x:int, sibling:int,
    shown:int, sent:bool, frame:bool, origin:int, parent:int, reply:str }
  pure val initial: St = { phase:0, head:1, gen:0, seen:0, x:2, sibling:0,
    shown:0, sent:false, frame:false, origin:0, parent:0, reply:"" }
  pure def legalOp(s:St, op:str):bool =
    if (op == "select") s.phase == 0
    else if (op == "later") s.phase == 1
    else if (op == "review") s.phase == 2 and s.head == 3 and not(s.sent)
    else if (op == "restore") s.phase == 3
    else if (op == "keep") s.phase == 3
    else if (op == "inspect") s.phase == 4
    else if (op == "discard") s.phase == 5 and s.head == 3 and not(s.sent)
    else if (op == "away") s.phase == 5 and s.head == 3
    else if (op == "back") s.phase == 5 and s.head == 2
    else if (op == "deliver") s.phase == 5 and not(s.sent)
    else if (op == "publish") s.phase == 5
    else if (op == "install") s.frame
    else if (op == "restart") s.phase >= 5
    else false
  pure def install(s:St):St = { ...s, phase:7, head:4, gen:s.gen+1, frame:false,
    x:s.shown, parent:s.head, origin:2, reply:"append" }
  pure def advance(s:St, op:str):St =
    if (op == "select") { ...s, phase:1, head:2, gen:1, x:3 }
    else if (op == "later") { ...s, phase:2, head:3, gen:2, x:4, sibling:9 }
    else if (op == "review") { ...s, phase:3, seen:s.gen, shown:0, reply:"" }
    else if (op == "restore") { ...s, phase:4, shown:2 }
    else if (op == "keep") { ...s, phase:4, shown:4 }
    else if (op == "inspect") { ...s, phase:5 }
    else if (op == "discard") { ...s, phase:2, shown:0 }
    else if (op == "away") { ...s, gen:s.gen+1, head:2, x:3, sibling:0 }
    else if (op == "back") { ...s, gen:s.gen+1, head:3, x:4, sibling:9 }
    else if (op == "deliver") { ...s, sent:true }
    else if (op == "publish")
          if (s.head != 3 or (GENERATION and s.gen != s.seen)) { ...s, phase:7, reply:"stale" }
          else if (CUSTODY and s.sent) { ...s, phase:7, reply:"sent" }
          else if (s.shown == s.x) { ...s, phase:7, reply:"unchanged" }
          else { ...s, phase:6, frame:true }
    else if (op == "install") install(s)
    else if (op == "restart") if (s.frame) { ...install(s), reply:"reopen" } else { ...s, phase:7, reply:"reopen" }
    else s
  pure def safe(s:St):bool = and {
    s.frame implies (s.gen == s.seen and not(s.sent) and s.head == 3),
    (s.head == 4) implies (s.parent == 3 and s.origin == 2 and s.x == s.shown and
      s.sibling == 9 and s.gen == s.seen + 1 and not(s.sent)),
    (s.reply == "unchanged") implies (s.gen == s.seen and not(s.sent)),
  }
  var s:St
  action init = s' = initial
  action step = {
    nondet op = Set("select","later","review","restore","keep","inspect","discard",
      "away","back","deliver","publish","install","restart").oneOf()
    all { legalOp(s,op), s' = advance(s,op) }
  }
  val Safe = safe(s)
  val witnessResolvedAppend = s.reply == "append"
  val witnessCustodyRefusal = s.reply == "sent"
  val witnessReturnedHeadRefusal = s.reply == "stale" and s.head == 3
}
module ReviewedRevert { import RevertProtocol(GENERATION=true,CUSTODY=true).* }
module IgnoresReviewGeneration { import RevertProtocol(GENERATION=false,CUSTODY=true).* }
module SkipsDeliveryCheck { import RevertProtocol(GENERATION=true,CUSTODY=false).* }
module ReviewedRevertTrace {
  import RevertProtocol(GENERATION=true,CUSTODY=true) as R
  type State = { op:str, head:int, gen:int, x:int, sibling:int, shown:int,
    sent:bool, origin:int, parent:int, reply:str }
  var model:R::St
  var last:str
  action start = all { model' = R::initial, last' = "open" }
  action init = start
  action step = all { model' = model, last' = last }
  action replay(o:State): bool = {
    val a = R::advance(model,o.op)
    all {
      (o.op == "open" and model.reply == "reopen") or R::legalOp(model,o.op),
      R::safe(a),
      model' = if (o.op == "open") R::initial else if (a.frame) R::install(a) else a,
      last' = o.op,
    }
  }
  def matches(o:State):bool = R::safe(model) and o == {
    op:last, head:model.head, gen:model.gen, x:model.x, sibling:model.sibling,
    shown:if (model.phase < 5) 0 else model.shown, sent:model.sent,
    origin:model.origin, parent:model.parent, reply:model.reply }
}

// History movements on two live lines in one home. The target starts
// rewound one group, the source at that group's parent. Observe models
// reading both references before joining the lane. Peer operations may
// land before the decision in Home::undone / Home::redo (crates/worth-home/src/git.rs).
// The two commit numbers abstract a single undoable group. Grants, line
// retirement, retention and session selection are outside this protocol.
// The ghost 'wrong' records a publication from stale input. Real observations
// in crates/worth-home/tests/suite/quint_traces/history_heads.rs::stale_history_fences_match_the_quint_trace
// normalize generations to the opening references. Each apply is one atomic decision or peer step.
module HistoryFences {
  const GENERATION: bool
  const IN_LANE: bool
  const TARGET: bool
  type Head = { id:int, gen:int }
  type St = { src:Head, dst:Head, seenSrc:Head, seenDst:Head, reply:str, wrong:bool }
  pure val base:Head = { id:0, gen:0 }
  pure val initial:St = { src:base, dst:base, seenSrc:base, seenDst:base, reply:"open", wrong:false }
  pure def moved(h:Head):Head = { id:1-h.id, gen:h.gen+1 }
  pure def accepts(now:Head, seen:Head):bool =
    not(IN_LANE) or (now.id == seen.id and (not(GENERATION) or now.gen == seen.gen))
  pure def legal(st:St, op:str):bool =
    if (op == "redo") st.seenSrc.id == 0 and st.seenDst.id == 0
    else if (op == "undo") st.seenDst.id == 1
    else Set("observe","peer","source").contains(op)
  pure def apply(st:St, op:str):St =
    if (op == "observe") { ...st, seenSrc:st.src, seenDst:st.dst, reply:"seen" }
    else if (op == "peer") { ...st, dst:moved(st.dst), reply:"peer" }
    else if (op == "source") { ...st, src:moved(st.src), reply:"source" }
    else {
      val redo = op == "redo"
      val srcOk = not(redo) or accepts(st.src,st.seenSrc)
      val dstOk = (redo and not(TARGET)) or accepts(st.dst,st.seenDst)
      if (not(srcOk and dstOk)) { ...st, reply:"stale" }
      else if ((redo and st.dst.id != 0) or (not(redo) and st.dst.id != 1)) { ...st, reply:"empty" }
      else { ...st, dst:moved(st.dst), reply:"moved",
        wrong:st.wrong or st.dst != st.seenDst or (redo and st.src != st.seenSrc) }
    }
  pure def safe(st:St):bool = not(st.wrong) and st.reply != "empty"
  var s:St
  action init = s' = initial
  action step = {
    nondet op = Set("observe","peer","source","undo","redo").oneOf()
    all { legal(s,op), s' = apply(s,op) }
  }
  val Safe = safe(s)
  val witnessReturnedTarget = s.reply == "stale" and s.dst.id == s.seenDst.id and s.dst.gen != s.seenDst.gen
  val witnessSourceChanged = s.reply == "stale" and s.src != s.seenSrc and s.dst == s.seenDst
  val witnessUndo = s.reply == "moved" and s.dst.id == 0
  val witnessRedo = s.reply == "moved" and s.dst.id == 1
}
module ExpectedMoves { import HistoryFences(GENERATION=true,IN_LANE=true,TARGET=true).* }
module CommitOnlyMove { import HistoryFences(GENERATION=false,IN_LANE=true,TARGET=true).* }
module CompareBeforeLane { import HistoryFences(GENERATION=true,IN_LANE=false,TARGET=true).* }
module CompareOnlyFrom { import HistoryFences(GENERATION=true,IN_LANE=true,TARGET=false).* }
module HistoryHeadsTrace {
  import HistoryFences(GENERATION=true,IN_LANE=true,TARGET=true) as H
  type State = { op:str, src:int, srcGen:int, dst:int, dstGen:int, reply:str }
  var model:H::St
  var last:str
  action start = all { model' = H::initial, last' = "open" }
  action init = start
  action step = all { model' = model, last' = last }
  action replay(o:State):bool = all {
    H::legal(model,o.op), model' = H::apply(model,o.op), last' = o.op,
  }
  def matches(o:State):bool = H::safe(model) and o == {
    op:last, src:model.src.id, srcGen:model.src.gen, dst:model.dst.id, dstGen:model.dst.gen, reply:model.reply }
}
