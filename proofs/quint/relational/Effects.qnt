// Assumptions & Code-Path Map
// System guarantee: Safe combines NoRetryWithoutClosedAttempts,
// InertHasNoExternalCall, RenewalPreservesOwner and NoSecondAcceptance.
// Model one standalone Home and provider, one key and two generations.
// Home::drive_effects, AdmittedDriver::run, Dispatch::renew and
// Home::finish_probe in crates/worth-home/src/publish/driving.rs
// implement send, renew and questions. reserve_effect and schedule_effect
// in crates/worth-relational/src/effects/transition.rs never reclaim expired sends
// (ExpiryResends). Home::may_dispatch checks active origin and posture
// (SkipOrigin). Renewal uses the same live claim (RenewTransfers). The writer and
// durable sync are atomic at this abstraction. Crash loses the live worker and
// preserves durable attempts. A delayed packet is independent of its task.
// The environment authenticates replies, deduplicates the operation and
// atomically closes generations including queued sends (late send witness).
// Unmodeled: caller authentication, concurrent publications within a turn,
// delay magnitude, budgets, distributed terms and storage internals.
//
// ITF trace effects.itf.json
// Rust witnesses:
//   crates/worth-home/tests/suite/quint_traces/effects.rs::effects_trace_checks_renewal_lost_closure_and_a_delayed_packet
module Effects {
  const RESEND: bool
  const BYPASS: bool
  const TRANSFER: bool
  type St = { phase: str, gen: int, closed: int, accepted: int, active: bool,
    timedOut: bool, bypassed: bool, transferred: bool, rejected: bool, delayed: int, renewed: bool }
  pure val initial: St = { phase: "pending", gen: 0, closed: 0, accepted: 0, active: true,
    timedOut: false, bypassed: false, transferred: false, rejected: false, delayed: 0, renewed: false }
  pure def advance(w: St, op: str): St = {
    val allowed = w.active or BYPASS
    val live = w.phase == "flight"
    val ask = w.phase == "held" or w.phase == "expired" or w.phase == "accepted"
    if (op == "park") { ...w, active: false }
    else if (op == "enable") { ...w, active: true }
    else if (op == "send" and allowed and w.phase == "pending" and w.gen < 2)
      { ...w, phase: "flight", gen: w.gen + 1, delayed: if (w.delayed == 0) w.gen + 1 else w.delayed,
        bypassed: w.bypassed or not(w.active) }
    else if (op == "renew" and live and allowed)
      { ...w, gen: if (TRANSFER) w.gen + 1 else w.gen, transferred: TRANSFER,
        renewed: true, bypassed: w.bypassed or not(w.active) }
    else if ((op == "expire" or op == "crash") and live)
      { ...w, phase: if (RESEND) "pending" else "expired" }
    else if (op == "timeout" and live) { ...w, phase: "held", timedOut: true }
    else if (op == "accept" and live and w.gen > w.closed)
      { ...w, phase: "accepted", accepted: if (w.accepted == 0) w.gen else w.accepted }
    else if (op == "late" and w.delayed > 0)
      { ...w, rejected: w.delayed <= w.closed, delayed: 0,
        accepted: if (w.delayed > w.closed and w.accepted == 0) w.delayed else w.accepted }
    else if ((op == "lost" or op == "seal" or op == "unknown") and allowed and ask)
      { ...w, closed: if (op != "unknown" and w.accepted == 0) w.gen else w.closed,
        phase: if (op != "seal") "held" else if (w.accepted > 0) "done" else "pending",
        bypassed: w.bypassed or not(w.active) }
    else w
  }
  pure def closedBeforeRetry(w: St): bool =
    w.gen <= w.closed + 1 and (w.phase != "pending" or w.closed == w.gen)
  pure def uniqueAcceptance(w: St): bool = w.accepted == 0 or w.accepted > w.closed
  pure def safe(w: St): bool = closedBeforeRetry(w) and not(w.bypassed) and not(w.transferred) and uniqueAcceptance(w)
  var s: St
  action init = s' = initial
  action step = {
    nondet op = Set("park","enable","send","renew","expire","crash","timeout","accept","late","lost","seal","unknown").oneOf()
    s' = advance(s,op)
  }
  val NoRetryWithoutClosedAttempts = closedBeforeRetry(s)
  val InertHasNoExternalCall = not(s.bypassed)
  val RenewalPreservesOwner = not(s.transferred)
  val NoSecondAcceptance = uniqueAcceptance(s)
  val Safe = NoRetryWithoutClosedAttempts and InertHasNoExternalCall and RenewalPreservesOwner and NoSecondAcceptance
  val witnessRetry = s.timedOut and s.gen == 2 and s.closed == 1
  val witnessLate = s.rejected
  val witnessRenew = s.renewed and s.gen == 1
  val witnessHeld = not(s.active) and s.gen == 1
}
module AdmittedEffects {
  import Effects(RESEND=false,BYPASS=false,TRANSFER=false).*
}
module ExpiryResends {
  import Effects(RESEND=true,BYPASS=false,TRANSFER=false).*
}
module SkipOrigin {
  import Effects(RESEND=false,BYPASS=true,TRANSFER=false).*
}
module RenewTransfers {
  import Effects(RESEND=false,BYPASS=false,TRANSFER=true).*
}
module EffectsTrace {
  import Effects(RESEND=false,BYPASS=false,TRANSFER=false) as Model
  type State = { op: str, phase: str, gen: int, closed: int, rejected: bool }
  var model: Model::St
  var trace: State
  pure def observe(w: Model::St, op: str): State =
    {op:op,phase:w.phase,gen:w.gen,closed:w.closed,rejected:w.rejected}
  action start = all {model'=Model::initial,trace'=observe(Model::initial,"open")}
  action init = start
  action step = all {model'=model,trace'=trace}
  action replay(o: State): bool = {
    val after=Model::advance(model,o.op)
    all {model'=after,trace'=observe(after,o.op)}
  }
  def matches(o: State): bool = trace==o and Model::safe(model)
}
