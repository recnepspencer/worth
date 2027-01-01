// The session lifecycle of one `worth-query-host` home, as its readers and
// operators see it: grants, revocations and grant windows lapsing; editor
// commits and relation moves (`refile`); an authority write whose commit
// outcome is unknown (`Indeterminate`, the store crashed under it) and the
// reopen that settles it; pinned snapshots; the tier-two memo; watched
// queries under all four policies (immediate, debounce, leading and
// trailing throttle); live aggregates; keyed runs and their retention
// watermark; the durable effect ledger; and schedules firing as their
// definers on their own branches.
//
// One home in two programs: relation-bound (a Drive whose folder grants
// cover the docs filed in them, so a posture names the relation epoch) and
// plain (an Ops home whose grants cover one scope). Three principals: Alice, the
// reader whose observations every surface is checked for; Bob, another
// principal with his own grants, his own branch and his own schedule; and
// an editor with every right. Three row slots on main, Bob's commits on his
// branch, six effect slots and three schedule slots (main's `daily`,
// defined by Alice, and `page`, by the editor; Bob's `daily` on his
// branch: one schedule name on two branches). Time runs in 100 ms ticks;
// watch windows and schedule periods are 1 s.
//
// Every state holds two worlds. Every operation but Bob's applies to both;
// Bob's apply to the second world alone. So the two differ only in Bob's
// hidden rows, branches, grants and schedules, and the second world is the
// one a real home lives in (the one the trace replays).
//
// Assumptions & Code-Path Map
//
// The WatchDelivery configuration below checks the window between the
// release fence and poll independently of the scheduling policy. See its
// Assumptions & Code-Path Map for the second projection and trace.
//
// System guarantee: `safety`, the conjunction of
//   NoStaleRevocationAcrossAllHostSurfaces
//       no memo answer, live-aggregate refresh, watch delivery or pinned
//       read is decided under authority, grant windows or relation edges
//       that have since moved: each equals a fresh disclosed evaluation
//       when it is answered (a live-aggregate refresh that an authority
//       change or commit overlapped answers each row as disclosed at its
//       start or its end, and the next refresh exactly), and a watch
//       re-decides at the first poll after Alice's authority moved, through
//       any policy;
//   PairedTwinWorldS8
//       the two worlds give Alice the same posture, memo hits, watch
//       deliveries and evaluation counts, aggregate totals, pinned reads,
//       merge previews and error outcomes, step by step;
//   HonestWatermarkedIdempotency
//       no keyed run executes twice, no unbounded key is retired, no
//       receipt survives behind the watermark, a replay names only the
//       effects of the run that made its receipt, and no effect is
//       dispatched again unless proven never executed;
//   ScheduleNonJammingAndDefinerIsolation
//       every firing runs as the principal that defined that schedule on
//       that branch, and after a tick no due occurrence on the ticked branch
//       is left unspent, refused or not.
// Checked by `quint run` (random simulation) and by Apalache up to the
// bound in proofs/quint/host/check_models.py; Apalache is evidence only up
// to that bound.
//
// Assumptions:
//   A1 A posture folds only the authority that can decide its principal's
//      reads: Alice's grant rows and the window boundaries her grants have
//      reached, never Bob's; `ReadView::posture` and `posture_of`
//      (crates/worth-relational/src/view/posture.rs) over the authority
//      lanes carried through commits
//      (crates/worth-relational/src/constraints/authority_lanes.rs), the window
//      flags from crates/worth-relational/src/kernel/posture.rs. Mutant
//      `GlobalPostureEpochLeak` folds a home-wide authority counter;
//      `WindowExpiryUntracked` drops the window boundaries.
//   A2 Under a relation-bound policy the posture names the head's relation
//      epoch, which only a commit moving a disclosure-deciding edge or an
//      existing placement advances (`relation_epoch`,
//      crates/worth-relational/src/commit/relation.rs; `ReadView::relation_epoch`,
//      crates/worth-relational/src/view/mod.rs); a data commit or a newly placed
//      row leaves it. So a relation move re-decides the memo, the aggregate, a
//      watch and a snapshot pinned before it, and an edit re-decides only what its
//      row version keys: `Core::open_view`
//      (crates/worth-query-runtime/src/core/fenced.rs), `Pinned::posture`
//      (crates/worth-query-runtime/src/core/pinned.rs). Mutant
//      `RelationMoveSkipsWatchOrPin` leaves the epoch out and keeps the pinned
//      commit's edges.
//   A3 The posture is derived from the very rows the served view reads, with
//      no host shadow record (`Core::open_view` in
//      crates/worth-query-runtime/src/core/fenced.rs returns both from one root), so an authority write whose commit outcome is unknown moves
//      the posture exactly when the served view holds it, and a reopen
//      settles both as the commit landed. Mutant
//      `IndeterminateSkipsPostureAdvance` keeps the posture apart from the
//      view. It trusts hits under the last committed posture even when
//      Home::check_health (crates/worth-home/src/release.rs) refuses
//      to issue the view needed by Engine::settle.
//   A4 A live page evaluates nothing before its first poll, and a poll after
//      its principal's posture moved evaluates at once whatever the pace holds:
//      `LivePage::poll` (crates/worth-query-host/src/live/page.rs) plans the poll
//      with `plan_poll` (crates/worth-query-runtime/src/kernel/pacer_kernel.rs) and
//      `Demand::poll` (crates/worth-query-host/src/live/demand.rs) carries the
//      plan out; the pace's gate is worth-signal's `Temporal::decide`
//      (crates/worth-signal/src/time/temporal.rs). Mutants
//      `WatchPreRevocationReadyCache` (the first page is evaluated when the watch
//      opens) and `WatchHoldsPostureMove` (a posture move waits for the policy).
//   A5 A live fold folds the view its posture was read with: `advance`
//      (crates/worth-query-host/src/live/page.rs) pins one snapshot, takes the
//      posture from it and hands both to `Admitted::update`
//      (crates/worth-query-host/src/live/admitted.rs), which keeps, patches or
//      rebuilds the `Fold` (crates/worth-query-host/src/live/fold.rs); an
//      evaluation the posture moved under is discarded (`admit_page`,
//      crates/worth-query-runtime/src/kernel/pacer_kernel.rs) and its fold rebuilt. The model splits that read into `aggBegin` (the
//      posture) and `aggEnd` (the view) with any step between them, as the
//      evaluation may interleave. Mutant `AggregateViewBeforePosture` reads the
//      view first.
//   A6 A keyed run with no receipt whose key was issued behind the watermark
//      is unknown, never run; an unbounded key is never behind it; a
//      retirement deletes the receipts behind the new watermark with their
//      effect ids: a keyed `Session::act`
//      (crates/worth-query-host/src/session/mod.rs) through `run`
//      (crates/worth-query-host/src/write/keyed.rs),
//      `OpsHome::retire_keyed_runs`
//      (crates/worth-query-ops/src/ops_home/storage.rs),
//      crates/worth-home/src/keyed.rs. Mutants `RetiredWindowedKeyReexecutes`,
//      `UnboundedKeyRetired`, `KeyedEffectsUnprunedResurrection`.
//   A7 Only a pending effect is claimed, and reconciling an uncertain one
//      as still uncertain keeps it uncertain: `Home::drive_effects`
//      and `OpsHome::report_effect` (crates/worth-query-ops/src/ops_home/effects.rs)
//      over `reserve` (crates/worth-home/src/publish/driving.rs), and the report
//      table of crates/worth-relational/src/effects/inbound.rs. Mutant
//      `StillUncertainRedispatches` sends it back to pending.
//   A8 A schedule is stored per branch and name with its definer, fires as
//      that definer, and a refused firing spends its occurrence while the
//      branch's other schedules still fire: `run_schedules`
//      (crates/worth-query-runtime/src/core/schedules.rs). Mutants
//      `ScheduleOwnerGlobalOverwrite` (one definer per name, whatever the branch)
//      and `ScheduleHandlerFailureJamsBranch` (a refusal stops the tick and leaves
//      its occurrence due).
//   A9 Environment: a disclosure fingerprint is a collision-resistant
//      digest of the posture (SHA-256), so equal postures are equal
//      fingerprints and unequal ones differ; an authority commit moves no
//      relation epoch (grants are not relation edges); Bob's commits land
//      only on his branch, which Alice may not read. Hidden commits on a
//      branch Alice may read are no twin difference: the commit log already
//      discloses that they exist.
//   Reachability: normal commits, revocations, relation moves, an
//      indeterminate revocation settled by reopen, a windowed key retired
//      to `IdempotencyUnknown`, an unbounded key surviving retirement, and
//      debounce, leading and trailing throttle deliveries are each witnessed
//      by `run_quint.py witness` (the `witness*` definitions below).
//
// Modeled Rust paths:
//   crates/worth-query-host/src/home/govern.rs: GovernanceTx::grant, GovernanceTx::revoke
//   crates/worth-query-runtime/src/core/fenced.rs: Core::open_view
//   crates/worth-relational/src/view/posture.rs: ReadView::posture
//   crates/worth-relational/src/commit/relation.rs: relation_epoch
//   crates/worth-query-runtime/src/core/pinned.rs: Pinned::posture, view
//   crates/worth-query-host/src/memo/answers/asking.rs: JobContext::ask
//   crates/worth-query-runtime/src/memo/store.rs: MemoStore::acquire
//   crates/worth-query-runtime/src/memo/resident.rs: MemoStore::record
//   crates/worth-query-host/src/live/admitted.rs: Admitted::update
//   crates/worth-query-host/src/live/fold.rs: Fold
//   crates/worth-query-host/src/live/page.rs: LivePage::poll
//   crates/worth-query-host/src/live/demand.rs: Demand::poll
//   crates/worth-query-host/src/session/mod.rs: Session::act
//   crates/worth-query-host/src/write/keyed.rs: run
//   crates/worth-query-ops/src/ops_home/storage.rs: retire_keyed_runs
//   crates/worth-query-ops/src/ops_home/effects.rs: drive_effects, report_effect,
//     due_effects
//   crates/worth-home/src/publish/driving.rs: reserve, finish_send
//   crates/worth-query-runtime/src/core/schedules.rs: run_schedules
//   crates/worth-home/src/keyed.rs, crates/worth-relational/src/effects/inbound.rs
//   (driven by crates/worth-query-open/tests/suite/host_quint_trace/drive.rs and
//   crates/worth-query-open/tests/suite/host_quint_trace/ops.rs,
//   whose traces replay through `HostSessionTrace` from
//   proofs/quint/host/*.itf.json)
//
// Unmodeled Rust paths (outside this model's boundary):
//   groups, delegation chains and branch-scoped lanes (proved in
//   proofs/lean/HostSoundness/PostureSoundness.lean); memo budget eviction
//   (`MemoStore::record` in crates/worth-query-runtime/src/memo/resident.rs, which
//   only drops entries past the budget); paged footprint diffs
//   (crates/worth-query-host/src/memo/answers/asking.rs); window delivery (separate
//   WatchDelivery projection below); field-level withholding and secrets; tier-one
//   producers (proved in Tier1Exposure.lean); merges beyond a preview of Alice's
//   own draft; effect leases, retries and the driver's own crash
//   (crates/worth-relational/src/effects/transition.rs); interval schedules other
//   than collapse-to-one, and the schedule definitions a fork carries from its
//   parent (Bob's branch forks before main defines any); the close fence and
//   holder census (WholeSystemLifecycle.qnt); crash recovery of watches,
//   aggregates and pins, which a reopened home opens afresh.
//
// Conformance: crates/worth-query-open/tests/suite/host_quint_trace/drive.rs and
// crates/worth-query-open/tests/suite/host_quint_trace/ops.rs drive real
// homes (`Home` and `Session` over RAM media and a manual clock)
// through two fixed scripts and require each ITF trace to equal the file
// committed here; `run_quint.py trace` replays them through
// `HostSessionTrace`.
//
// Rust witnesses:
//   crates/worth-query-open/tests/suite/host_quint_trace/drive.rs::a_relation_bound_home_replays_through_the_host_model
//   crates/worth-query-open/tests/suite/host_quint_trace/ops.rs::a_plain_home_replays_through_the_host_model
//   crates/worth-query-open/tests/suite/host_quint_trace/delivery.rs::overflow_rearms_and_revocation_during_delivery_owes_one_more_pass
module HostSessionLifecycle {
  const GLOBAL_EPOCH: bool
  const TRACK_WINDOWS: bool
  const BIND_EPOCH: bool
  const POSTURE_OF_VIEW: bool
  const PREFETCH: bool
  const POSTURE_IMMEDIATE: bool
  const VIEW_FIRST: bool
  const CHECK_WATERMARK: bool
  const RETIRE_UNBOUNDED: bool
  const PRUNE_EFFECTS: bool
  const STILL_RESETS: bool
  const OWNER_BY_NAME: bool
  const JAM_ON_REFUSAL: bool
  const FOCUS: int

  pure val ALICE = 0
  pure val BOB = 1
  pure val EDITOR = 2
  pure val MAIN = 0
  pure val SIDE = 1
  pure val IMM = 0
  pure val DEB = 1
  pure val LEAD = 2
  pure val TRAIL = 3
  pure val SPAN = 10
  pure val PERIOD = 10
  pure val START = 10
  pure val UNBOUNDED = 1000000
  pure val ROWS = 0.to(2)
  pure val EFFECTS = 0.to(5)
  pure val SLOTS = 0.to(2)
  pure val ABSENT = -1
  pure val PENDING = 0
  pure val INFLIGHT = 1
  pure val UNCERTAIN = 2
  pure val COMPLETED = 3

  type Post = { changes: int, passed: int, edges: int, global: int }
  type Facts = { present: bool, expires: int, passed: int, edges: int }
  type Row = { live: bool, value: int, folder: int, ver: int }
  type Grant = { present: bool, expires: int }
  type Watch = {
    open: bool, policy: int, fresh: bool, has: bool, delivered: Set[(int, int)], ready: Set[(int, int)],
    seen: Post, trueSeen: Facts, unseen: bool,
    reg: int, pend: int, due: int, fired: int, wake: int, evals: int,
  }
  type Gate = { reg: int, pend: int, due: int, fired: int, wake: int, fire: bool }
  type Agg = {
    open: bool, post: Post, head: int, count: int, sum: int,
    busy: bool, q: Post, qc: int, qs: int, qhead: int, qpage: Set[(int, int)],
  }
  type Pin = { open: bool, row: Row, post: Post }
  type Receipt = { raw: int, issued: int, who: int, runId: int }
  type Sched = { defined: bool, definer: int, reg: int, done: int }
  type Ghost = {
    stale: bool, doubleExec: bool, unboundedRetired: bool, resurrected: bool,
    redispatched: bool, jammed: bool, wrongActor: bool,
  }
  type Last = { op: str, outcome: str, v1: int, v2: int }
  type World = {
    rb: bool, now: int, crashed: bool,
    rows: int -> Row, nextRow: int, head: int, edges: int, side: bool, sideCommits: int,
    alice: Grant, bob: Grant, aliceChanges: int, globalChanges: int,
    pendingRevoke: bool, durableLanded: bool, aliceBefore: Grant, changesBefore: int,
    memo: Set[{ post: Post, ver: int, value: int }],
    watch: Watch, agg: Agg, pin: Pin, lastFp: Post,
    receipts: Set[Receipt], watermark: int, runs: int, keyIdx: Set[(int, int)], executed: Set[(int, int)],
    inert: Set[int], effects: int -> int, effRun: int -> int, dispatched: int -> int, resets: int -> int, nextEffect: int,
    scheds: int -> Sched, definedBy: int -> int,
    draft: bool, ahead: int, behind: int,
    last: Last, ghost: Ghost,
  }
  type Op = { op: str, who: int, a: int, b: int, c: int }
  type St = { w1: World, w2: World, shared: bool }

  // ---- disclosure, as a fresh evaluation decides it --------------------------

  pure def lapsed(g: Grant, t: int): bool = g.expires >= 0 and t >= g.expires
  pure def live(g: Grant, t: int): bool = g.present and not(lapsed(g, t))
  pure def sees(w: World, r: int): bool =
    w.rows.get(r).live and live(w.alice, w.now) and (not(w.rb) or w.rows.get(r).folder == 1)
  pure def seenVal(w: World, r: int): int = if (sees(w, r)) w.rows.get(r).value else -1
  pure def page(w: World): Set[(int, int)] = ROWS.filter(r => sees(w, r)).map(r => (r, w.rows.get(r).value))
  pure def count(w: World): int = ROWS.filter(r => sees(w, r)).size()
  pure def sum(w: World): int = ROWS.fold(0, (acc, r) => if (sees(w, r)) acc + w.rows.get(r).value else acc)
  pure def passed(w: World): int = if (w.alice.present and lapsed(w.alice, w.now)) 1 else 0

  // What decides Alice's reads: her grant, its window, and (relation-bound)
  // the relation edges, which only a commit moving a placement changes.
  pure def facts(w: World): Facts =
    { present: w.alice.present, expires: w.alice.expires, passed: passed(w), edges: if (w.rb) w.edges else -1 }

  // Alice's posture as the host folds it (A1, A2, A3).
  pure def post(w: World): Post = {
    changes: w.aliceChanges,
    passed: if (TRACK_WINDOWS) passed(w) else 0,
    edges: if (w.rb and BIND_EPOCH) w.edges else -1,
    global: if (GLOBAL_EPOCH) w.globalChanges else 0,
  }

  pure def mayWrite(w: World, who: int, branch: int): bool =
    if (who == EDITOR) branch == MAIN
    else if (who == ALICE) branch == MAIN and live(w.alice, w.now)
    else branch == SIDE and w.side and live(w.bob, w.now)

  // ---- one world ---------------------------------------------------------------

  pure val noRow: Row = { live: false, value: 0, folder: 1, ver: 0 }
  pure val noPost: Post = { changes: 0, passed: 0, edges: -1, global: 0 }
  pure val noFacts: Facts = { present: false, expires: -1, passed: 0, edges: -1 }
  pure val closedWatch: Watch = {
    open: false, policy: IMM, fresh: true, has: false, delivered: Set(), ready: Set(),
    seen: noPost, trueSeen: noFacts, unseen: false,
    reg: -1, pend: -1, due: -1, fired: -1, wake: -1, evals: 0,
  }
  pure val closedAgg: Agg = {
    open: false, post: noPost, head: 0, count: 0, sum: 0, busy: false, q: noPost, qc: 0, qs: 0, qhead: 0, qpage: Set(),
  }
  pure val closedPin: Pin = { open: false, row: noRow, post: noPost }
  pure val noSched: Sched = { defined: false, definer: -1, reg: -1, done: 0 }
  pure val clean: Ghost = {
    stale: false, doubleExec: false, unboundedRetired: false, resurrected: false,
    redispatched: false, jammed: false, wrongActor: false,
  }

  // The relation-bound Drive opens with one doc of size 7 filed in the folder
  // Alice is granted; the Ops home opens empty, Alice granted its scope.
  pure def opened(rb: bool): World = {
    val doc = if (rb) { live: true, value: 7, folder: 1, ver: 1 } else noRow
    val w0 = {
      rb: rb, now: START, crashed: false,
      rows: Map(0 -> doc, 1 -> noRow, 2 -> noRow), nextRow: if (rb) 1 else 0, head: 1, edges: 0, side: false, sideCommits: 0,
      alice: { present: true, expires: -1 }, bob: { present: false, expires: -1 }, aliceChanges: 0, globalChanges: 0,
      pendingRevoke: false, durableLanded: false, aliceBefore: { present: true, expires: -1 }, changesBefore: 0,
      memo: Set(), watch: closedWatch, agg: closedAgg, pin: closedPin, lastFp: noPost,
      receipts: Set(), watermark: 0, runs: 0, keyIdx: Set(), executed: Set(),
      effects: EFFECTS.mapBy(_ => ABSENT), effRun: EFFECTS.mapBy(_ => -1),
      inert: Set(), dispatched: EFFECTS.mapBy(_ => 0), resets: EFFECTS.mapBy(_ => 0), nextEffect: 0,
      scheds: SLOTS.mapBy(_ => noSched), definedBy: SLOTS.mapBy(_ => -1),
      draft: false, ahead: 0, behind: 0,
      last: { op: "open", outcome: "ok", v1: if (rb) 1 else 0, v2: 0 }, ghost: clean,
    }
    { ...w0, lastFp: post(w0) }
  }

  pure def say(w: World, op: str, outcome: str, v1: int, v2: int): World =
    { ...w, last: { op: op, outcome: outcome, v1: v1, v2: v2 } }
  // `x`, an answer computed from `w`, flagged stale when `bad`. Every
  // helper takes a computed world once, so Apalache's inlining stays linear.
  pure def flag(w: World, x: World, bad: bool): World = { ...x, ghost: { ...w.ghost, stale: w.ghost.stale or bad } }

  // One commit on main that changed `changed`: the head moves, Alice's draft
  // falls behind, and her watch's subscription wakes only if she observes a
  // changed row before or after it (S8).
  pure def landMain(before: World, after: World, changed: Set[int]): World = {
    val observed = changed.exists(r => sees(before, r) or sees(after, r))
    {
      ...after,
      head: before.head + 1,
      behind: if (before.draft) before.behind + 1 else before.behind,
      watch: { ...after.watch, unseen: after.watch.unseen or (after.watch.open and observed) },
    }
  }

  pure def setRow(w: World, r: int, row: Row): World = { ...w, rows: w.rows.set(r, row) }

  pure def edit(w: World, r: int, v: int): World =
    if (w.crashed) say(w, "edit", "crashed", 0, 0)
    else if (not(w.rows.get(r).live)) say(w, "edit", "missing", 0, 0)
    else {
      val row = w.rows.get(r)
      say(landMain(w, setRow(w, r, { ...row, value: v, ver: w.head + 1 }), Set(r)), "edit", "ok", 0, 0)
    }

  pure def insert(w: World, v: int, folder: int): World =
    if (w.crashed) say(w, "insert", "crashed", 0, 0)
    else if (w.nextRow > 2) say(w, "insert", "full", 0, 0)
    else {
      val r = w.nextRow
      val after = { ...setRow(w, r, { live: true, value: v, folder: folder, ver: w.head + 1 }), nextRow: r + 1 }
      say(landMain(w, after, Set(r)), "insert", "ok", r, 0)
    }

  // Moves a row between folders: only its edge changes, never its version.
  // Moving an existing placement is the one commit that advances the
  // relation epoch (A2); edits and new rows leave it where it was.
  pure def refile(w: World, r: int, folder: int): World =
    if (w.crashed) say(w, "refile", "crashed", 0, 0)
    else if (not(w.rows.get(r).live)) say(w, "refile", "missing", 0, 0)
    else {
      val moved = { ...setRow(w, r, { ...w.rows.get(r), folder: folder }),
                    edges: if (w.rows.get(r).folder != folder) w.edges + 1 else w.edges }
      say(landMain(w, moved, Set(r)), "refile", "ok", 0, 0)
    }

  pure def window(w: World, off: int): int = if (off < 0) -1 else w.now + off

  pure def grant(w: World, who: int, off: int): World =
    if (w.crashed) say(w, "grant", "crashed", 0, 0)
    else if (who == ALICE and w.alice.present) say(w, "grant", "exists", 0, 0)
    else if (who == BOB and w.bob.present) say(w, "grant", "exists", 0, 0)
    else if (who == ALICE)
      say({ ...w, alice: { present: true, expires: window(w, off) }, aliceChanges: w.aliceChanges + 1,
            globalChanges: w.globalChanges + 1 }, "grant", "ok", 0, 0)
    else
      say({ ...w, bob: { present: true, expires: window(w, off) }, globalChanges: w.globalChanges + 1 },
          "grant", "ok", 0, 0)

  pure def revoke(w: World, who: int): World =
    if (w.crashed) say(w, "revoke", "crashed", 0, 0)
    else if (who == ALICE and not(w.alice.present)) say(w, "revoke", "missing", 0, 0)
    else if (who == BOB and not(w.bob.present)) say(w, "revoke", "missing", 0, 0)
    else if (who == ALICE)
      say({ ...w, alice: { present: false, expires: -1 }, aliceChanges: w.aliceChanges + 1,
            globalChanges: w.globalChanges + 1 }, "revoke", "ok", 0, 0)
    else
      say({ ...w, bob: { present: false, expires: -1 }, globalChanges: w.globalChanges + 1 }, "revoke", "ok", 0, 0)

  // Revokes Alice's grant through a commit whose outcome is unknown: the
  // store crashed under it. The revocation is in memory when `mem`, durable
  // when `durable`. The posture is derived from the rows the served view
  // reads, so it moves exactly when the view does (A3). No new memo
  // answer may escape a crashed home before reopen, even on a hit.
  pure def revokeUnknown(w: World, mem: bool, durable: bool): World =
    if (w.crashed or not(w.alice.present)) say(w, "revokeUnknown", "refused", 0, 0)
    else say({
      ...w,
      alice: if (mem) { present: false, expires: -1 } else w.alice,
      aliceChanges: if (mem and POSTURE_OF_VIEW) w.aliceChanges + 1 else w.aliceChanges,
      globalChanges: w.globalChanges + 1,
      crashed: true, pendingRevoke: true, durableLanded: durable,
      aliceBefore: w.alice, changesBefore: w.aliceChanges,
    }, "revokeUnknown", "indeterminate", 0, 0)

  // Reopens the home from its durable state: an unknown revocation settles
  // as it landed, and every memo entry, watch, aggregate and pin is gone.
  pure def reopen(w: World): World = {
    val settled = if (not(w.pendingRevoke)) w
      else if (w.durableLanded) { ...w, alice: { present: false, expires: -1 }, aliceChanges: w.changesBefore + 1 }
      else { ...w, alice: w.aliceBefore, aliceChanges: w.changesBefore }
    say({ ...settled, crashed: false, pendingRevoke: false, memo: Set(), watch: closedWatch, agg: closedAgg,
          pin: closedPin }, "reopen", "ok", if (w.pendingRevoke and w.durableLanded) 1 else 0, 0)
  }

  pure def advance(w: World, d: int): World = say({ ...w, now: w.now + d }, "advance", "ok", 0, 0)

  // ---- reading surfaces ----------------------------------------------------------

  // The memo answers row 0 under the key (posture, row version); a hit must
  // still equal a fresh disclosed read.
  pure def memo(w: World): World = {
    val key = post(w)
    val ver = w.rows.get(0).ver
    val hits = w.memo.filter(e => e.post == key and e.ver == ver)
    if (w.crashed and (POSTURE_OF_VIEW or hits.size() == 0)) say(w, "memo", "withheld", 0, 0)
    else if (hits.size() > 0) {
      val v = hits.fold(-1, (acc, e) => e.value)
      flag(w, say(w, "memo", "reused", v, 0), v != seenVal(w, 0))
    } else {
      val v = seenVal(w, 0)
      say({ ...w, memo: w.memo.union(Set({ post: key, ver: ver, value: v })) }, "memo", "produced", v, 0)
    }
  }

  pure def fingerprint(w: World): World =
    say({ ...w, lastFp: post(w) }, "fp", if (post(w) == w.lastFp) "same" else "moved", 0, 0)

  pure def pinNow(w: World): World =
    say({ ...w, pin: { open: true, row: w.rows.get(0), post: post(w) } }, "pin", "ok", if (sees(w, 0)) 1 else 0, 0)

  // A pinned read is fenced by authority now and, relation-bound, by the
  // head's edges (its posture names the head's relation epoch), whatever
  // the pinned commit's were.
  pure def pinCheck(w: World): World =
    if (not(w.pin.open)) say(w, "pinCheck", "closed", 0, 0)
    else {
      val folder = if (BIND_EPOCH) w.rows.get(0).folder else w.pin.row.folder
      val shown = w.pin.row.live and live(w.alice, w.now) and (not(w.rb) or folder == 1)
      val fresh = w.pin.row.live and live(w.alice, w.now) and (not(w.rb) or w.rows.get(0).folder == 1)
      flag(w, say(w, "pinCheck", "ok", if (shown) 1 else 0, if (post(w) == w.pin.post) 0 else 1), shown != fresh)
    }

  pure def aggOpen(w: World): World =
    say({ ...w, agg: { ...closedAgg, open: true, post: post(w), head: w.head, count: count(w), sum: sum(w) } },
        "aggOpen", "ok", count(w), sum(w))

  // The first half of a refresh: the posture (A5), or the view (mutant).
  pure def aggBegin(w: World): World =
    if (not(w.agg.open) or w.agg.busy) say(w, "aggBegin", "refused", 0, 0)
    else say({ ...w, agg: { ...w.agg, busy: true, q: post(w), qc: count(w), qs: sum(w), qhead: w.head, qpage: page(w) } },
             "aggBegin", "ok", 0, 0)

  // The second half: whichever of posture and view was not read first. The
  // same posture and head keep the total; the same posture folds the delta
  // (equal to the view, under one authority); another posture rebuilds.
  pure def aggEnd(w: World): World =
    if (not(w.agg.busy)) say(w, "aggEnd", "refused", 0, 0)
    else {
      val q = if (VIEW_FIRST) post(w) else w.agg.q
      val at = if (VIEW_FIRST) w.agg.qhead else w.head
      val c = if (VIEW_FIRST) w.agg.qc else count(w)
      val s = if (VIEW_FIRST) w.agg.qs else sum(w)
      val keep = q == w.agg.post and at == w.agg.head
      val total = if (keep) (w.agg.count, w.agg.sum) else (c, s)
      val agg = { ...w.agg, busy: false, post: q, head: at, count: total._1, sum: total._2 }
      flag(w, say({ ...w, agg: agg }, "aggRefresh", "ok", total._1, total._2),
           not(within(w.agg.qpage, page(w)).contains(total)))
    }

  // What a refresh may answer over the window from its first read to its
  // second: each row as disclosed at the start or at the end (or neither,
  // if it was disclosed at only one of them). A refresh no authority change
  // or commit overlapped has one answer: the fresh one.
  pure def options(r: int, before: Set[(int, int)], after: Set[(int, int)]): Set[(int, int)] = {
    val b = before.filter(p => p._1 == r).map(p => (1, p._2))
    val a = after.filter(p => p._1 == r).map(p => (1, p._2))
    if (b == a and b != Set()) b else Set((0, 0)).union(b).union(a)
  }
  pure def within(before: Set[(int, int)], after: Set[(int, int)]): Set[(int, int)] =
    tuples(options(0, before, after), options(1, before, after), options(2, before, after))
      .map(t => (t._1._1 + t._2._1 + t._3._1, t._1._2 + t._2._2 + t._3._2))

  // A refresh nothing overlapped: both halves at once, in either order.
  pure def aggRefresh(w: World): World =
    if (not(w.agg.open) or w.agg.busy) say(w, "aggRefresh", "refused", 0, 0)
    else {
      val q = post(w)
      val c = count(w)
      val sm = sum(w)
      val keep = q == w.agg.post and w.head == w.agg.head
      val total = if (keep) (w.agg.count, w.agg.sum) else (c, sm)
      val agg = { ...w.agg, post: q, head: w.head, count: total._1, sum: total._2 }
      flag(w, say({ ...w, agg: agg }, "aggRefresh", "ok", total._1, total._2), total != (c, sm))
    }

  // worth-signal's gate for the watch's policy (`Temporal::decide`): the
  // first decision registers the node and counts as a change.
  pure def decide(g: Watch, changed: bool, now: int): Gate = {
    val registering = g.reg == -1
    val reg = if (registering) now else g.reg
    val bump = changed or registering
    val pend = if (bump and g.pend == -1) now else g.pend
    val hold = { reg: reg, pend: pend, due: g.due, fired: g.fired, wake: -1, fire: false }
    val fire = { reg: reg, pend: -1, due: g.due, fired: now, wake: -1, fire: true }
    if (g.policy == IMM) { if (bump) fire else hold }
    else if (pend == -1) hold
    else if (g.policy == DEB) {
      val due = if (bump) now + SPAN else if (g.due == -1) now else g.due
      if (now >= due) { ...fire, due: -1 } else { ...hold, due: due, wake: due }
    } else if (g.policy == LEAD) {
      if (g.fired != -1 and now < g.fired + SPAN) { ...hold, wake: g.fired + SPAN } else fire
    } else {
      if (now >= pend + SPAN) fire else { ...hold, wake: pend + SPAN }
    }
  }

  pure def openWatch(w: World, policy: int): World = {
    val watch = { ...closedWatch, open: true, policy: policy, seen: post(w), trueSeen: facts(w),
                  ready: if (PREFETCH) page(w) else Set() }
    say({ ...w, watch: watch }, "watch", "ok", 0, 0)
  }

  // One poll (`LivePage::poll`): the first, and the first after Alice's
  // posture moved, evaluate at once; any other goes through the gate.
  pure def poll(w: World): World =
    if (not(w.watch.open)) say(w, "poll", "closed", 0, 0)
    else {
      val g = w.watch
      val now = post(w)
      val postureMoved = now != g.seen
      val moved = g.unseen or postureMoved
      val atOnce = g.fresh or (POSTURE_IMMEDIATE and postureMoved)
      val gate = decide(g, if (atOnce) false else moved, w.now)
      val evaluated = atOnce or gate.fire
      val found = if (PREFETCH and g.fresh) g.ready else page(w)
      val changed = evaluated and not(g.has and found == g.delivered)
      val watch = {
        ...g, fresh: false, seen: now, trueSeen: facts(w), unseen: false,
        reg: gate.reg, pend: gate.pend, due: gate.due, fired: gate.fired, wake: gate.wake,
        evals: if (evaluated) g.evals + 1 else g.evals,
        has: g.has or changed, delivered: if (changed) found else g.delivered,
      }
      val outcome = if (changed) "changed" else if (gate.wake != -1) "pending" else "quiet"
      val must = g.fresh or facts(w) != g.trueSeen
      val delivered = if (changed) found else g.delivered
      flag(w, say({ ...w, watch: watch }, "poll", outcome, if (changed) found.size() else 0, watch.evals),
           must and delivered != page(w))
    }

  pure def closeWatch(w: World): World = say({ ...w, watch: closedWatch }, "close", "ok", 0, 0)

  // ---- keyed runs and the effect ledger -------------------------------------------

  // A key's issue time: now (0), unbounded (1), just behind the watermark
  // (2), or when the home opened (3).
  pure def issuedOf(w: World, mode: int): int =
    if (mode == 1) UNBOUNDED else if (mode == 2) w.watermark - 1 else if (mode == 3) START else w.now

  pure def effectsOf(w: World, raw: int): Set[int] = w.keyIdx.filter(p => p._1 == raw).map(p => p._2)

  // A keyed `Session::act` on main sending `n` effects (A6).
  pure def keyed(w: World, who: int, raw: int, mode: int, n: int): World = {
    val issued = issuedOf(w, mode)
    val found = w.receipts.filter(r => r.raw == raw)
    if (w.crashed) say(w, "run", "crashed", 0, 0)
    else if (not(mayWrite(w, who, MAIN))) say(w, "run", "denied", 0, 0)
    else if (found.size() > 0) {
      val receipt = found.fold({ raw: -1, issued: -1, who: -1, runId: -1 }, (acc, r) => r)
      if (receipt.who != who or receipt.issued != issued) say(w, "run", "conflict", 0, 0)
      else {
        val named = effectsOf(w, raw)
        val first = named.fold(-1, (acc, e) => if (acc == -1 or e < acc) e else acc)
        val wrong = named.exists(e => w.effRun.get(e) != receipt.runId)
        { ...say(w, "run", "replayed", named.size(), if (first == -1) -1 else w.effects.get(first)),
          ghost: { ...w.ghost, resurrected: w.ghost.resurrected or wrong } }
      }
    } else if (CHECK_WATERMARK and issued < w.watermark) say(w, "run", "unknown", 0, 0)
    else if (w.nextEffect + n > 6) say(w, "run", "full", 0, 0)
    else {
      val made = if (n == 0) Set() else Set(w.nextEffect)
      val after = {
        ...w,
        receipts: w.receipts.union(Set({ raw: raw, issued: issued, who: who, runId: w.runs })),
        runs: w.runs + 1,
        keyIdx: w.keyIdx.union(made.map(e => (raw, e))),
        executed: w.executed.union(Set((raw, issued))),
        effects: if (n == 0) w.effects else w.effects.set(w.nextEffect, PENDING),
        effRun: if (n == 0) w.effRun else w.effRun.set(w.nextEffect, w.runs),
        nextEffect: w.nextEffect + n,
        ghost: { ...w.ghost, doubleExec: w.ghost.doubleExec or w.executed.contains((raw, issued)) },
      }
      say(landMain(w, after, Set()), "run", "executed", n, 0)
    }
  }

  pure def retire(w: World, before: int): World =
    if (w.crashed) say(w, "retire", "crashed", 0, 0)
    else {
      val mark = if (w.now - before > w.watermark) w.now - before else w.watermark
      val gone = w.receipts.filter(r => r.issued < mark or (RETIRE_UNBOUNDED and r.issued == UNBOUNDED))
      val raws = gone.map(r => r.raw)
      val after = {
        ...w,
        watermark: mark,
        receipts: w.receipts.exclude(gone),
        keyIdx: if (PRUNE_EFFECTS) w.keyIdx.filter(p => not(raws.contains(p._1))) else w.keyIdx,
        ghost: { ...w.ghost, unboundedRetired: w.ghost.unboundedRetired or gone.exists(r => r.issued == UNBOUNDED) },
      }
      say(after, "retire", "ok", gone.size(), 0)
    }

  // A9: crates/worth-relational/src/commit/splice.rs binds the immutable origin at
  // enqueue. crates/worth-relational/src/effects/record.rs gates release. FOCUS 7
  // plants InertClaim by omitting this gate in the effect family. The operator
  // stays live.
  // A held intent keeps its enqueue origin, even when the host is live.
  pure def heldIntent(w: World): World =
    if (w.crashed or w.nextEffect >= 6) say(w,"held","refused",0,0)
    else say({ ...w, effects: w.effects.set(w.nextEffect, PENDING),
           inert: w.inert.union(Set(w.nextEffect)), nextEffect: w.nextEffect + 1 }, "held","ok",0,0)

  pure def claim(w: World, e: int): World =
    if (w.crashed) say(w, "claim", "crashed", 0, 0)
    else if ((FOCUS != 7 and w.inert.contains(e)) or w.effects.get(e) != PENDING) say(w, "claim", "refused", 0, 0)
    else {
      val again = w.dispatched.get(e) > w.resets.get(e)
      val after = { ...w, effects: w.effects.set(e, INFLIGHT), dispatched: w.dispatched.set(e, w.dispatched.get(e) + 1),
                    ghost: { ...w.ghost, redispatched: w.ghost.redispatched or again } }
      say(after, "claim", "ok", INFLIGHT, 0)
    }

  // The driver's answer for an in-flight effect: completed (0) or uncertain (1).
  pure def settle(w: World, e: int, k: int): World =
    if (w.crashed) say(w, "settle", "crashed", 0, 0)
    else if (w.effects.get(e) != INFLIGHT) say(w, "settle", "refused", 0, 0)
    else {
      val target = if (k == 0) COMPLETED else UNCERTAIN
      say({ ...w, effects: w.effects.set(e, target) }, "settle", "ok", target, 0)
    }

  // A provider's report (0 confirmed, 1 still uncertain, 2 proven not
  // executed), by the report table of
  // `crates/worth-relational/src/effects/inbound.rs` (A7).
  pure def reconcile(w: World, e: int, k: int): World = {
    val s = w.effects.get(e)
    val open = s == INFLIGHT or s == UNCERTAIN
    if (w.crashed) say(w, "reconcile", "crashed", 0, 0)
    else if (w.inert.contains(e)) say(w, "reconcile", "refused", 0, 0)
    else if (s == ABSENT) say(w, "reconcile", "absent", 0, 0)
    else if (s == PENDING) say(w, "reconcile", "retry", s, 0)
    else if (s == UNCERTAIN and k == 1) {
      if (STILL_RESETS) say({ ...w, effects: w.effects.set(e, PENDING) }, "reconcile", "recorded", PENDING, 0)
      else say(w, "reconcile", "already", s, 0)
    } else if (s == COMPLETED) say(w, "reconcile", if (k == 2) "conflicting" else "already", s, 0)
    else if (open and k == 0) say({ ...w, effects: w.effects.set(e, COMPLETED) }, "reconcile", "recorded", COMPLETED, 0)
    else if (open and k == 2)
      say({ ...w, effects: w.effects.set(e, PENDING), resets: w.resets.set(e, w.resets.get(e) + 1) },
          "reconcile", "recorded", PENDING, 0)
    else say({ ...w, effects: w.effects.set(e, UNCERTAIN) }, "reconcile", "recorded", UNCERTAIN, 0)
  }

  pure def due(w: World): World = say(w, "due", "ok", EFFECTS.filter(e => not(w.inert.contains(e)) and w.effects.get(e) == PENDING).size(), 0)

  // ---- schedules -----------------------------------------------------------------

  // Slot 0 is main's `daily`, slot 1 main's `page`, slot 2 Bob's `daily`.
  pure def branchOf(slot: int): int = if (slot == 2) SIDE else MAIN
  pure def nameOf(slot: int): int = if (slot == 1) 1 else 0

  pure def define(w: World, who: int, slot: int): World =
    if (w.crashed) say(w, "define", "crashed", 0, 0)
    else if (branchOf(slot) != MAIN and not(OWNER_BY_NAME)) say(w, "define", "denied", 0, 0)
    else if (w.scheds.get(slot).defined) say(w, "define", "exists", 0, 0)
    else if (not(mayWrite(w, who, branchOf(slot)))) say(w, "define", "denied", 0, 0)
    else {
      val own = SLOTS.mapBy(s =>
        if (s == slot) { ...w.scheds.get(s), defined: true, definer: who }
        else if (OWNER_BY_NAME and nameOf(s) == nameOf(slot) and w.scheds.get(s).defined)
          { ...w.scheds.get(s), definer: who }
        else w.scheds.get(s))
      val after = { ...w, scheds: own, definedBy: w.definedBy.set(slot, who) }
      say(if (branchOf(slot) == MAIN) landMain(w, after, Set()) else after, "define", "ok", 0, 0)
    }

  type Tick = { w: World, fired: int, refused: int, stopped: bool }

  // Decides one schedule's due occurrence (collapse-to-one), as its stored
  // definer: `daily` sets row 0's value to 1 on main or commits on Bob's
  // branch; `page` sends an effect.
  pure def fireSlot(t: Tick, slot: int): Tick = {
    val w = t.w
    val s = w.scheds.get(slot)
    if (t.stopped or not(s.defined)) t
    else if (s.reg == -1) { ...t, w: { ...w, scheds: w.scheds.set(slot, { ...s, reg: w.now }) } }
    // Due when an occurrence after the last one spent has come:
    // `(now - reg) / PERIOD > done`, written without the division.
    else if (w.now - s.reg < (s.done + 1) * PERIOD) t
    else {
      val k = (w.now - s.reg) / PERIOD
      val actor = s.definer
      val wrong = actor != w.definedBy.get(slot)
      val ok = mayWrite(w, actor, branchOf(slot)) and (slot != 0 or w.rows.get(0).live)
        and (slot != 1 or w.nextEffect < 6)
      val spent = { ...w, scheds: w.scheds.set(slot, { ...s, done: k }),
                    ghost: { ...w.ghost, wrongActor: w.ghost.wrongActor or wrong } }
      if (ok) {
        val done =
          if (slot == 0) landMain(spent, setRow(spent, 0, { ...spent.rows.get(0), value: 1, ver: spent.head + 1 }), Set(0))
          else if (slot == 1)
            landMain(spent, { ...spent, effects: spent.effects.set(spent.nextEffect, PENDING),
                              effRun: spent.effRun.set(spent.nextEffect, -1), nextEffect: spent.nextEffect + 1 }, Set())
          else { ...spent, sideCommits: spent.sideCommits + 1 }
        { ...t, w: done, fired: t.fired + 1 }
      } else if (JAM_ON_REFUSAL) { ...t, w: { ...w, ghost: spent.ghost }, fired: t.fired + 1, refused: t.refused + 1, stopped: true }
      else { ...t, w: spent, fired: t.fired + 1, refused: t.refused + 1 }
    }
  }

  pure def tick(w: World, branch: int): World =
    if (w.crashed) say(w, "tick", "crashed", 0, 0)
    else {
      val start = { w: w, fired: 0, refused: 0, stopped: false }
      val t = (if (branch == MAIN) [0, 1] else [2]).foldl(start, (acc, slot) => fireSlot(acc, slot))
      val after = t.w
      val jammed = SLOTS.exists(slot => branchOf(slot) == branch and after.scheds.get(slot).defined
        and after.scheds.get(slot).reg != -1
        and (after.scheds.get(slot).done + 1) * PERIOD <= after.now - after.scheds.get(slot).reg)
      say({ ...after, ghost: { ...after.ghost, jammed: after.ghost.jammed or jammed } }, "tick", "ok", t.fired, t.refused)
    }

  // ---- Bob's branch and Alice's draft ------------------------------------------------

  pure def branch(w: World): World =
    if (w.crashed) say(w, "branch", "crashed", 0, 0)
    else if (w.side) say(w, "branch", "exists", 0, 0)
    else say({ ...w, side: true }, "branch", "ok", 0, 0)

  pure def sideCommit(w: World): World =
    if (w.crashed) say(w, "commit", "crashed", 0, 0)
    else if (not(mayWrite(w, BOB, SIDE))) say(w, "commit", "denied", 0, 0)
    else say({ ...w, sideCommits: w.sideCommits + 1 }, "commit", "ok", 0, 0)

  pure def fork(w: World): World =
    if (w.crashed) say(w, "fork", "crashed", 0, 0)
    else if (w.draft or not(live(w.alice, w.now))) say(w, "fork", "refused", 0, 0)
    else say({ ...w, draft: true, ahead: 0, behind: 0 }, "fork", "ok", 0, 0)

  pure def draftCommit(w: World): World =
    if (w.crashed) say(w, "draftCommit", "crashed", 0, 0)
    else if (not(w.draft)) say(w, "draftCommit", "refused", 0, 0)
    else say({ ...w, ahead: w.ahead + 1 }, "draftCommit", "ok", 0, 0)

  pure def preview(w: World): World =
    if (not(w.draft)) say(w, "preview", "refused", 0, 0)
    else say(w, "preview", if (w.ahead == 0) "uptodate" else if (w.behind == 0) "fastforward" else "merge",
             w.ahead, w.behind)

  pure def initial(rb: bool): St = { w1: opened(rb), w2: opened(rb), shared: true }

  // ---- the environment's choices --------------------------------------------------------

  // `FOCUS` narrows the environment Apalache explores to one family of
  // surfaces: 1 the memo and posture (grants, windows, unknown outcomes,
  // reopen), 2 the watch, 3 the live aggregate and pins, 4 keyed runs, 5 the
  // effect ledger, 6 schedules. 0 offers every operation, as simulation
  // explores it. Bob's grant is in every family.
  pure def op0(name: str): Op = { op: name, who: ALICE, a: 0, b: 0, c: 0 }
  pure def on(families: Set[int]): bool = FOCUS == 0 or families.contains(if (FOCUS == 7) 5 else FOCUS)

  var s: St

  action init = all {
    nondet rb = oneOf(if (FOCUS == 0 or FOCUS <= 3) Set(true, false) else Set(false))
    s' = initial(rb),
  }

  // Each choice applies its own operation directly (never the dispatch in
  // `apply`), so Apalache inlines only the operation taken.
  pure def both(st: St, f: World => World): St = { w1: f(st.w1), w2: f(st.w2), shared: true }
  pure def bobs(st: St, f: World => World): St = { ...st, w2: f(st.w2), shared: false }

  action step = any {
    all { on(Set(1, 2)), nondet d = oneOf(Set(1, 20)) s' = both(s, w => advance(w, d)) },
    all { on(Set(3)), s' = both(s, w => advance(w, 20)) },
    all { on(Set(4)), s' = both(s, w => advance(w, 300)) },
    all { on(Set(6)), s' = both(s, w => advance(w, 10)) },
    all { on(Set(1, 2, 3)), s' = both(s, w => edit(w, 0, 9)) },
    all { FOCUS == 0, nondet r = oneOf(ROWS) nondet v = oneOf(Set(1, 9)) s' = both(s, w => edit(w, r, v)) },
    all { on(Set(2, 6)), s' = both(s, w => insert(w, 5, 1)) },
    all { FOCUS == 0, s' = both(s, w => insert(w, 5, 2)) },
    all { on(Set(1, 2, 3)), nondet f = oneOf(Set(1, 2)) s' = both(s, w => refile(w, 0, f)) },
    all { FOCUS == 0, nondet r = oneOf(ROWS) nondet f = oneOf(Set(1, 2)) s' = both(s, w => refile(w, r, f)) },
    all { on(Set(1, 3)), nondet off = oneOf(Set(-1, 20)) s' = both(s, w => grant(w, ALICE, off)) },
    all { on(Set(2)), s' = both(s, w => grant(w, ALICE, -1)) },
    all { on(Set(1, 2, 3, 6)), s' = both(s, w => revoke(w, ALICE)) },
    all { FOCUS != 6, nondet off = oneOf(Set(-1, 20)) s' = bobs(s, w => grant(w, BOB, off)) },
    all { on(Set(6)), s' = bobs(s, w => grant(w, BOB, -1)) },
    all { on(Set(1)), s' = bobs(s, w => revoke(w, BOB)) },
    all { on(Set(1)), nondet m = oneOf(Set(true, false)) nondet d = oneOf(Set(true, false))
            s' = both(s, w => revokeUnknown(w, m, d)) },
    all { on(Set(1)), s' = both(s, w => reopen(w)) },
    all { on(Set(1)), s' = both(s, w => memo(w)) },
    all { on(Set(1)), s' = both(s, w => fingerprint(w)) },
    all { on(Set(3)), s' = both(s, w => pinNow(w)) },
    all { on(Set(3)), s' = both(s, w => pinCheck(w)) },
    all { on(Set(3)), s' = both(s, w => aggOpen(w)) },
    all { on(Set(3)), s' = both(s, w => aggRefresh(w)) },
    all { on(Set(3)), s' = both(s, w => aggBegin(w)) },
    all { on(Set(3)), s' = both(s, w => aggEnd(w)) },
    all { on(Set(2)), nondet p = oneOf(Set(IMM, DEB, LEAD, TRAIL)) s' = both(s, w => openWatch(w, p)) },
    all { on(Set(2)), s' = both(s, w => poll(w)) },
    all { FOCUS == 0, s' = both(s, w => closeWatch(w)) },
    all { on(Set(4)), nondet who = oneOf(Set(ALICE, EDITOR)) nondet mode = oneOf(Set(0, 1, 3)) nondet n = oneOf(Set(0, 1))
            s' = both(s, w => keyed(w, who, 1, mode, n)) },
    all { FOCUS == 0, nondet who = oneOf(Set(ALICE, EDITOR)) nondet raw = oneOf(Set(1, 2)) nondet mode = oneOf(Set(0, 1, 2, 3))
            nondet n = oneOf(Set(0, 1)) s' = both(s, w => keyed(w, who, raw, mode, n)) },
    all { on(Set(5)), s' = both(s, w => keyed(w, ALICE, 1, 0, 1)) },
    all { on(Set(4)), nondet d = oneOf(Set(0, 300)) s' = both(s, w => retire(w, d)) },
    all { on(Set(5)), s' = both(s, w => heldIntent(w)) },
    all { on(Set(5)), s' = both(s, w => claim(w, 0)) },
    all { on(Set(5)), nondet k = oneOf(Set(0, 1)) s' = both(s, w => settle(w, 0, k)) },
    all { on(Set(5)), nondet k = oneOf(Set(0, 1, 2)) s' = both(s, w => reconcile(w, 0, k)) },
    all { on(Set(5)), s' = both(s, w => due(w)) },
    all { on(Set(6)), s' = both(s, w => define(w, ALICE, 0)) },
    all { on(Set(6)), s' = both(s, w => define(w, EDITOR, 1)) },
    all { on(Set(6)), s' = bobs(s, w => define(w, BOB, 2)) },
    all { on(Set(6)), s' = both(s, w => tick(w, MAIN)) },
    all { on(Set(6)), s' = bobs(s, w => tick(w, SIDE)) },
    all { on(Set(6)), s' = bobs(s, w => branch(w)) },
    all { FOCUS == 0, s' = bobs(s, w => sideCommit(w)) },
    all { FOCUS == 0, s' = both(s, w => fork(w)) },
    all { FOCUS == 0, s' = both(s, w => draftCommit(w)) },
    all { FOCUS == 0, s' = both(s, w => preview(w)) },
  }

  // ---- what must hold ---------------------------------------------------------------------

  pure def noStaleAnswer(w: World): bool = not(w.ghost.stale) and
    (not(w.crashed) or w.last.op != "memo" or w.last.outcome == "withheld")
  pure def noStale(st: St): bool = noStaleAnswer(st.w1) and noStaleAnswer(st.w2)

  // Bob's step changes nothing Alice can observe; every other step answers
  // her identically in both worlds. What she observes: her posture, her
  // last answer (on steps she shares), her watch, aggregate, pin and memo,
  // main's rows, head and schedules, her draft's place, and the effects.
  // Written as one flat conjunction (no bindings), so Apalache checks each
  // equality apart.
  pure def twins(st: St): bool = and {
    post(st.w1) == post(st.w2), st.w1.watch == st.w2.watch, st.w1.agg == st.w2.agg,
    st.w1.pin == st.w2.pin, st.w1.memo == st.w2.memo, st.w1.rows == st.w2.rows,
    st.w1.head == st.w2.head, st.w1.ahead == st.w2.ahead, st.w1.behind == st.w2.behind,
    st.w1.scheds.get(0) == st.w2.scheds.get(0), st.w1.scheds.get(1) == st.w2.scheds.get(1),
    st.w1.effects == st.w2.effects, not(st.shared) or st.w1.last == st.w2.last,
  }

  pure def honestW(w: World): bool =
    w.inert.forall(e => w.effects.get(e) == PENDING and w.dispatched.get(e) == 0)
      and not(w.ghost.doubleExec) and not(w.ghost.unboundedRetired) and not(w.ghost.resurrected)
      and not(w.ghost.redispatched) and w.receipts.forall(r => r.issued >= w.watermark)
  pure def honest(st: St): bool = honestW(st.w1) and honestW(st.w2)

  pure def schedW(w: World): bool =
    not(w.scheds.get(2).defined) and not(w.ghost.jammed) and not(w.ghost.wrongActor)
      and SLOTS.forall(slot => not(w.scheds.get(slot).defined) or w.scheds.get(slot).definer == w.definedBy.get(slot))
  pure def schedules(st: St): bool = schedW(st.w1) and schedW(st.w2)

  pure def safe(st: St): bool = noStale(st) and twins(st) and honest(st) and schedules(st)

  val NoStaleRevocationAcrossAllHostSurfaces = noStale(s)
  val PairedTwinWorldS8 = twins(s)
  val HonestWatermarkedIdempotency = honest(s)
  val ScheduleNonJammingAndDefinerIsolation = schedules(s)
  val safety = safe(s)

  // ---- reachability witnesses -----------------------------------------------------------

  val ws = s.w2
  val witnessInertClaimRefused = ws.inert.contains(0) and ws.last.op == "claim" and ws.last.outcome == "refused"
  val witnessNormalCommit = ws.last.op == "edit" and ws.last.outcome == "ok"
  val witnessRevocationReDecidesMemo =
    ws.last.op == "memo" and ws.last.outcome == "produced" and ws.last.v1 == -1 and ws.rows.get(0).live and ws.aliceChanges > 0
  val witnessRefileHidesPinned =
    ws.rb and ws.last.op == "pinCheck" and ws.last.v1 == 0 and ws.pin.row.live and ws.rows.get(0).folder == 2
      and live(ws.alice, ws.now)
  val witnessIndeterminateWithheld = ws.crashed and ws.last.op == "memo" and ws.last.outcome == "withheld"
    and ws.memo.exists(e => e.post == post(ws) and e.ver == ws.rows.get(0).ver and e.value >= 0)
  val witnessIndeterminateRecovery = ws.last.op == "reopen" and ws.last.v1 == 1
  val witnessRetiredKeyUnknown = ws.last.op == "run" and ws.last.outcome == "unknown" and ws.watermark > 0
  val witnessUnboundedSurvives =
    ws.last.op == "run" and ws.last.outcome == "replayed" and ws.watermark > START
      and ws.receipts.exists(r => r.issued == UNBOUNDED)
  val witnessDebounceDelivery = ws.last.op == "poll" and ws.last.outcome == "changed" and ws.watch.policy == DEB and ws.watch.evals >= 2
  val witnessLeadingThrottleDelivery =
    ws.last.op == "poll" and ws.last.outcome == "changed" and ws.watch.policy == LEAD and ws.watch.evals >= 2
  val witnessTrailingThrottleDelivery =
    ws.last.op == "poll" and ws.last.outcome == "changed" and ws.watch.policy == TRAIL and ws.watch.evals >= 2
  val witnessThrottleHolds = ws.last.op == "poll" and ws.last.outcome == "pending" and ws.watch.policy == LEAD
  val witnessRefusedFiringSpares =
    ws.last.op == "tick" and ws.last.v2 >= 1 and ws.last.v1 > ws.last.v2
  val witnessStillUncertainKept = ws.last.op == "reconcile" and ws.last.outcome == "already" and ws.last.v1 == UNCERTAIN
  val witnessBobDiverges = s.w2.bob.present and s.w2.sideCommits > 0 and not(s.w1.bob.present)
}

// Assumptions & Code-Path Map (Watch delivery configuration)
// One arbitrary fresh registration. Home::watch or Subscription::share
// followed by on_dirty opens it. Other interests, quiet lookups and silent
// adoption stutter. A closed id is never reused (Home::watch in
// crates/worth-home/src/live.rs and Subscription::share in
// crates/worth-home/src/live/interest.rs reserve sequential ids under the live
// lock). Capacity one exposes overflow with two visible changes. Predicate routing
// and visibility are inputs (Lean LiveFootprint). The surrounding host model
// checks the paced page rebuilt on resync. This projection checks that no
// old window item escapes and no grant-era delivery becomes current again.
// Home::notify_live and Home::live_postures_moved capture wakes under lock.
// Wakes::notify raises them later, even after close, through
// Signal::raise and Signal::run (crates/worth-signal/src/delivery/signal.rs).
// Every listener subscribes to a window. A run returns
// normally (progress assumption). Ignore callback panic, thread fairness,
// allocation, clock failures before admission and subscriber replacement.
// DeliveryWindow::publish/poll (crates/worth-signal/src/delivery/window.rs) own the
// cursor. Interest::drain (crates/worth-home/src/live/interest.rs) must
// consume the retained tail on lag (WatchLeavesTail). Watch::repost in
// crates/worth-home/src/live/posture.rs invalidates continuous_posture
// independently of poll (WatchRestoresAuthority). Bypassing Signal::raise on
// interrupt (WatchDirectInterrupt) nests callbacks. Ghost counters observe entry,
// the last publication epoch, overflow resync and the next wake. Rust
// crates/worth-query-open/tests/suite/host_quint_trace/delivery.rs checks the
// concrete registration projection.
module WatchDelivery {
  const DRAIN_TAIL: bool
  const SERIALIZE: bool
  const INTERRUPT: bool

  type Registration = {
    opened: bool, closed: bool, cursor: int, published: int, armed: bool,
    lag: bool, interrupted: bool, epoch: int, itemEpoch: int, stale: bool,
    captured: int, running: bool, owed: bool, nested: bool, calls: int, lateWake: bool,
    drained: bool, overflow: bool, reawakened: bool, repeated: bool
  }

  pure val empty: Registration = {
    opened: false, closed: false, cursor: 0, published: 0, armed: false,
    lag: false, interrupted: false, epoch: 0, itemEpoch: 0, stale: false,
    captured: 0, running: false, owed: false, nested: false, calls: 0, lateWake: false,
    drained: false, overflow: false, reawakened: false, repeated: false
  }

  pure def active(r: Registration): bool = r.opened and not(r.closed)
  pure def continuous(r: Registration): bool = active(r) and not(r.interrupted)
  pure def raise(r: Registration): Registration =
    if (r.running) { ...r, owed: true }
    else { ...r, running: true, calls: r.calls + 1 }

  pure def advance(r: Registration, op: str): Registration =
    if (op == "open" and not(r.opened)) { ...r, opened: true, armed: true }
    else if (op == "notify" and r.captured > 0)
      raise({ ...r, captured: r.captured - 1, lateWake: r.closed and not(r.running) })
    else if (op == "finish" and r.running)
      { ...r, running: r.owed, owed: false, repeated: r.repeated or r.owed,
        calls: r.calls + (if (r.owed) 1 else 0) }
    else if (not(active(r))) r
    else if (op == "close") { ...r, closed: true, armed: false }
    else if (op == "publish")
      { ...r, published: r.published + 1, itemEpoch: r.epoch, armed: false, drained: false,
        captured: r.captured + (if (r.armed) 1 else 0),
        reawakened: r.reawakened or (r.overflow and r.drained and r.armed) }
    else if (op == "move" or op == "failure") {
      val changed = op == "move"
      val after = { ...r, lag: true, epoch: r.epoch + (if (changed) 1 else 0),
        interrupted: r.interrupted or (INTERRUPT and changed) }
      if (SERIALIZE) { ...after, captured: r.captured + 1 }
      else { ...after, calls: r.calls + 1, running: true, nested: r.running }
    }
    else if (op == "drain") {
      val missed = r.published > r.cursor + 1
      val leaveTail = missed and not(DRAIN_TAIL)
      val release = r.cursor < r.published and not(missed or r.lag)
      { ...r, cursor: r.published - (if (leaveTail) 1 else 0), armed: not(leaveTail), lag: false,
        stale: release and r.itemEpoch != r.epoch, drained: true, overflow: missed }
    }
    else r

  pure def valid(r: Registration): bool = and {
    not(r.stale), not(continuous(r)) or r.epoch == 0,
    not(active(r) and r.drained) or (r.armed and r.cursor == r.published),
    not(r.nested), not(r.owed) or r.running
  }

  var reg: Registration
  action init = reg' = empty
  action step = {
    nondet op = oneOf(Set("open","publish","move","failure","drain","notify","finish","close"))
    reg' = advance(reg, op)
  }
  val safety = valid(reg)
  val witnessOverflowRearm = reg.reawakened
  val witnessRunningRaise = reg.repeated
  val witnessClosedWake = reg.lateWake and reg.running
}

// Assumptions & Code-Path Map (recorded Watch<T>)
// The environment supplies the result of an arbitrary recorded computation:
// 0 refuses, 1 and 3 are distinct observations with equal answers, 2 differs.
// Hidden writes stutter. One outstanding renderer turn, eventual polling
// and successful storage are assumed. Dynamic row/edge routing is covered
// by Lean LiveFootprint.Dynamic. This projection omits pacing, clock failures
// and cursor overflow. A write before acceptance is retried at the new head.
// Watch::frames and WatchFrame::accept (crates/worth-query-host/src/live/watch.rs)
// split evaluation from handoff. DisplayFrames::withdrawn (crates/worth-query-host/src/live/display.rs)
// and Pinned::release_offer (crates/worth-query-runtime/src/core/pinned.rs) fence
// the candidate even across revoke/regrant. ReleaseAfterRevoke removes that
// fence. RefusalLeavesOffer fails to settle a refusal in Watch::deliver.
// NoRevokedFrame and SettlesRefusal check these transitions. recovered and
// crossed are ghost witnesses. recorded.itf.json replays real observations.
// Rust witnesses:
//   crates/worth-query-open/tests/suite/host_quint_trace/recorded.rs::refusal_settles_and_recovery_needs_no_new_subscription
module RecordedProtocol {
  const FENCE: bool
  const SETTLE: bool
  type Model = {
    input: int, sample: int, held: int, active: bool, interrupted: bool,
    dirty: bool, offered: bool, refused: bool, recovered: bool,
    crossed: bool, owedRefusal: bool, event: str, result: str, payload: int
  }
  pure val initial: Model = {
    input: 1, sample: 1, held: -1, active: true, interrupted: false,
    dirty: true, offered: false, refused: false, recovered: false,
    crossed: false, owedRefusal: false, event: "start", result: "ok", payload: 0
  }
  pure def canTake(m: Model, op: str): bool =
    if (op == "evaluate") m.active and m.dirty and not(m.offered)
    else if (op == "release") m.offered
    else if (op == "revoke") m.active
    else if (op == "grant") not(m.active)
    else op == "write"

  pure def advance(m: Model, op: str, data: int): Model = {
    val base = { ...m, event: op, result: "ok", payload: 0, crossed: false, owedRefusal: false }
    if (op == "write") { ...base, input: data, dirty: true }
    else if (op == "evaluate") { ...base, sample: m.input, offered: true, dirty: false, interrupted: false }
    else if (op == "revoke") { ...base, active: false, interrupted: true, held: -1, dirty: true }
    else if (op == "grant") { ...base, active: true, dirty: true }
    else {
      val current = if (m.dirty) m.input else m.sample
      val denied = m.interrupted and FENCE
      val refusal = not(denied) and current == 0
      val value = current % 2
      val send = not(denied or refusal) and m.held != value
      { ...base, crossed: m.interrupted, owedRefusal: not(m.interrupted) and current == 0,
        offered: refusal and not(SETTLE), dirty: denied,
        result: if (denied) "withdrawn" else if (refusal) "refused" else if (send) "value" else "pending",
        payload: if (send) value else 0, held: if (denied or refusal) -1 else value,
        refused: refusal, recovered: m.recovered or (m.refused and send) }
    }
  }
  var s: Model
  action init = s' = initial
  action step = {
    nondet op = Set("evaluate","write","revoke","grant","release").oneOf()
    nondet data = Set(0,1,2,3).oneOf()
    s' = if (canTake(s, op)) advance(s, op, data) else s
  }
  val NoRevokedFrame = s.crossed implies (s.result == "withdrawn" and s.payload == 0)
  val SettlesRefusal = s.owedRefusal implies (s.result == "refused" and not(s.offered) and s.held == -1)
  val safety = NoRevokedFrame and SettlesRefusal
  val witnessWithdrawal = s.crossed and s.result == "withdrawn"
  val witnessRecovery = s.recovered and s.result == "value"
  val witnessSuppression = s.result == "pending"
}

// Assumptions & Code-Path Map (recorded watch retry budget)
// HiddenRetryS8 compares a cold watch with a twin receiving an extra hidden
// commit at handoff. The environment chooses selector flips (A=1, B=0) and
// hidden publications. Reads are deterministic, storage succeeds, and each
// twin sees the same disclosed edits. The selector is posted after the first
// attempt. A raw retry with no selector flip has identical inputs and closes
// under the installed union, even if another hidden edit lands. Authority,
// deadlines, and refusal are covered separately from this projection.
// Watch::deliver and WatchFrame::accept (crates/worth-query-host/src/live/watch.rs)
// detect the gap and retry. DisplayFrames::withdrawn (crates/worth-query-host/src/live/display.rs)
// invalidates the offer on a disclosed change. watch_retry in
// crates/worth-query-runtime/src/kernel/display.rs spends only that retry.
// ChargeRawRetry charges every attempt. witnessHiddenSwitch and witnessYield
// reach the extra retry and the disclosed bound. WatchRetryTrace replays the
// paired delivery from watch_retry.itf.json.
// Rust witnesses:
//   crates/worth-query-open/tests/suite/host_quint_trace/recorded.rs::recorded_watch_hidden_commit_during_a_target_switch_preserves_the_delivered_value
//   crates/worth-query-open/tests/suite/host_quint_trace/recorded.rs::recorded_watch_yields_after_two_disclosed_supersessions
module RetryProtocol {
  const CHARGE_RAW: bool
  type Turn = { target: int, posted: int, spent: bool, result: str, wakes: int }
  type Twins = { still: Turn, edited: Turn, event: str, extra: bool }
  pure val cold: Turn = { target: 1, posted: -1, spent: false, result: "ok", wakes: 0 }
  pure val initial: Twins = { still: cold, edited: cold, event: "start", extra: false }
  pure def attempt(t: Turn, flip: bool, hidden: bool): Turn = {
    val disclosed = flip and t.posted != -1
    val retry = flip or (hidden and t.posted != t.target)
    val charge = disclosed or CHARGE_RAW
    { target: if (flip) 1 - t.target else t.target, posted: t.target,
      spent: t.spent or (retry and charge),
      result: if (not(retry)) "value" else if (charge and t.spent) "pending" else "ok",
      wakes: if (disclosed) t.wakes + 1 else t.wakes }
  }
  pure def advance(m: Twins, flip: bool, hidden: bool): Twins = {
    val plain = attempt(m.still, flip, false)
    val raced = attempt(m.edited, flip, hidden)
    val again = not(flip) and raced.result == "ok"
    { still: plain, edited: if (again) attempt(raced, false, hidden) else raced,
      event: if (flip) "flip" else "finish", extra: again }
  }
  var pair: Twins
  action init = pair' = initial
  action step = {
    nondet flip = Bool.oneOf()
    nondet hidden = Bool.oneOf()
    pair' = if (pair.still.result == "ok") advance(pair, flip, hidden) else pair
  }
  val HiddenRetryS8 = pair.still.result == pair.edited.result and
    pair.still.wakes == pair.edited.wakes and
    (pair.still.result == "value" implies pair.still.target == pair.edited.target)
  val safety = HiddenRetryS8
  val witnessHiddenSwitch = pair.extra and pair.still.target == 0 and pair.edited.result == "value"
  val witnessYield = pair.still.result == "pending" and pair.still.wakes == 2
}
