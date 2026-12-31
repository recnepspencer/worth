// Assumptions & Code-Path Map: Replay of
// crates/worth-query-open/tests/suite/host_quint_trace/delivery.rs. One initially
// visible account, rank one, advanced by one per publish. Synchronous returns
// include notify and finish, except for the blocked data callback spanning revoke.
// Rust observes entries, not wake requests. The delivery fence is sticky even
// after the viewer's grant returns. The projection and unmodeled paths are
// specified by WatchDelivery.
//
// ITF trace delivery.itf.json
// Rust witnesses:
//   crates/worth-query-open/tests/suite/host_quint_trace/delivery.rs::overflow_rearms_and_revocation_during_delivery_owes_one_more_pass
module WatchDeliveryTrace {
  import WatchDelivery(DRAIN_TAIL = true, SERIALIZE = true, INTERRUPT = true) as D from "./HostSessionLifecycle"

  type State = { op: str, who: int, a: int, b: int, c: int, outcome: str, v1: int, v2: int }
  var window: D::Registration
  var trace: State
  action start = all {
    window' = D::empty,
    trace' = { op: "start", who: 0, a: 0, b: 0, c: 0, outcome: "ok", v1: 0, v2: 0 }
  }
  action replay(o: State): bool = {
    val move = o.op == "revoke" or o.op == "grant"
    val event = if (move) "move" else if (o.op == "begin") "publish"
      else if (o.op == "return") "finish" else o.op
    val captured = D::advance(window, event)
    val raised = D::advance(captured, "notify")
    val r = if (o.op == "begin" or o.op == "revoke") raised else D::advance(raised, "finish")
    val rank = if (o.op == "drain" and r.epoch != 1) r.published + 1 else 0
    all {
      Set("open","publish","drain","begin","revoke","return","grant","close").contains(o.op),
      window' = r,
      trace' = { op: o.op, who: 0, a: 0, b: 0, c: rank, outcome: "ok",
                 v1: r.calls, v2: if (D::continuous(r)) 1 else 0 }
    }
  }
  def matches(o: State): bool = trace == o and D::valid(window)
}
