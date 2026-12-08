// proof-mirror: workspaces/worth-net/crates/worth-http/src/server/admission.rs:96-141 sha256:129abb20da09acf6bdb9c3d0fc06c1c1ceccf85fe82881fd36746c3e278996fa
// proof-mirror: workspaces/worth-net/crates/worth-http/src/server/admission.rs:177-186 sha256:d06e5e1114a8a442e01ec2983af6b835f861f815949a08769a006ccd06e00882
// proof-mirror: workspaces/worth-net/crates/worth-http/src/server/connection.rs:104-141 sha256:b01af9661c963a0d4b75297814a57eba9ea88eafb81231cec04aab0f1e823165
// proof-mirror: workspaces/worth-net/crates/worth-http/src/server/connection.rs:164-183 sha256:07f71c11889a6d3655709601d00659974b310717ad80c8eed417ead7c16a6577
module HttpAdmissionShutdown {
  const CAPACITY: int
  const CHECK_FENCE: bool

  var phase: str
  var live: Set[int]
  var atFence: Set[int]
  var cancelled: Set[int]
  var afterFence: Set[int]
  var h1Close: bool
  var h2Goaway: bool

  action init = all {
    phase' = "Serving",
    live' = Set(),
    atFence' = Set(),
    cancelled' = Set(),
    afterFence' = Set(),
    h1Close' = false,
    h2Goaway' = false,
  }

  action acquire(id: int): bool = all {
    not(live.contains(id)),
    live.size() < CAPACITY,
    phase == "Serving" or not(CHECK_FENCE),
    live' = live.union(Set(id)),
    atFence' = atFence,
    afterFence' = if (phase == "Serving") afterFence else afterFence.union(Set(id)),
    cancelled' = cancelled,
    phase' = phase,
    h1Close' = h1Close,
    h2Goaway' = h2Goaway,
  }

  action release(id: int): bool = all {
    live.contains(id),
    live' = live.exclude(Set(id)),
    atFence' = atFence,
    afterFence' = afterFence,
    cancelled' = cancelled,
    phase' = phase,
    h1Close' = h1Close,
    h2Goaway' = h2Goaway,
  }

  action fence: bool = all {
    phase == "Serving",
    phase' = "Draining",
    atFence' = live,
    live' = live,
    afterFence' = afterFence,
    cancelled' = cancelled,
    h1Close' = h1Close,
    h2Goaway' = h2Goaway,
  }

  action announce(h2: bool): bool = all {
    phase == "Draining",
    (h2 and not(h2Goaway)) or (not(h2) and not(h1Close)),
    h1Close' = (h1Close or not(h2)),
    h2Goaway' = (h2Goaway or h2),
    phase' = phase,
    atFence' = atFence,
    live' = live,
    afterFence' = afterFence,
    cancelled' = cancelled,
  }

  action force: bool = all {
    phase == "Draining",
    phase' = "Forced",
    cancelled' = live,
    atFence' = atFence,
    live' = live,
    afterFence' = afterFence,
    h1Close' = h1Close,
    h2Goaway' = h2Goaway,
  }

  action refuse: bool = all {
    phase != "Serving",
    phase' = phase,
    atFence' = atFence,
    live' = live,
    afterFence' = afterFence,
    cancelled' = cancelled,
    h1Close' = h1Close,
    h2Goaway' = h2Goaway,
  }

  val noNewLeaseAfterFence = afterFence == Set()
  val bounded = live.size() <= CAPACITY
  val drainKeepsOnlyPreFenceWork = phase == "Serving" or live.subseteq(atFence)
  val forcedCancelsEveryOutstandingLease = phase != "Forced" or live.subseteq(cancelled)
  val wireDrainsAfterFence = not(h1Close or h2Goaway) or phase != "Serving"
  val invariant = and {
    noNewLeaseAfterFence, bounded, drainKeepsOnlyPreFenceWork,
    forcedCancelsEveryOutstandingLease, wireDrainsAfterFence,
  }

  action step = any {
    nondet id = oneOf(0.to(CAPACITY + 1))
    acquire(id),
    nondet id = oneOf(0.to(CAPACITY + 1))
    release(id),
    fence,
    announce(false),
    announce(true),
    force,
    refuse,
  }
}

module HttpAdmissionChecked {
  import HttpAdmissionShutdown(CAPACITY = 2, CHECK_FENCE = true).*
}
