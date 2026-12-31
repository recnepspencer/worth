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
// latest_answer_matches_current_key composes crates/worth-query-host/src/memo/answers/display.rs
// DisplayQuestion::want, finish and standing with crates/worth-signal/src/edge/pool.rs
// ObligationPool::ask and complete. Dispatch issues each attempt on a reused
// lane. MatchByKey substitutes the current ticket on a repeated key. witnessABA
// reaches the late first answer. Two keys, three launches, arbitrary reply
// order, successful launches only. Job stop reasons and launch errors are
// outside this model.
// ITF trace latest_job.itf.json
// Rust witnesses:
// crates/worth-query-open/tests/suite/display_question.rs::a_late_reply_cannot_land_after_subject_reuse
// crates/worth-query-open/tests/suite/display_question.rs::launch_failure_leaves_nothing_running
//
// Joint safety: combinedSafe checks the tracked branch, gate, deadline,
// demand and retry together. crates/worth-signal/src/graph/evaluate.rs
// Graph::evaluate replaces equal-output reads (KeepEdges) and checks the predicate
// before dispatch (OverwritePredicate). crates/worth-signal/src/graph/demand.rs
// Graph::settle_waits commits net demand (FirstDeparture).
// crates/worth-signal/src/graph/obligation/record.rs Record::complete and fail_try
// enforce expiry (UnsafeRelease), wake (NoRearm) and limit (ExtraTry).
// witnessSwitch, witnessCombined and witnessUnbounded exercise these paths. Two
// equal-valued inputs, two readers, predicate as volatile authority, unit
// debounce/backoff and two-tick timeout. Events jump to a boundary or completion
// at deadline +/- 1. 'late' records an expired publication. DebounceTrace also
// replays this projection. Durable demand, crash recovery, transport and
// disclosure outside the graph are excluded.
//
// Defer parks an existing candidate until invalidate makes it eligible.
// An idle subject can gain readers while parked. witnessDeferredStart
// reaches the first start on that edge, StrandIdle omits it. The trace
// uses a leading throttle. "complete" observes a committed rerun before
// settlement, "pull" demand before driver handoff. Neither issues work.
// SerializedTrace observes both sides of completion followed by Defer.
// EarlyDispatch starts before the gate and final readers are known.
//
// System guarantee: no settlement of a superseded, aborted or timed-out
// attempt is ever accepted; attempts run only while someone waits; tries
// stay within the retry policy; nobody waits on a record owed a start; a
// result reads as current only while ready; and a debounced gate never
// fires before its inputs were quiet for QUIET ticks (`safety`).
//
// Assumptions:
//   A1 A settlement is matched against the running attempt id before it is
//      applied: `Record::complete`
//      (crates/worth-signal/src/graph/obligation/record.rs), mutant
//      `StaleAttemptAccepted`.
//   A2 A change while pending pushes the debounce deadline:
//      `Temporal::decide` for `Temporal::Debounce`
//      (crates/worth-signal/src/time/temporal.rs), mutant `DebounceWithoutReset`.
//   A3 Environment: settlements arrive for any attempt ever started, in any
//      order, any number of times; the clock only moves forward; at most two
//      waiters, three tries and seven attempts are explored.
//   Reachability: `witnessRetryRejectsStale` (a stale settlement ignored
//   while a retry runs) and `witnessDebounceResetThenFire` (a change resets
//   a pending gate, which still fires later) are witnessed by
//   `run_quint.py witness`.
//
// Modeled Rust paths:
//   crates/worth-signal/src/graph/obligation/record.rs: Record::step,
//     Record::complete and Record::start (the dispatch transition)
//   crates/worth-signal/src/graph/demand.rs: Graph::settle_waits confirms
//     readers before dispatch. Pulls confirm but cannot issue an identity.
//   crates/worth-signal/src/graph/obligation/table.rs: the table's `step`, as
//     driven through graph commits by
//     crates/worth-signal/tests/suite/quint_traces.rs, whose traces
//     `ObligationTrace` replays
//   crates/worth-signal/src/time/temporal.rs: Temporal::decide (Debounce),
//     replayed by `DebounceTrace`
//
// Unmodeled Rust paths: scheduling and executor wake-ups of async nodes,
//   result payloads and their equality cut-off, backoff durations
//   (`Backoff::*` is one fixed tick here), throttle and other `Temporal`
//   variants, cancellation propagation beyond one node, and persistence of
//   obligation state across a store reopen.
//
// Conformance: `crates/worth-signal/tests/suite/quint_traces.rs` drives production
// through fixed scenarios and requires its ITF traces to equal the files under
// `conformance/`; `run_quint.py trace` replays those files through
// `ObligationTrace`, `SerializedTrace` and `DebounceTrace`. The obligation scenario runs on a
// graph: one async node read by two nodes, each model event carried out
// as a commit (a new request, a reader starting or stopping to read it,
// an attempt ending, the clock moving) and a settlement.
//
// ITF trace debounce_burst.itf.json
// ITF trace obligation_lifecycle.itf.json
// ITF trace serialized_rerun.itf.json
// Rust witnesses:
//   crates/worth-signal/tests/suite/quint_traces.rs::obligation_lifecycle_trace_matches_the_committed_model_trace
//   crates/worth-signal/tests/suite/quint_traces.rs::debounce_burst_trace_matches_the_committed_model_trace
//   crates/worth-signal/tests/suite/quint_traces/serialized.rs::serialized_rerun_trace_matches_the_committed_model_trace
module AsyncAndTemporalLifecycle {
  const BUG: str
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
    published: bool, stale: bool, rerun: bool, deferred: bool, staleAccepted: bool,
  }

  pure def startTry(o: Ob, t: int): Ob =
    { ...o, phase: "Running", running: o.next, tries: t, next: o.next + 1 }

  // A failure is the current request's: only a new request restarts it.
  pure def needsStart(o: Ob): bool =
    not(o.deferred) and
      (o.phase == "Idle" or o.phase == "Cancelled" or (o.phase == "Ready" and o.stale))

  pure def cancel(o: Ob): Ob =
    { ...o, phase: "Cancelled", running: -1, tries: 0, rerun: false }

  pure def failTry(o: Ob): Ob =
    if (o.deferred or o.rerun) cancel(o)
    else if (o.tries < MAX_TRIES) { ...o, phase: "Backoff", running: -1 }
    else { ...o, phase: "Failed", running: -1 }

  pure def release(o: Ob, w: int): Ob =
    val left = { ...o, waiters: o.waiters.exclude(Set(w)) }
    if (left.waiters.size() > 0) left
    else if (o.phase == "Running" or o.phase == "Backoff" or
             (o.phase == "Idle" and not(o.deferred) and o.waiters.contains(w))) cancel(left)
    else { ...left, rerun: false }

  pure def invalidate(o: Ob, deferred: bool): Ob =
    val changed = { ...o, deferred: deferred, stale: o.next > 0 }
    if (o.next == 0) changed
    else if (o.phase == "Running" and not(o.restart)) { ...changed, rerun: not(deferred) }
    else if (deferred or o.phase != "Ready") cancel(changed)
    else changed

  pure def accepts(o: Ob, a: int): bool =
    o.phase == "Running" and (a == o.running or not(CHECK_ATTEMPT))

  pure def complete(o: Ob, a: int, ok: bool): Ob =
    if (not(accepts(o, a))) o
    else
      val checked = { ...o, staleAccepted: o.staleAccepted or a != o.running }
      val done = if (not(ok)) failTry(checked)
        else { ...checked, published: true, stale: o.deferred or o.rerun,
               phase: "Ready", running: -1, tries: 0, rerun: false }
      if (BUG == "early" and o.rerun) startTry(done, 1) else done

  pure def dispatch(o: Ob, due: bool): Ob =
    if (o.waiters.size() == 0 or o.deferred) o
    else if (due and o.phase == "Backoff") startTry(o, o.tries + 1)
    else if (needsStart(o)) startTry(o, 1)
    else o

  pure def pending(o: Ob): bool = o.event == "complete" or o.event == "pull"

  /// Only dispatch consumes an identity, after all edits and reader changes.
  pure def apply(o: Ob, event: str, arg: int, ok: bool): Ob =
    val changed =
      if (event == "await" or event == "pull") { ...o, waiters: o.waiters.union(Set(arg)) }
      else if (event == "release") release(o, arg)
      else if (event == "defer" or event == "invalidate") invalidate(o, event == "defer")
      else if (event == "settle" or event == "complete") complete(o, arg, ok)
      else if (event == "timeout" and o.phase == "Running") failTry(o)
      else o
    val updated = { ...changed, event: event, arg: arg, ok: ok }
    if (pending(updated) or (BUG == "strand" and event == "invalidate" and o.phase == "Idle"))
      updated
    else dispatch(updated, event == "retry")

  pure def fresh(restart: bool): Ob = {
    event: "start", arg: 0, ok: true, restart: restart,
    phase: "Idle", running: -1, tries: 0, next: 0, waiters: Set(),
    published: false, stale: false, rerun: false, deferred: false, staleAccepted: false,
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


  // Two possible sources of the same request. reader 3 means both.
  type Joint = {
    op: str, now: int, open: bool, selected: int, edge: int, reader: int,
    phase: str, wake: int, starts: int, tries: int, finite: bool, late: bool
  }

  pure def initial(finite: bool): Joint = {
    op: "initial", now: 0, open: true, selected: 1, edge: 1, reader: 1,
    phase: "Waiting", wake: 1, starts: 0, tries: 0, finite: finite, late: false
  }

  pure def advance(j: Joint, op: str): Joint = {
    val a = { ...j, op: op }
    if (op == "close" and j.open)
      if (BUG == "overwrite") { ...a, open: false }
      else { ...a, open: false, edge: 0, phase: "Closed", wake: -1, tries: 0 }
    else if (op == "open" and not(j.open))
      { ...a, open: true, edge: j.selected, phase: "Waiting", wake: j.now + 1 }
    else if (op == "switch" and j.phase == "Waiting")
      { ...a, selected: 3 - j.selected, edge: if (BUG == "keep") j.edge else 3 - j.selected,
        wake: j.now + 1 }
    else if (op == "join") { ...a, reader: 3 }
    else if (op == "handoff" and j.phase == "Running")
      if (BUG == "cancel" and j.reader != 2)
        { ...a, reader: 2, phase: "Cancelled", wake: -1 }
      else { ...a, reader: 2 }
    else if (op == "due" and (j.phase == "Waiting" or j.phase == "Backoff"))
      { ...a, phase: "Running", now: j.wake, wake: j.wake + 2,
        starts: j.starts + 1, tries: j.tries + 1 }
    else if (Set("early", "tie", "late", "timeout").contains(op) and j.phase == "Running") {
      val now = j.wake + (if (op == "early") -1 else if (op == "late") 1 else 0)
      if (op != "timeout" and (now < j.wake or (BUG == "tie" and now == j.wake)))
        { ...a, phase: "Ready", now: now, wake: -1, tries: 0, late: now >= j.wake }
      else if (j.finite and j.tries >= 2 and BUG != "extra")
        { ...a, phase: "Failed", now: now, wake: -1 }
      else { ...a, phase: "Backoff", now: now, wake: if (BUG == "omit") -1 else now + 1 }
    } else a
  }

  pure def combinedSafe(j: Joint): bool = and {
    j.edge == (if (j.open) j.selected else 0),
    j.open == (j.phase != "Closed"),
    j.phase != "Cancelled",
    not(j.late),
    (j.phase == "Running" or j.phase == "Backoff" or j.phase == "Waiting") implies j.wake > j.now,
    j.finite implies j.tries <= 2,
    j.phase == "Failed" implies j.finite,
  }

  var joint: Joint
  val witnessFinite = joint.finite and joint.phase == "Failed" and joint.tries == 2
  val witnessReopen = joint.op == "open" and joint.phase == "Waiting" and joint.starts > 0 and joint.wake == joint.now + 1
  val witnessSwitch = joint.op == "switch" and joint.selected == 2 and joint.edge == 2
  val witnessCombined = joint.op == "tie" and joint.reader == 2 and joint.phase == "Backoff" and joint.now == 3
  val witnessUnbounded = not(joint.finite) and joint.tries > 2

  var ob: Ob
  var db: Db
  var gate: Gate

  action init = {
    nondet restart = Set(true, false).oneOf()
    nondet finite = Set(true, false).oneOf()
    all { joint' = initial(finite), ob' = fresh(restart), db' = quietStart, gate' = { resetPending: false, firedAfterReset: false } }
  }

  action obligationStep = {
    nondet event = Set("await", "release", "defer", "invalidate", "settle", "timeout",
                       "retry", "complete", "pull", "dispatch").oneOf()
    nondet waiter = WAITERS.oneOf()
    nondet attempt = 0.to(6).oneOf()
    nondet ok = Set(true, false).oneOf()
    val arg = if (event == "complete") ob.running
              else if (event == "settle") attempt
              else if (event == "invalidate" and ob.deferred) 0 else waiter
    all { ob.next <= 6, event == "complete" implies ob.rerun,
          event == "pull" implies ob.phase == "Idle" and not(ob.deferred), ob' = apply(ob, event, arg, ok), db' = db, gate' = gate }
  }

  action debounceStep = {
    nondet gap = 0.to(QUIET + 1).oneOf()
    nondet changed = Set(true, false).oneOf()
    val asked = ask(db, if (db.now < 0) 0 else db.now + gap, changed)
    all { db.now <= 12, db' = asked, gate' = gateAfter(gate, db, asked, changed), ob' = ob }
  }

  action jointStep = {
    nondet op = Set("close", "open", "switch", "join", "handoff", "due", "early", "tie", "late", "timeout").oneOf()
    all { joint' = advance(joint, op), ob' = ob, db' = db, gate' = gate }
  }
  action step = any { all { any { obligationStep, debounceStep }, joint' = joint }, jointStep }

  /// No settlement of a superseded, aborted or timed-out attempt is accepted.
  val noStaleAcceptance = not(ob.staleAccepted)
  /// An attempt runs or waits to retry only while someone waits on it.
  val aliveOnlyWithWaiters = (ob.phase == "Running" or ob.phase == "Backoff") implies ob.waiters.size() > 0
  val triesBounded = ob.tries <= MAX_TRIES
  /// Only something started can go stale (production `Record::is_consistent`).
  val staleOnlyAfterStart = ob.stale implies ob.next > 0
  /// Nobody waits on a record owed a start: every waiter is served by an
  /// attempt, a result, a failure or the pending temporal gate.
  val noStrandedWaiters = needsStart(ob) implies (pending(ob) or ob.waiters.size() == 0)
  pure def noEarlyStart(o: Ob): bool =
    (o.event == "complete" implies and {
      o.next == o.arg + 1, o.running == -1, o.stale, not(o.rerun),
      o.phase == (if (o.ok) "Ready" else "Cancelled"),
    }) and
    (o.event == "pull" implies o.next == 0)
  val witnessCommittedRerun = ob.event == "complete" and ob.stale and ob.phase == "Ready" and needsStart(ob)
  /// A result is current only while the record is ready.
  val currentOnlyWhenReady = (ob.published and not(ob.stale)) implies ob.phase == "Ready"
  /// A gate fires only after its inputs were quiet for QUIET ticks.
  val debounceNeverEarly = not(db.early)
  val safety = combinedSafe(joint) and noStaleAcceptance and aliveOnlyWithWaiters and triesBounded and staleOnlyAfterStart
    and noStrandedWaiters and noEarlyStart(ob) and currentOnlyWhenReady and debounceNeverEarly

  /// Only an idle waiter that joined during deferral can start attempt
  /// zero on invalidate. Immediate demand starts on await instead, and
  /// invalidating a running AfterCurrent attempt marks it stale.
  val witnessDeferredStart = and {
    ob.event == "invalidate", ob.arg == 0, ob.phase == "Running", ob.running == 0,
    ob.waiters.size() > 0, not(ob.deferred), not(ob.stale),
  }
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
  import AsyncAndTemporalLifecycle(BUG = "none", CHECK_ATTEMPT = true, RESET_ON_CHANGE = true).*
}

module StaleAttemptAccepted {
  import AsyncAndTemporalLifecycle(BUG = "none", CHECK_ATTEMPT = false, RESET_ON_CHANGE = true).*
}

module DebounceWithoutReset {
  import AsyncAndTemporalLifecycle(BUG = "none", CHECK_ATTEMPT = true, RESET_ON_CHANGE = false).*
}

module ObligationTrace {
  import AsyncAndTemporalLifecycle(BUG = "none", CHECK_ATTEMPT = true, RESET_ON_CHANGE = true) as Model
  type State = {
    event: str, arg: int, ok: bool, restart: bool,
    phase: str, running: int, tries: int, next: int, waiters: Set[int],
    published: bool, stale: bool, rerun: bool, deferred: bool, staleAccepted: bool,
  }
  var trace: State
  action begin(restart: bool): bool = trace' = Model::fresh(restart)
  action start = begin(true)
  action init = start
  action step = trace' = trace
  action replay(s: State): bool = trace' = Model::apply(trace, s.event, s.arg, s.ok)
  def matches(s: State): bool = and {
    trace == s, not(trace.staleAccepted), trace.tries <= Model::MAX_TRIES,
    (trace.phase == "Running" or trace.phase == "Backoff") implies trace.waiters.size() > 0,
    (trace.published and not(trace.stale)) implies trace.phase == "Ready",
    Model::noEarlyStart(trace),
    Model::needsStart(trace) implies (Model::pending(trace) or trace.waiters.size() == 0),
  }
}

module SerializedTrace {
  import ObligationTrace as Base
  action start = Base::begin(false)
  action replay(s: Base::State): bool = Base::replay(s)
  def matches(s: Base::State): bool = Base::matches(s)
}

module EarlyDispatch {
  import AsyncAndTemporalLifecycle(BUG = "early", CHECK_ATTEMPT = true, RESET_ON_CHANGE = true).*
}

module DebounceTrace {
  import AsyncAndTemporalLifecycle(BUG = "none", CHECK_ATTEMPT = true, RESET_ON_CHANGE = true) as Model
  type State = { db: Model::Db, joint: Model::Joint }
  var trace: State
  action start = trace' = { db: Model::quietStart, joint: Model::initial(false) }
  action init = start
  action step = trace' = trace
  action replay(s: State): bool = trace' =
    if (s.joint.op == "initial")
      { ...trace, db: Model::ask(trace.db, s.db.now, s.db.changed) }
    else { ...trace, joint: Model::advance(trace.joint, s.joint.op) }
  def matches(s: State): bool = trace == s and Model::combinedSafe(trace.joint) and not(trace.db.early)
}

module StrandIdle {
  import AsyncAndTemporalLifecycle(BUG = "strand", CHECK_ATTEMPT = true, RESET_ON_CHANGE = true).*
}

module KeepEdges {
  import AsyncAndTemporalLifecycle(BUG = "keep", CHECK_ATTEMPT = true, RESET_ON_CHANGE = true).*
}

module OverwritePredicate {
  import AsyncAndTemporalLifecycle(BUG = "overwrite", CHECK_ATTEMPT = true, RESET_ON_CHANGE = true).*
}

module FirstDeparture {
  import AsyncAndTemporalLifecycle(BUG = "cancel", CHECK_ATTEMPT = true, RESET_ON_CHANGE = true).*
}

module UnsafeRelease {
  import AsyncAndTemporalLifecycle(BUG = "tie", CHECK_ATTEMPT = true, RESET_ON_CHANGE = true).*
}

module NoRearm {
  import AsyncAndTemporalLifecycle(BUG = "omit", CHECK_ATTEMPT = true, RESET_ON_CHANGE = true).*
}

module ExtraTry {
  import AsyncAndTemporalLifecycle(BUG = "extra", CHECK_ATTEMPT = true, RESET_ON_CHANGE = true).*
}

// Attempt numbers are issued by the obligation's dispatch. keys is a
// ghost history of launches. A worker returns its launch index as payload.
module Latest {
  const KEY_ONLY: bool
  import AsyncAndTemporalLifecycle(BUG = "none", CHECK_ATTEMPT = true, RESET_ON_CHANGE = true) as Pool
  type Observation = { event: str, arg: int, key: int, answer: int }
  type Job = { lane: Pool::Ob, keys: List[int], view: Observation }
  var job: Job
  pure val empty: Job = {lane: Pool::fresh(true), keys: [],
    view: {event: "start", arg: 0, key: 0, answer: -1}}
  pure def advance(j: Job, event: str, arg: int): Job = {
    val v = {...j.view, event: event, arg: arg}
    if (event == "want") {
      if (arg == v.key) {...j, view: v}
      else {
        val idle = Pool::apply(j.lane, "release", 1, true)
        val lane = Pool::apply(Pool::invalidate(idle, false), "await", 1, true)
        {lane: lane, keys: j.keys.append(arg), view: {...v, key: arg, answer: -1}}
      }
    } else {
      val ticket = if (KEY_ONLY and j.keys.nth(arg) == v.key) j.lane.running else arg
      val after = Pool::complete(j.lane, ticket, true)
      val landed = j.lane.phase == "Running" and after.phase == "Ready"
      {...j, lane: after, view: {...v, answer: if (landed) arg else v.answer}}
    }
  }
  action init = job' = empty
  action step = any {
    all { job.keys.length() < 3, nondet k = Set(1,2).oneOf()
      job' = advance(job, "want", k) },
    all { job.keys.length() > 0, nondet a = 0.to(job.keys.length()-1).oneOf()
      job' = advance(job, "finish", a) }
  }
  val latest_answer_matches_current_key = and {
    job.lane.next == job.keys.length(),
    (job.lane.phase == "Ready") == (job.view.answer >= 0),
    job.view.answer >= 0 implies and {
      job.view.answer == job.keys.length()-1,
      job.keys.nth(job.view.answer) == job.view.key
    }
  }
  val witnessABA = job.keys == [1,2,1] and job.view.event == "finish" and
    job.view.arg == 0 and job.view.answer == 2
  action start = init
  action replay(s: Observation): bool = all {
    (s.event == "want" and Set(1,2).contains(s.arg)) or
    (s.event == "finish" and s.arg >= 0 and s.arg < job.keys.length()),
    job' = advance(job, s.event, s.arg)
  }
  def matches(s: Observation): bool = job.view == s and latest_answer_matches_current_key
}

module LatestTrace {
  import Latest(KEY_ONLY = false).*
}
module MatchByKey {
  import Latest(KEY_ONLY = true).*
}

module LatestReplay {
  import Latest(KEY_ONLY = false) as Live
  action start = Live::start
  action replay(s: { trace: Live::Observation }): bool = Live::replay(s.trace)
  def matches(s: { trace: Live::Observation }): bool = Live::matches(s.trace)
}
