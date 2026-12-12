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
//      `Home::commit` (crates/worth-relational/src/home/mod.rs) through the
//      commit fence (commit/fence.rs); mutant `AdmitsStaleReads`.
//   A2 Undo, redo and fast-forward move the branch's rewind counter
//      (`BranchRef::rewinds`, git/branch_ref.rs) and a transaction prepared
//      before a rewind is refused by the commit fence (commit/fence.rs,
//      commit/tx.rs): `Home::undo`, `Home::redo` (home/git.rs); mutant
//      `IgnoresRewinds`.
//   A3 A merge is three-way against the recorded merge base and surfaces a
//      conflict when both sides changed a key differently:
//      `Home::merge_branch` (home/merging.rs); mutant `MergesOverConflicts`.
//   A4 Environment: two keys, two transactions, one fork; values are
//      counters, so "changed" is value inequality against the base.
//   Reachability: `witnessThreeWayMerge`, `witnessMergeConflict`,
//   `witnessStaleCommitFenced` and `witnessRewoundCommitFenced` are
//   witnessed by `run_quint.py witness`.
//
// Modeled Rust paths:
//   crates/worth-relational/src/home/mod.rs: Home::commit
//   crates/worth-relational/src/commit/fence.rs: the read-stamp and rewind
//     fence
//   crates/worth-relational/src/home/git.rs: Home::fork, undo, redo
//   crates/worth-relational/src/home/merging.rs: Home::merge_branch
//   (driven by crates/worth-relational/tests/suite/quint_traces.rs, whose
//   trace `SemanticGitTrace` replays from `conformance/semantic_git.itf.json`)
//
// Unmodeled Rust paths (outside this model's boundary):
//   rebase: worth-relational exposes no rebase; the closest path,
//   `Home::cherry_pick` (home/replay.rs), is unmodeled, as are
//   `Home::commit_expected` (home/git.rs), `Home::fork_under`, structural
//   (schema, index, derived) merges beyond two counter keys, branch
//   protection and merge governance (crates/worth-authz/src/governance/**),
//   durability policies and persistence across reopen, and authorization of
//   the writer.
//
// Conformance: `tests/suite/quint_traces.rs` in worth-relational drives a
// real home through a fixed script and requires its ITF trace to equal
// `conformance/semantic_git.itf.json`; `run_quint.py trace` replays that
// file through `SemanticGitTrace`.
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
// Tx::move_scope (commit/tx_scope.rs) removes every old row (LeavesOldRows).
// Placements::decide (git/placement.rs) refuses a concurrent edit only
// across clusters (IgnoresPlacement, RefusesLocalEdit). merge_rows in
// git/merge.rs takes the source directory and keeps the target edit.
// ScopeMoveTrace replays the observations of tests/suite/quint_traces/scope_move.rs.
// Both merge witnesses and the move witness exercise these rules. The
// model excludes manual resolutions, other field policies and recovery.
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

// Assumptions & Code-Path Map - reviewed graph publication.
// Safe: the reviewer sees a fresh total and only the exact reviewed graph
// lands. Threats: importing either branch's stale total, publishing a changed
// recomputation, and publishing after refusal. Diverged starts after the
// actual public fixture's edits (5,2) and (1,6) from (1,2). Both totals
// equal 7. Only the independently merged inputs imply 11 and two names.
// Graphs::run and Home::reviewed produce the candidate, seal compares the
// settled digest, and undo/redo select immutable snapshots. Drift changes
// the callback under fixed heads. The model assumes collision resistance,
// atomic root publication and a disclosed order. It abstracts away the wire,
// ACLs, arbitrary graph shapes, criss-cross resolution and store failures.
module ReviewedGraphVerify {
  const REBUILD: bool
  const BIND: bool
  type State = { op: str, left: int, right: int, total: int, names: int,
                 edges: int, proposed: int, outcome: str }
  pure val initial: State = { op: "diverged", left: 5, right: 2, total: 7,
    names: 1, edges: 1, proposed: 0, outcome: "ok" }
  pure def build(left: int, right: int): int = if (REBUILD) left + right else 7
  pure def allowed(s: State, op: str): bool =
    if (op == "review") s.proposed == 0 and s.right == 2
    else if (op == "undo") s.right == 6
    else if (op == "redo") s.op == "undo"
    else Set("refuse", "drift", "land").contains(op) and s.right == 2 and s.proposed != 0

  pure def apply(s: State, op: str): State =
    val proposed = build(s.left, 6)
    val result = if (op == "drift") proposed + 1 else proposed
    if (op == "review") { ...s, op: op, proposed: proposed, outcome: "ok" }
    else if (op == "refuse") { ...s, op: op, outcome: "refused" }
    else if (op == "undo") { ...initial, op: op, proposed: s.proposed }
    else if (BIND and result != s.proposed) { ...s, op: op, outcome: "changed" }
    else { ...s, op: op, right: 6, total: result, names: 2, edges: 2, outcome: "ok" }

  pure def safe(s: State): bool = all {
    s.total == s.left + s.right,
    s.names == (if (s.total >= 10) 2 else 1), s.edges == s.names,
    s.proposed == 0 or s.proposed == s.left + 6,
    s.right == 6 implies s.proposed == s.total,
    s.op == "refuse" implies (s.outcome == "refused" and s.right == 2),
    s.op == "drift" implies (s.outcome == "changed" and s.right == 2),
  }
  var s: State
  action init = s' = initial
  action step = {
    nondet op = Set("review", "refuse", "drift", "land", "undo", "redo").oneOf()
    all { allowed(s, op), s' = apply(s, op) }
  }
  val Safe = safe(s)
  val witnessRedo = s.op == "redo" and s.total == 11
  val witnessChanged = s.outcome == "changed"
  val witnessRefused = s.outcome == "refused"
}
module ReviewedGraph {
  import ReviewedGraphVerify(REBUILD = true, BIND = true).*
}
module ImportsBranchGraph {
  import ReviewedGraphVerify(REBUILD = false, BIND = true).*
}
module PublishesChangedGraph {
  import ReviewedGraphVerify(REBUILD = true, BIND = false).*
}
module ReviewedGraphTrace {
  import ReviewedGraphVerify(REBUILD = true, BIND = true) as Model
  var model: Model::State
  action start = model' = Model::initial
  action init = start
  action step = model' = model
  action replay(o: Model::State): bool = all {
    Model::allowed(model, o.op), model' = Model::apply(model, o.op)
  }
  def matches(o: Model::State): bool = model == o and Model::safe(model)
}
