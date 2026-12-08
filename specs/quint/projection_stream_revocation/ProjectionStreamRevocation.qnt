// proof-mirror: workspaces/worth-net/crates/worth-net/src/projection/route.rs:125-130 sha256:61c0e4686d547e2040f41d20c062dafaa2dc9b702f1f02079ed5ba8f43834135
// proof-mirror: workspaces/worth-net/crates/worth-net/src/projection/buffer.rs:43-61 sha256:d2ba16a212099ae21f64779750a8dec9401879011987658cf7ddf1140442e16b
// proof-mirror: workspaces/worth-net/crates/worth-net/src/projection/differ.rs:16-22 sha256:0b1cf183ba72bac6f3c441b0d1c36e12d3ba58f6de7bd4ab4f66c13f76136919
// proof-mirror: workspaces/worth-net/crates/worth-net/src/projection/stream.rs:194-217 sha256:7206336b06f6705a7710d6e51a2cf49524feaabcbba53d4e0914681a2ffec59b
// proof-mirror: workspaces/worth-net/crates/worth-net/src/client/cache.rs:40-49 sha256:1a2534be4e2cbe3479fad24ae67e260acfab94856e774d7b2fe0940e4ebecae1
// proof-mirror: workspaces/worth-net/crates/worth-net/src/client/cache.rs:203-208 sha256:4a7dbae1b96185190b4ecb809d5497211a3bd03a293a104537168aa0147a3478

module ProjectionStreamRevocation {
  const MUTANT: str
  const COALESCE: bool

  pure val ttl = 2
  pure val capacity = 1
  type Lease = { challengeAt: int, replyAt: int }
  type State = {
    now: int,
    disclosed: int,
    lastSent: int,
    changes: int,
    cursor: int,
    lagged: bool,
    peerSeq: int,
    visibleChanges: int,
    challengedAt: int,
    pending: Set[Lease],
    cacheUntil: int,
    cached: bool,
    connected: bool,
    revokedAt: int,
  }

  var state: State

  action init = state' = {
    now: 0, disclosed: 0, lastSent: 0, changes: 0, cursor: 0, lagged: false,
    peerSeq: 0, visibleChanges: 0,
    challengedAt: -1, pending: Set(), cacheUntil: -1,
    cached: false, connected: true, revokedAt: -1,
  }

  // A hidden commit or equal read creates no peer-visible queued work.
  action observe(newDisclosure) = {
    val changed = newDisclosure != state.disclosed
    val overflow = (changed or MUTANT == "hidden commit lags") and not(COALESCE)
      and state.changes == capacity
    val changes = if (overflow) 0 else if (not(changed)) state.changes
      else if (COALESCE) 1 else state.changes + 1
    all {
      state.revokedAt == -1,
      not(state.lagged),
      state' = { ...state, disclosed: newDisclosure, changes: changes,
        lagged: overflow, peerSeq: state.peerSeq + (if (MUTANT == "every commit") 1 else 0) },
    }
  }

  // The wire compares adjacent delivered views even after coalescing.
  action deliver = all {
    state.connected,
    state.revokedAt == -1,
    not(state.lagged),
    state.changes > 0,
    {
      val view = state.disclosed
      val increment = if (view != state.lastSent) 1 else 0
      val peerSeq = state.peerSeq + increment
      state' = { ...state, lastSent: view, changes: 0,
        peerSeq: peerSeq, cursor: peerSeq, visibleChanges: state.visibleChanges + increment }
    },
  }

  action resync = all {
    state.connected,
    state.revokedAt == -1,
    state.lagged,
    state' = { ...state, lastSent: state.disclosed, changes: 0, lagged: false,
      cursor: 0, peerSeq: 0, visibleChanges: 0, cached: false },
  }

  action withdraw = {
    all {
      state.disclosed >= 0,
      observe(-1),
    }
  }

  action challenge = all {
    state.connected,
    state.challengedAt == -1,
    state' = { ...state, challengedAt: state.now },
  }

  action issue = all {
    state.connected,
    state.revokedAt == -1,
    state.challengedAt >= 0,
    state.pending.size() == 0,
    state' = { ...state, pending: Set({ challengeAt: state.challengedAt, replyAt: state.now }) },
  }

  action receive = {
    nondet reply = state.pending.oneOf()
    val anchor = if (MUTANT == "receive-time expiry") state.now else reply.challengeAt
    val valid = state.now < anchor + ttl
    all {
      state.connected,
      state' = { ...state, pending: Set(), challengedAt: -1,
        cached: valid or state.cached,
        cacheUntil: if (valid) anchor + ttl else state.cacheUntil },
    }
  }

  action tick = {
    val now = state.now + 1
    all {
      state.now < 5,
      state' = { ...state, now: now, cached: state.cached and now < state.cacheUntil },
    }
  }

  action revoke = all {
    state.revokedAt == -1,
    state' = { ...state, revokedAt: state.now, changes: 0 },
  }

  action deliverRevoked = all {
    state.connected,
    state.revokedAt >= 0,
    state' = { ...state, connected: false, cached: false, pending: Set() },
  }

  action partition = all {
    state.connected,
    state' = { ...state, connected: false },
  }

  action reconnect = all {
    not(state.connected),
    state' = { ...state, connected: true },
  }

  action step = any {
    { nondet newDisclosure = Set(0, 1, 2).oneOf() observe(newDisclosure) },
    withdraw, deliver, resync, challenge, issue, receive, tick, revoke, deliverRevoked, partition, reconnect,
  }

  val PeerSequenceFollowsDisclosure = state.peerSeq == state.visibleChanges and state.peerSeq == state.cursor
  val BackpressureBounded = state.changes <= (if (COALESCE) 1 else capacity)
    and (state.lagged implies state.changes == 0)
  val CacheIsWithinLease = state.cached implies state.now < state.cacheUntil
  val BoundedRevocation = state.revokedAt >= 0 and state.now >= state.revokedAt + ttl
    implies not(state.cached)
  val invariant = all { PeerSequenceFollowsDisclosure, BackpressureBounded, CacheIsWithinLease, BoundedRevocation }
}

module ProjectionStreamRevocationChecked {
  import ProjectionStreamRevocation(MUTANT = "", COALESCE = false).* from "./ProjectionStreamRevocation"
}

module CoalescedProjectionChecked {
  import ProjectionStreamRevocation(MUTANT = "", COALESCE = true).* from "./ProjectionStreamRevocation"
}
