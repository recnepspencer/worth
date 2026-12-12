// Assumptions & Code-Path Map
// ReleaseRequiresCurrentReader covers both current authority and prefix identity.
// worth-store/src/replica/transfer.rs Store::match_replica compares stamped
// prefixes. Digests are collision-free names 1 and 2 for two distinct histories.
// A directory rollback keeps the signing key. The same check gates resume,
// extension and Route::request in worth-query-host/src/home/replica/read.rs.
// PositionOnly drops the identity check. witnessDiverged reaches quarantine.
// Session::remote_slots in worth-query-host/src/session/replica.rs rechecks
// standing, posture and expiry (StaleRelease, witnessRevocation).
// Omits hashing, custody, retention and network loss. One reader, one frame
// of catch-up. A suffix cannot erase an earlier disagreement. Net traces
// observe actual remote execution, release and the durable reseed reason.
module ReaderProtocol {
  const defect: str
  type State = { active: bool, current: bool, live: bool, phase: int,
    source: int, applied: int, epoch: int, digest: int, quarantined: bool,
    executed: int, released: int, escaped: bool, denied: bool }
  var s: State
  action init = s' = { active: true, current: true, live: true, phase: 0,
    source: 1, applied: 1, epoch: 1, digest: 1, quarantined: false,
    executed: 0, released: 0, escaped: false, denied: false }
  val valid = s.active and s.current and s.live
  val released = valid or defect == "stale"
  // Epoch and digest of the source at the claimed position. The follower
  // starts on epoch 1 of history 1, even if the source has since been replaced.
  val same = s.epoch == 1 and s.digest == 1
  val matchesPrefix = s.applied <= s.source and (same or defect == "position")
  action restore(end: int, epoch: int, digest: int): bool = all {
    s.phase == 0, same, s.applied == 1, s.source == 1,
    s' = { ...s, source: end, epoch: epoch, digest: digest, phase: 3 }
  }
  action resume = all { s.phase == 3, s' = { ...s, phase: 0, quarantined: not(matchesPrefix) } }
  action extend = all {
    s.phase == 0, not(s.quarantined), matchesPrefix, s.applied < s.source,
    s' = { ...s, applied: s.applied + 1 }
  }
  action admit = all { s.phase == 0, valid, not(s.quarantined), matchesPrefix,
    s.applied == s.source, s' = { ...s, phase: 1 } }
  action buffer = all { s.phase == 1, s' = { ...s, phase: 2, executed: s.executed + 1 } }
  action revoke = s' = { ...s, active: false }
  action invalidate = s' = { ...s, current: false }
  action expire = s' = { ...s, live: false }
  action finish = all {
    s.phase == 2, s' = { ...s, phase: 0, denied: not(s.active),
      escaped: s.escaped or (released and not(valid and same and s.applied == s.source)),
      released: if (released) s.released + 1 else s.released }
  }
  action step = any { admit, buffer, revoke, invalidate, expire, finish,
    restore(1, 1, 2), restore(2, 1, 2), restore(1, 2, 1), restore(2, 1, 1), resume, extend }
  val ReleaseRequiresCurrentReader = not(s.escaped) and s.released <= s.executed
    and (s.applied > 1 implies same)
    and (s.phase == 1 implies (same and s.applied == s.source))
  val witnessRevocation = s.released == 1 and s.executed == 2 and s.denied
  val witnessDiverged = s.quarantined and s.digest == 2 and s.epoch == 1 and s.applied == s.source
}
module ReplicaRead { import ReaderProtocol(defect = "none").* }
module StaleRelease { import ReaderProtocol(defect = "stale").* }
module PositionOnly { import ReaderProtocol(defect = "position").* }
module ReplicaReadTrace {
  import ReaderProtocol(defect = "none").*
  type Observation = { op: str, executed: int, released: int, diverged: bool }
  action start = init
  action replay(o: Observation): bool = any {
    all { o.op == "read", admit.then(buffer).then(finish) },
    all { o.op == "rollback", restore(1, 1, 2).then(resume) },
    all { o.op == "suspend", admit.then(buffer).then(revoke).then(finish) }
  }
  def matches(o: Observation): bool = ReleaseRequiresCurrentReader and
    s.executed == o.executed and s.released == o.released and s.quarantined == o.diverged
}
