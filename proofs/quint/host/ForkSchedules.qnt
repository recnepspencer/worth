// Assumptions & Code-Path Map
// PausedIsInert: no new frontier or local intent while paused, even if an
// attempt saw Running before the pause. One due AtOrAfter, one inherited
// intent, fixed clock, successful local handler and provider (environment).
// seed: crates/worth-home/src/effects.rs prepare_child replaces BOTH tags.
// pause/resume and enable serialize in Home::publish_home. restart:
// crates/worth-home/src/open.rs replay_prefix retains the row and frontier,
// discarding attempts. claim: crates/worth-home/src/publish/driving.rs checks
// effect authority independently, inherited records never dispatch. tick:
// crates/worth-home/src/schedules.rs fire_due, split into begin and finish to
// expose crates/worth-relational/src/commit/fence.rs admit_prepared validating the
// draft home read. stale is ghost state for a changed row stamp. SkipPostureFence
// drops that check.
// Unmodeled: time progression, other branches, auth refusals, repeated
// schedules, multiple workers, provider failures and torn media. ITF maps
// tick to the atomic case, begin/finish to a blocked handler and its return.
// a,b,c observe running, effect admission and next_wake. v1,v2 are counts
// returned by tick and drive_effects. who=0 denotes the Home operator.
//
// ITF trace fork_schedules.itf.json
// Rust witnesses:
//   crates/worth-query-host/tests/suite/host_quint_trace/fork_schedules.rs::replay_preview_requires_separate_schedule_and_provider_opt_in
module ForkProtocol {
  const FENCE: bool
  type Model = { event: str, seeded: bool, running: bool, enabled: bool, due: bool,
    busy: bool, stale: bool, pending: bool, fired: bool, sent: bool, frozenDue: bool }
  pure val primary = { event: "start", seeded: false, running: true, enabled: true, due: true,
    busy: false, stale: false, pending: false, fired: false, sent: false, frozenDue: true }
  var s: Model
  action init = s' = primary
  def allowed(m: Model, op: str): bool =
    if (not(m.seeded)) op == "seed"
    else if (op == "begin") m.running and m.due and not(m.busy)
    else if (op == "finish") m.busy
    else if (op == "tick") not(m.busy)
    else Set("pause","resume","enable","restart","claim").contains(op)

  def advance(m: Model, op: str): Model = {
    val changed = Set("pause","resume","enable").contains(op)
    val busy = op == "begin" or (m.busy and op != "finish" and op != "restart")
    val fire = (op == "tick" and m.running and m.due)
      or (op == "finish" and (not(FENCE) or not(m.stale)))
    val send = op == "claim" and m.enabled and m.pending
    { event: op, seeded: true,
      running: if (op == "seed" or op == "pause") false else op == "resume" or m.running,
      enabled: op == "enable" or (op != "seed" and m.enabled),
      due: m.due and not(fire), busy: busy, stale: busy and (m.stale or changed),
      pending: fire or (m.pending and not(send)), fired: fire, sent: send,
      frozenDue: if (op == "seed" or op == "pause") m.due else m.frozenDue }
  }
  action step = {
    nondet op = Set("seed","pause","resume","enable","begin","finish","tick","restart","claim").oneOf()
    all { allowed(s, op), s' = advance(s, op) }
  }
  // frozenDue remembers the outstanding work at the last pause or seed.
  val PausedIsInert = and {
    (s.event == "seed" implies (not(s.running) and not(s.enabled))),
    (not(s.running) implies (s.due == s.frozenDue and not(s.fired)))
  }
  val witnessPausedWithDueWork = s.seeded and not(s.running) and s.due and s.busy
}
module SkipPostureFence {
  import ForkProtocol(FENCE = false).*
}
module ForkSchedules {
  import ForkProtocol(FENCE = true).*
  type State = { op: str, who: int, a: int, b: int, c: int, outcome: str, v1: int, v2: int }
  action start = init
  action replay(o: State): bool = all {
    allowed(s, o.op), s' = advance(s, o.op)
  }
  pure def bit(b: bool): int = if (b) 1 else 0
  def matches(o: State): bool = PausedIsInert and o == {
    op: s.event, who: 0, a: bit(s.running), b: bit(s.enabled), c: bit(s.running and s.due),
    outcome: if (s.event == "finish" and not(s.fired)) "conflict" else "ok",
    v1: bit(s.fired), v2: bit(s.sent) }
}
