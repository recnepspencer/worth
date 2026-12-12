// worth-query-host/src/session/replica.rs. One connection, a private
// response and source revalidation. Equality abstracts prefix, purpose,
// branch, posture and request binding. Time advances across expiry.
// Omits crypto, transport loss and local re-evaluation on discard.
// Replica court counts actual follower executions and source releases.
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
