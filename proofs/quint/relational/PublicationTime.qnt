// Assumptions & Code-Path Map
// Compose one serialized decision with a separate reply and provider handoff.
// crates/worth-home/src/clock.rs and crates/worth-home/src/open.rs accept the
// greater of wall and recovered coverage. Store supplies an intact prefix.
// crates/worth-relational/src/commit/observations.rs owns the last lock (wait),
// crates/worth-relational/src/commit/logged.rs finishes only after this check. An
// install can preserve or revoke a grant. Home::release_after
// (crates/worth-home/src/release.rs) decides whether
// crates/worth-query-host/src/write/act.rs may return the installed answer. Safe
// requires exactly one installation and the right reply in both cases. The Rust
// trace observes the relational fence and WAL advances, not the host enum mapping.
// Home::may_dispatch (crates/worth-home/src/publish/driving.rs) checks the covered
// reservation before Dispatch::issue calls out
// (crates/worth-home/src/publish/cut/provider.rs). The finite walls 5/10/7
// straddle one exclusive lease/grant end. Abstract away row payloads, queue
// scheduling and WAL framing, checked by their own models and Rust traces.
//
// ITF trace publication_time.itf.json
// Rust witnesses:
//   crates/worth-home/tests/suite/quint_traces/publication_time.rs::publication_time_tracks_only_covered_samples_across_crashes
module PublicationTime {
  const defect: str
  type St = { wall: int, accepted: int, floor: int, before: int, last: str,
    installs: int, allowed: bool, reply: str, permit: bool, sent: bool, renewed: bool }
  pure val initial: St = { wall: 5, accepted: 5, floor: 5, before: 5, last: "start",
    installs: 0, allowed: true, reply: "", permit: false, sent: false, renewed: false }
  pure def later(x: int, y: int): int = if (x > y) x else y
  pure def permits(s: St, op: str): bool =
    if (op == "reply") s.installs > 0 and s.reply == ""
    else if (op == "install" or op == "revoke") (s.installs == 0 or s.reply != "") and s.allowed
    else if (op == "handoff") s.permit
    else if (op == "reserve") later(s.wall, s.accepted) < 10
    else Set("wait", "read", "rollback", "crash", "cover", "renew").contains(op)
  pure def apply(s: St, op: str): St = {
    val at = later(s.wall, s.accepted)
    val moved = { ...s, last: op, before: s.accepted, sent: false, renewed: false }
    val sampled = { ...moved, accepted: at }
    if (op == "wait") { ...moved, wall: 10 }
    else if (op == "rollback") { ...sampled, wall: 7 }
    else if (op == "crash") {
      val recovered = later(7, s.floor)
      { ...moved, wall: 7, accepted: recovered, floor: recovered, permit: false }
    }
    else if (op == "cover") { ...sampled, floor: if (defect == "early") s.accepted else at }
    else if (op == "install" or op == "revoke") {
      ...sampled, installs: 1, allowed: op == "install", reply: "", floor: at
    }
    else if (op == "reply") { ...sampled,
      installs: if (not(s.allowed) and defect == "retry") s.installs + 1 else s.installs,
      reply: if (s.allowed and defect != "withhold") "executed" else "withheld" }
    else if (op == "reserve") { ...sampled, permit: true, floor: at }
    else if (op == "handoff") { ...sampled, permit: false, sent: defect == "reuse" or at < 10 }
    else if (op == "renew") { ...sampled, renewed: (if (defect == "pre") s.accepted else at) < 10 }
    else sampled
  }
  pure def safe(s: St): bool = and {
    s.floor <= s.accepted,
    s.last == "crash" or s.accepted >= s.before,
    s.last != "cover" or s.floor == later(s.wall, s.before),
    s.last != "renew" or s.renewed == (later(s.wall, s.before) < 10),
    not(s.sent) or s.accepted < 10,
    s.last != "reply" or (s.installs == 1 and
      s.reply == (if (s.allowed) "executed" else "withheld")),
  }
  var state: St
  action init = state' = initial
  action step = {
    nondet op = Set("wait", "read", "rollback", "crash", "cover", "renew",
      "install", "revoke", "reply", "reserve", "handoff").oneOf()
    all { permits(state, op), state' = apply(state, op) }
  }
  val Safe = safe(state)
  val witnessLateLock = state.last == "renew" and state.before == 5 and not(state.renewed)
  val witnessReadCrash = state.last == "crash" and state.before == 10 and state.accepted == 7
  val witnessCoveredCrash = state.last == "crash" and state.wall == 7 and state.accepted == 10
  val witnessExecuted = state.last == "reply" and state.reply == "executed"
  val witnessRevoked = state.last == "reply" and state.reply == "withheld"
  val witnessLateDriver = state.last == "handoff" and not(state.sent)
}
module Publication { import PublicationTime(defect = "").* }
module SampleBeforeWait { import PublicationTime(defect = "pre").* }
module EncodeEarly { import PublicationTime(defect = "early").* }
module WithholdAuthorized { import PublicationTime(defect = "withhold").* }
module RetryWithheld { import PublicationTime(defect = "retry").* }
module ReusePermit { import PublicationTime(defect = "reuse").* }

module PublicationTrace {
  import PublicationTime(defect = "") as Model
  type State = { op: str, at: int, renewed: bool, installs: int, reply: str, permit: bool, sent: bool }
  var model: Model::St
  action start = model' = Model::initial
  action init = start
  action step = model' = model
  action replay(o: State): bool = all {
    Model::permits(model, o.op), model' = Model::apply(model, o.op),
  }
  def matches(o: State): bool = and {
    Model::safe(model), model.last == o.op, model.accepted == o.at, model.renewed == o.renewed,
    model.installs == o.installs, model.reply == o.reply, model.permit == o.permit, model.sent == o.sent,
  }
}
