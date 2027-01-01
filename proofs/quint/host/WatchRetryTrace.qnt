// Assumptions & Code-Path Map: replay the cold selector switch in RetryProtocol.
// The first evaluation is interrupted by a flip. The second has a hidden
// edit in one world. Compare both payloads and enforce HiddenRetryS8.
// ITF trace watch_retry.itf.json
// Rust witnesses:
//   crates/worth-query-open/tests/suite/host_quint_trace/recorded.rs::recorded_watch_hidden_commit_during_a_target_switch_preserves_the_delivered_value
module WatchRetryTrace {
  import RetryProtocol(CHARGE_RAW = false).* from "./HostSessionLifecycle"
  type State = { op: str, who: int, a: int, b: int, c: int, outcome: str, v1: int, v2: int }
  action start = init
  action replay(o: State): bool = all {
    pair.still.result == "ok",
    o.op == (if (pair.event == "start") "flip" else "finish"),
    pair' = advance(pair, o.op == "flip", o.op == "finish")
  }
  def matches(o: State): bool = safety and o == {
    op: pair.event, who: 0, a: 0, b: 0, c: 0, outcome: pair.still.result,
    v1: if (pair.still.result == "value") pair.still.target else 0,
    v2: if (pair.edited.result == "value") pair.edited.target else 0 }
}
