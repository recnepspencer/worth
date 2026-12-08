// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/gesture_authorization.rs:21-106 sha256:e3cf9af1388c1aefcb2a7f39eba3af2ecb54ae3571372fa61bcc0ca6f0e87ef2
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/gesture.rs:206-299 sha256:3f8333cc2b52ed2b3aeabeac7057fb682eb48eabc64cdf285dbd33c10ada6313
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/schedule.rs:118-166 sha256:42660b917745ba5954e36a3040ce6895aa6f3460faca724035f2e5c177f1a3a5
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/temporal_contribution/catch_up.rs:186-335 sha256:fd284f2704fa7e6261982b9ed559dbcc561f7fdc0ccf342d9c0b9329a308b139
// proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted/resource_path.rs:19-40 sha256:f636576ff66767b77d0061e46864fbc2f31ef4b505d256160d0b8c8f1c9d3506
// proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted/resource_path.rs:42-118 sha256:ff76f0e0e36f7d1eb350ac5d601e35311207f3d2d056f496bf0eeb08fe1ab8d3
// Modal gestures, Home clock admission and resource-pinned capabilities.
module Authorization {
  const CHECK_ADOPT_EXPIRY: bool
  const ADMIT_BEFORE_CLOCK: bool

  type Event = { name: str, accepted: bool, live: bool,
    branch: bool, fork: bool, personal: bool, clockAllowed: bool,
    before: int, after: int, root: int, resource: int, depth: int }
  type AuthorizationState = { now: int, branch: bool, fork: bool, personal: bool,
    gesture: bool, clock: int, event: Event }
  var s: AuthorizationState

  pure val initialEvent: Event = {
    name: "Init", accepted: false, live: true, branch: false, fork: false,
    personal: true, clockAllowed: false, before: 0, after: 0,
    root: 0, resource: 0, depth: 0,
  }
  action init: bool = s' = { now: 0, branch: true, fork: true,
    personal: true, gesture: false, clock: 0, event: initialEvent }

  def live: bool = s.now == 0
  def branchAllowed: bool = s.branch and s.fork and s.personal
  def event(name: str, accepted: bool): Event =
    { ...initialEvent, name: name, accepted: accepted, live: live,
      branch: s.branch, fork: s.fork, personal: s.personal,
      before: s.clock, after: s.clock }

  action Configure(branch: bool, fork: bool, personal: bool): bool =
    s' = { ...s, branch: branch, fork: fork, personal: personal,
      event: event("Configure", true) }

  action Expire: bool =
    s' = { ...s, now: 1, event: event("Expire", true) }

  action Begin: bool = {
    val accepted = live and branchAllowed and not(s.gesture)
    s' = { ...s, gesture: s.gesture or accepted, event: event("Begin", accepted) }
  }

  action Adopt: bool = {
    val accepted = s.gesture and branchAllowed and (not(CHECK_ADOPT_EXPIRY) or live)
    s' = { ...s, gesture: s.gesture and not(accepted), event: event("Adopt", accepted) }
  }

  action CatchUp(clockAllowed: bool, eligible: bool, initialStep: bool, target: int): bool = {
    val authorized = clockAllowed and live
    val accepted = authorized and eligible
    val clock = if (initialStep and authorized and (eligible or not(ADMIT_BEFORE_CLOCK)))
      target else s.clock
    s' = { ...s, clock: clock,
      event: { ...event("CatchUp", accepted), clockAllowed: clockAllowed, after: clock } }
  }

  // Distinct rooted subgraphs. The requested endpoints stay fixed when the
  // two- or three-edge extent is evaluated in either direction.
  pure val edges = Set((0, 2), (2, 4), (4, 6), (1, 3), (3, 5), (5, 7))
  pure def forward(from: Set[int]): Set[int] =
    edges.filter(edge => from.contains(edge._1)).map(edge => edge._2)
  pure def backward(targets: Set[int]): Set[int] =
    edges.filter(edge => targets.contains(edge._2)).map(edge => edge._1)
  pure def reaches(root: int, resource: int, depth: int): bool = {
    val two = forward(forward(Set(root)))
    (if (depth == 2) two else forward(two)).contains(resource)
  }
  pure def pinned(root: int, resource: int, depth: int): bool = {
    val two = backward(backward(Set(resource)))
    (if (depth == 2) two else backward(two)).contains(root)
  }
  action Capability(root: int, resource: int, depth: int): bool =
    s' = { ...s, event: { ...event("Capability", pinned(root, resource, depth)),
      root: root, resource: resource, depth: depth } }

  action step: bool = any {
    nondet branch = Set(false, true).oneOf()
    nondet fork = Set(false, true).oneOf()
    nondet personal = Set(false, true).oneOf()
    Configure(branch, fork, personal),
    Expire,
    Begin,
    Adopt,
    nondet grant = Set(false, true).oneOf()
    nondet eligible = Set(false, true).oneOf()
    nondet initialStep = Set(false, true).oneOf()
    CatchUp(grant, eligible, initialStep, 1),
    nondet root = Set(0, 1).oneOf()
    nondet resource = Set(4, 5, 6, 7).oneOf()
    nondet depth = Set(2, 3).oneOf()
    Capability(root, resource, depth),
  }

  val ExpiredPrincipalCannotAdoptGestureOrAdvanceStep =
    (Set("Adopt", "CatchUp").contains(s.event.name) and s.event.accepted) implies s.event.live

  val UnauthorizedPrincipalCannotBeginOrAdoptGestureOrAdvanceClock = and {
    (Set("Begin", "Adopt").contains(s.event.name) and s.event.accepted)
      implies (s.event.branch and s.event.fork and s.event.personal),
    (s.event.after != s.event.before) implies (s.event.clockAllowed and s.event.live),
  }

  val RefusedCatchUpLeavesHomeClockUnchanged =
    (s.event.name == "CatchUp" and not(s.event.accepted)) implies s.event.before == s.event.after

  val MultiHopRootedCapabilityCannotBeForged =
    s.event.name == "Capability" implies
      (s.event.accepted == reaches(s.event.root, s.event.resource, s.event.depth))

  val invariant = and {
    ExpiredPrincipalCannotAdoptGestureOrAdvanceStep,
    UnauthorizedPrincipalCannotBeginOrAdoptGestureOrAdvanceClock,
    RefusedCatchUpLeavesHomeClockUnchanged,
    MultiHopRootedCapabilityCannotBeForged,
  }
}

module AuthorizationChecked {
  import Authorization(CHECK_ADOPT_EXPIRY = true, ADMIT_BEFORE_CLOCK = true).*
}
