// One row read executed by a read replica and released by its source.
//
// Assumptions & Code-Path Map
//
// System guarantee: `ReleaseRequiresCurrentReader`. No row a follower
// executed leaves the source once its reader stopped being active, current
// or within its authority's expiry.
//
// Assumptions:
//   A1 A follower's response stays private until the source revalidates it:
//      `OpsSessionExt::replicated_row` (crates/worth-query-ops/src/ext/session_ops_impl.rs)
//      releases slots only after `Core::release_after`
//      (crates/worth-query-runtime/src/core/fenced.rs) re-opens the view with the
//      reader's authority now. Mutant `StaleRelease` releases without it.
//   A2 `current` is one flag for the prefix, purpose, branch, posture and
//      request binding, each compared by equality.
//   A3 Environment: one connection, one request in flight; time may pass the
//      expiry at any step.
//   Reachability: `witnessRevocation` (one read released, a second executed
//   and then denied because the reader was revoked).
//
// Modeled Rust paths:
//   crates/worth-query-ops/src/ext/session_ops_impl.rs: OpsSessionExt::replicated_row
//   crates/worth-query-runtime/src/core/fenced.rs: Core::release_after
//
// Unmodeled Rust paths: the channel's crypto and transport loss
//   (crates/worth-net), and the local evaluation a discarded response falls
//   back to.
//
// Conformance: crates/worth-net/tests/suite/replica.rs counts the follower's
// executions and the source's releases over a real connection and requires
// its trace to equal `proofs/quint/host/replica.itf.json`, which `ReplicaReadTrace` replays.
//
// Rust witnesses:
//   crates/worth-net/tests/suite/replica.rs::replicated_row_executes_remotely_and_rechecks_standing
module ReaderProtocol {
  const stale: bool
  type State = { active: bool, current: bool, live: bool, phase: int,
    executed: int, released: int, escaped: bool, denied: bool }
  var s: State
  action init = s' = { active: true, current: true, live: true, phase: 0,
    executed: 0, released: 0, escaped: false, denied: false }
  val valid = s.active and s.current and s.live
  val released = valid or stale
  action admit = all { s.phase == 0, valid, s' = { ...s, phase: 1 } }
  action buffer = all { s.phase == 1, s' = { ...s, phase: 2, executed: s.executed + 1 } }
  action revoke = s' = { ...s, active: false }
  action invalidate = s' = { ...s, current: false }
  action expire = s' = { ...s, live: false }
  action finish = all {
    s.phase == 2, s' = { ...s, phase: 0, denied: not(s.active),
      escaped: s.escaped or (released and not(valid)),
      released: if (released) s.released + 1 else s.released }
  }
  action step = any { admit, buffer, revoke, invalidate, expire, finish }
  val ReleaseRequiresCurrentReader = not(s.escaped) and s.released <= s.executed
  val witnessRevocation = s.released == 1 and s.executed == 2 and s.denied
}
module ReplicaRead { import ReaderProtocol(stale = false).* }
module StaleRelease { import ReaderProtocol(stale = true).* }
module ReplicaReadTrace {
  import ReaderProtocol(stale = false).*
  type Observation = { op: str, executed: int, released: int }
  action start = init
  action replay(o: Observation): bool = any {
    all { o.op == "read", admit.then(buffer).then(finish) },
    all { o.op == "suspend", admit.then(buffer).then(revoke).then(finish) }
  }
  def matches(o: Observation): bool = ReleaseRequiresCurrentReader and
    s.executed == o.executed and s.released == o.released
}
