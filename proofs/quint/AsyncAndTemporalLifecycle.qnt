// The async obligation lifecycle and the debounce gate of `worth-signal`,
// as the pure transitions `Record::step` and `Temporal::decide` implement.
//
// Obligation: retry up to MAX_TRIES, timeout, supersede (restart or after
// current), shared waiters. Settlements may arrive for any attempt ever
// started, in any order: a settlement is accepted only for the attempt
// running now (`CHECK_ATTEMPT`). Debounce: a gate fires only once its
// inputs were quiet for QUIET ticks (`RESET_ON_CHANGE`).
//
// Assumptions & Code-Path Map
//
// System guarantee: no settlement of a superseded, aborted or timed-out
// attempt is ever accepted; attempts run only while someone waits; tries
// stay within the retry policy; nobody waits on a record owed a start; a
// result reads as current only while ready; and a debounced gate never
// fires before its inputs were quiet for QUIET ticks (`safety`).
//
// Assumptions:
//   A1 A settlement is matched against the running attempt id before it is
//      applied: `Record::step` (crates/worth-signal/src/obligation/
//      record.rs), mutant `StaleAttemptAccepted`.
//   A2 A change while pending pushes the debounce deadline:
//      `Temporal::decide` for `Temporal::Debounce` (crates/worth-signal/src/
//      time/temporal.rs), mutant `DebounceWithoutReset`.
//   A3 Environment: settlements arrive for any attempt ever started, in any
//      order, any number of times; the clock only moves forward; at most two
//      waiters, three tries and seven attempts are explored.
//   Reachability: `witnessRetryRejectsStale` (a stale settlement ignored
//   while a retry runs) and `witnessDebounceResetThenFire` (a change resets
//   a pending gate, which still fires later) are witnessed by
//   `run_quint.py witness`.
//
// Modeled Rust paths:
//   crates/worth-signal/src/obligation/record.rs: Record::step
//   crates/worth-signal/src/obligation/table.rs: the table's `step`, as
//     driven through graph commits by crates/worth-signal/tests/suite/
//     quint_traces.rs (traces replayed by `ObligationTrace`)
//   crates/worth-signal/src/time/temporal.rs: Temporal::decide (Debounce),
//     replayed by `DebounceTrace`
//
// Unmodeled Rust paths: scheduling and executor wake-ups of async nodes,
//   result payloads and their equality cut-off, backoff durations
//   (`Backoff::*` is one fixed tick here), throttle and other `Temporal`
//   variants, cancellation propagation beyond one node, and persistence of
//   obligation state across a store reopen.
//
// Conformance: `tests/suite/quint_traces.rs` drives production through
// fixed scenarios and requires its ITF traces to equal the files under
// `conformance/`; `run_quint.py trace` replays those files through
// `ObligationTrace` and `DebounceTrace`. The obligation scenario runs on a
// graph: one async node read by two nodes, each model event carried out
// as a commit (a new request, a reader starting or stopping to read it,
// an attempt ending, the clock moving) and a settlement.
module AsyncAndTemporalLifecycle {
  const CHECK_ATTEMPT: bool
  const RESET_ON_CHANGE: bool

  pure val MAX_TRIES = 3
  pure val QUIET = 3
  pure val WAITERS = Set(1, 2)

  // ---------------------------------------------------------------- obligation

  // `tries` is the try running, backing off or last failed; 0 otherwise.
  type Ob = {
    event: str, arg: int, ok: bool, restart: bool,
    phase: str, running: int, tries: int, next: int, waiters: Set[int],
    published: bool, stale: bool, rerun: bool, staleAccepted: bool,
  }

  pure def startTry(o: Ob, t: int): Ob =
    { ...o, phase: "Running", running: o.next, tries: t, next: o.next + 1 }

  // A failure is the current request's: only a new request restarts it.
  pure def needsStart(o: Ob): bool =
    o.phase == "Idle" or o.phase == "Cancelled" or (o.phase == "Ready" and o.stale)

  pure def failTry(o: Ob): Ob =
    if (o.rerun) startTry({ ...o, rerun: false }, 1)
    else if (o.tries < MAX_TRIES) { ...o, phase: "Backoff", running: -1 }
    else { ...o, phase: "Failed", running: -1 }

  pure def await(o: Ob, w: int): Ob =
    val joined = { ...o, waiters: o.waiters.union(Set(w)) }
    if (needsStart(joined)) startTry(joined, 1) else joined

  pure def release(o: Ob, w: int): Ob =
    val left = { ...o, waiters: o.waiters.exclude(Set(w)) }
    if (left.waiters.size() > 0) left
    else if (o.phase == "Running" or o.phase == "Backoff") { ...left, phase: "Cancelled", running: -1, tries: 0, rerun: false }
    else { ...left, rerun: false }

  // An idle obligation has nothing computed or published to go stale.
  pure def invalidate(o: Ob): Ob =
    val stale = { ...o, stale: true }
    if (o.phase == "Idle") o
    else if (o.phase == "Running" and o.restart) startTry(stale, 1)
    else if (o.phase == "Running") { ...stale, rerun: true }
    else if (o.phase == "Backoff") startTry(stale, 1)
    else if (o.phase == "Failed" and o.waiters.size() > 0) startTry(stale, 1)
    else if (o.phase == "Failed") { ...stale, phase: "Cancelled", tries: 0 }
    else if (stale.waiters.size() > 0 and needsStart(stale)) startTry(stale, 1)
    else stale

  pure def accepts(o: Ob, a: int): bool =
    o.phase == "Running" and (a == o.running or not(CHECK_ATTEMPT))

  pure def settle(o: Ob, a: int, ok: bool): Ob =
    if (not(accepts(o, a))) o
    else
      val checked = { ...o, staleAccepted: o.staleAccepted or a != o.running }
      if (not(ok)) failTry(checked)
      else if (o.rerun) startTry({ ...checked, published: true, rerun: false }, 1)
      else { ...checked, published: true, stale: false, phase: "Ready", running: -1, tries: 0 }

  pure def timeout(o: Ob): Ob = if (o.phase == "Running") failTry(o) else o

  pure def retry(o: Ob): Ob = if (o.phase == "Backoff") startTry(o, o.tries + 1) else o

  /// The record after event `event` with argument `arg` and outcome `ok`.
  pure def apply(o: Ob, event: str, arg: int, ok: bool): Ob =
    val after =
      if (event == "await") await(o, arg)
      else if (event == "release") release(o, arg)
      else if (event == "invalidate") invalidate(o)
      else if (event == "settle") settle(o, arg, ok)
      else if (event == "timeout") timeout(o)
      else if (event == "retry") retry(o)
      else o
    { ...after, event: event, arg: arg, ok: ok }

  pure def fresh(restart: bool): Ob = {
    event: "start", arg: 0, ok: true, restart: restart,
    phase: "Idle", running: -1, tries: 0, next: 0, waiters: Set(),
    published: false, stale: false, rerun: false, staleAccepted: false,
  }

  // ---------------------------------------------------------------- debounce

  type Db = { now: int, changed: bool, pending: int, due: int, fired: bool, lastChange: int, early: bool }

  /// `Temporal::Debounce(QUIET).decide` at `now`; registration counts as a change.
  pure def ask(d: Db, now: int, changed: bool): Db =
    val registering = d.now < 0
    val change = changed or registering
    val lastChange = if (change) now else d.lastChange
    val pending = if (d.pending < 0 and change) now else d.pending
    val due = if (change and (RESET_ON_CHANGE or d.due < 0)) now + QUIET else d.due
    if (pending < 0) { ...d, now: now, changed: changed, fired: false, lastChange: lastChange }
    else if (now >= due)
      { now: now, changed: changed, pending: -1, due: -1, fired: true, lastChange: lastChange,
        early: d.early or now - lastChange < QUIET }
    else { now: now, changed: changed, pending: pending, due: due, fired: false, lastChange: lastChange, early: d.early }

  pure val quietStart: Db = { now: -1, changed: false, pending: -1, due: -1, fired: false, lastChange: -1, early: false }

  // ---------------------------------------------------------------- system

  // Ghost history of the gate: whether a change reset the pending window,
  // and whether the last firing closed a window that was reset.
  type Gate = { resetPending: bool, firedAfterReset: bool }

  pure def gateAfter(g: Gate, d: Db, after: Db, changed: bool): Gate =
    val reset = d.pending >= 0 and changed
    if (after.fired) { resetPending: false, firedAfterReset: g.resetPending or reset }
    else { resetPending: g.resetPending or reset, firedAfterReset: false }

  var ob: Ob
  var db: Db
  var gate: Gate

  action init = {
    nondet restart = Set(true, false).oneOf()
    all { ob' = fresh(restart), db' = quietStart, gate' = { resetPending: false, firedAfterReset: false } }
  }

  action obligationStep = {
    nondet event = Set("await", "release", "invalidate", "settle", "timeout", "retry").oneOf()
    nondet waiter = WAITERS.oneOf()
    nondet attempt = 0.to(6).oneOf()
    nondet ok = Set(true, false).oneOf()
    val arg = if (event == "settle") attempt else waiter
    all { ob.next <= 6, ob' = apply(ob, event, arg, ok), db' = db, gate' = gate }
  }

  action debounceStep = {
    nondet gap = 0.to(QUIET + 1).oneOf()
    nondet changed = Set(true, false).oneOf()
    val asked = ask(db, if (db.now < 0) 0 else db.now + gap, changed)
    all { db.now <= 12, db' = asked, gate' = gateAfter(gate, db, asked, changed), ob' = ob }
  }

  action step = any { obligationStep, debounceStep }

  /// No settlement of a superseded, aborted or timed-out attempt is accepted.
  val noStaleAcceptance = not(ob.staleAccepted)
  /// An attempt runs or waits to retry only while someone waits on it.
  val aliveOnlyWithWaiters = (ob.phase == "Running" or ob.phase == "Backoff") implies ob.waiters.size() > 0
  val triesBounded = ob.tries <= MAX_TRIES
  /// Only something started can go stale (production `Record::is_consistent`).
  val staleOnlyAfterStart = ob.stale implies ob.next > 0
  /// Nobody waits on a record owed a start: every waiter is served by an
  /// attempt, a result or a failure of the current request.
  val noStrandedWaiters = needsStart(ob) implies ob.waiters.size() == 0
  /// A result is current only while the record is ready.
  val currentOnlyWhenReady = (ob.published and not(ob.stale)) implies ob.phase == "Ready"
  /// A gate fires only after its inputs were quiet for QUIET ticks.
  val debounceNeverEarly = not(db.early)
  val safety = noStaleAcceptance and aliveOnlyWithWaiters and triesBounded and staleOnlyAfterStart
    and noStrandedWaiters and currentOnlyWhenReady and debounceNeverEarly

  /// Witness: a retry (try two or later) is running and a settlement of an
  /// older, already started attempt has just been ignored.
  val witnessRetryRejectsStale = and {
    ob.event == "settle", ob.phase == "Running", ob.tries >= 2,
    ob.arg != ob.running, ob.arg < ob.next,
  }
  /// Witness: the gate has just fired, closing a window in which a change
  /// arrived while it was pending and pushed its deadline.
  val witnessDebounceResetThenFire = db.fired and gate.firedAfterReset
}

module Production {
  import AsyncAndTemporalLifecycle(CHECK_ATTEMPT = true, RESET_ON_CHANGE = true).*
}

module StaleAttemptAccepted {
  import AsyncAndTemporalLifecycle(CHECK_ATTEMPT = false, RESET_ON_CHANGE = true).*
}

module DebounceWithoutReset {
  import AsyncAndTemporalLifecycle(CHECK_ATTEMPT = true, RESET_ON_CHANGE = false).*
}

module ObligationTrace {
  import AsyncAndTemporalLifecycle(CHECK_ATTEMPT = true, RESET_ON_CHANGE = true) as Model
  type State = {
    event: str, arg: int, ok: bool, restart: bool,
    phase: str, running: int, tries: int, next: int, waiters: Set[int],
    published: bool, stale: bool, rerun: bool, staleAccepted: bool,
  }
  var trace: State
  action start = trace' = Model::fresh(true)
  action init = start
  action step = trace' = trace
  action replay(s: State): bool = trace' = Model::apply(trace, s.event, s.arg, s.ok)
  def matches(s: State): bool = trace == s
}

module DebounceTrace {
  import AsyncAndTemporalLifecycle(CHECK_ATTEMPT = true, RESET_ON_CHANGE = true) as Model
  type State = { now: int, changed: bool, pending: int, due: int, fired: bool, lastChange: int, early: bool }
  var trace: State
  action start = trace' = Model::quietStart
  action init = start
  action step = trace' = trace
  action replay(s: State): bool = trace' = Model::ask(trace, s.now, s.changed)
  def matches(s: State): bool = trace == s
}
