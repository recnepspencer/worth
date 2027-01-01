// Assumptions & Code-Path Map: replay the recorded watch projection of
// HostSessionLifecycle. The editor supplies write operands. All outcomes
// and payloads come from the same production transition as the safety check.
// ITF trace recorded.itf.json
// Rust witnesses:
//   crates/worth-query-open/tests/suite/host_quint_trace/recorded.rs::refusal_settles_and_recovery_needs_no_new_subscription
module RecordedTrace {
  import RecordedProtocol(FENCE = true, SETTLE = true).* from "./HostSessionLifecycle"
  type State = { op: str, who: int, a: int, b: int, c: int, outcome: str, v1: int, v2: int }
  action start = init
  action replay(o: State): bool = all {
    canTake(s, o.op), Set(0,1,2,3).contains(o.a),
    s' = advance(s, o.op, o.a)
  }
  def matches(o: State): bool = safety and o == {
    op: s.event, who: 0, a: if (s.event == "write") s.input else 0, b: 0, c: 0,
    outcome: s.result, v1: s.payload, v2: 0 }
}
