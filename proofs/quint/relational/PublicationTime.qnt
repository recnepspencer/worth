// Assumptions & Code-Path Map
// Compose one serialized decision with a separate reply and provider handoff.
// home/clock.rs and home/open.rs accept the greater of wall and recovered
// coverage. Store supplies an intact prefix. commit/observations.rs owns the
// last lock (wait), commit/logged.rs finishes only after this check. An
// installed action changes its own reached lane (home/release.rs, write/act.rs).
// driving.rs rechecks a reservation after coverage. The finite walls 5/10/7
// straddle one exclusive lease/grant end. Abstract away row payloads, queue
// scheduling and WAL framing, checked by their own models and Rust traces.
module PublicationTime {
  const defect: str
  type St = { wall: int, accepted: int, floor: int, before: int, last: str,
    installed: bool, allowed: bool, reply: str, permit: bool, sent: bool, renewed: bool }
  pure val initial: St = { wall: 5, accepted: 5, floor: 5, before: 5, last: "start",
    installed: false, allowed: true, reply: "", permit: false, sent: false, renewed: false }
  pure def later(x: int, y: int): int = if (x > y) x else y
  pure def permits(s: St, op: str): bool =
    if (op == "reply") s.installed and s.reply == ""
    else if (op == "install") not(s.installed) and s.allowed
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
    else if (op == "install") { ...sampled, installed: true, allowed: false, floor: at }
    else if (op == "reply") { ...sampled,
      reply: if (s.allowed) "executed" else if (defect == "retry") "retry" else "withheld" }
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
    s.last != "reply" or (s.installed and s.reply == "withheld"),
  }
  var state: St
  action init = state' = initial
  action step = {
    nondet op = Set("wait", "read", "rollback", "crash", "cover", "renew",
      "install", "reply", "reserve", "handoff").oneOf()
    all { permits(state, op), state' = apply(state, op) }
  }
  val Safe = safe(state)
  val witnessLateLock = state.last == "renew" and state.before == 5 and not(state.renewed)
  val witnessReadCrash = state.last == "crash" and state.before == 10 and state.accepted == 7
  val witnessCoveredCrash = state.last == "crash" and state.wall == 7 and state.accepted == 10
  val witnessRevoked = state.last == "reply" and state.reply == "withheld"
  val witnessLateDriver = state.last == "handoff" and not(state.sent)
}
module Publication { import PublicationTime(defect = "").* }
module SampleBeforeWait { import PublicationTime(defect = "pre").* }
module EncodeEarly { import PublicationTime(defect = "early").* }
module RetryWithheld { import PublicationTime(defect = "retry").* }
module ReusePermit { import PublicationTime(defect = "reuse").* }

module PublicationTrace {
  import PublicationTime(defect = "") as Model
  type State = { op: str, at: int, renewed: bool }
  var model: Model::St
  action start = model' = Model::initial
  action init = start
  action step = model' = model
  action replay(o: State): bool = all {
    Model::permits(model, o.op), model' = Model::apply(model, o.op),
  }
  def matches(o: State): bool = and {
    Model::safe(model), model.last == o.op, model.accepted == o.at, model.renewed == o.renewed,
  }
}
