// proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/application_attempt/governance_materialization.rs:1-182 sha256:c7b5f4ac83927c99bc8043d3b7534821b7a8bee2bb9661c31d8681ab05f61b6a
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/application_attempt/effect_program/model.rs:65-101 sha256:e7473ce2e168cca5bd5454f13e31c8385debb6a2ce8fc7f67669b27ecdad7186
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/application_attempt/provider_execution/elevation_currentness.rs:1-107 sha256:d66cdd336bc3dd7f5a4c9d426f20d0985f4a3a35c7abb560e4b644fee7add5b5
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/provider_execution/phase/prepared/entry_custody/governance/coordination.rs:8-120 sha256:101e4625284c42966a36749342386748b0efb9e05a6a26fc9b4faeef4d264688
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/provider_execution/phase/prepared/entry_custody/governance.rs:1-17 sha256:609d435ee6832dac4ca9c8d3b1d1cf9b69ba87956299181d36281f1418332a2f
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/provider_execution/phase/prepared/entry_custody/commit_plan.rs:246-280 sha256:215fb40d3c2af32f71b734892309cb51cd06d74b1f4b99d2b20dd353941d9028
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/provider_execution/phase/prepared/entry_custody/specialized.rs:1-195 sha256:930e6710ff977423a2272fa31879bb23bf4e71e9db7f420d841f3a9db65dc653
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/provider_execution/phase/prepared/entry_custody/commit_plan/lowering.rs:1-93 sha256:f44b360452fb4005741427b2b51ea35fb2bd3e0b5904f6557cc6b72948edd46b
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/provider_execution/phase/prepared/entry_custody/publication_guards.rs:1-57 sha256:8fb4e8d506d879b67552428b4f9e74252119e7d37be01eab553bb54858e448d0
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/provider_execution/phase/prepared/entry_custody/preparation.rs:155-177 sha256:c9dbaaf54a01f966087fade8b8efc09841c0c0bc4f8949770afe0ff03aed2fed
// -*- mode: Bluespec; -*-
// A single request and its successors, plus independent capability commands.
// The input record describes what the candidate actually read and will write.
// Each attempt can present the expected sequence, a wrong subject, or an
// extra write.
module LifecycleRules {
  const CHECKS_EXACT_EFFECTS: bool
  const CHECKS_EXACT_FACTS: bool
  const CHECKS_CURRENTNESS: bool
  const HANDS_BACK_PREDECESSOR: bool
  const REFUSES_PLAIN_COMMIT: bool
  const SINGLE_USE_AUTHORITY: bool

  type Candidate = {
    kind: str,
    effects: List[str],
    facts: Set[str],
    now: int,
    issued: int,
    expires: int,
    closure: str,
    entrance: str,
  }

  type Terminal = { kind: str, outcome: str, predecessorReturned: bool }
  var landed: List[Candidate]
  var available: Set[str]
  var last: Terminal

  pure val KINDS = Set("request", "approval", "close", "review", "revocation", "delegation")

  pure def predecessor(kind: str): bool =
    Set("approval", "close", "review").contains(kind)

  pure def nextKind(kind: str): Set[str] =
    if (kind == "request") Set("approval")
    else if (kind == "approval") Set("close")
    else if (kind == "close") Set("review")
    else Set()

  pure def exactEffects(kind: str): List[str] =
    if (kind == "request") List("elevation", "review", "requester", "grant", "obligation", "scope")
    else if (kind == "approval") List("approve", "approver")
    else if (kind == "close") List("close")
    else if (kind == "review") List("complete", "reviewer")
    else if (kind == "revocation") List("revoke")
    else List("child", "parent", "grantor", "grantee", "resource")

  pure def exactFacts(kind: str): Set[str] =
    if (kind == "approval") Set("requested", "support", "review owed", "no approver")
    else if (kind == "close") Set("approved", "support", "review owed", "no closed at")
    else if (kind == "review") Set("closed", "review owed", "no reviewer", "no reviewed at")
    else if (kind == "revocation") Set("active grant", "resource")
    else Set()

  pure def current(c: Candidate): bool =
    if (Set("request", "approval").contains(c.kind)) c.issued <= c.now and c.now < c.expires
    else if (c.kind == "close" and c.closure == "revoked") c.now < c.expires
    else if (c.kind == "close") c.now >= c.expires
    // Review settles the recorded obligation after closure, even after expiry.
    else true

  pure def classify(c: Candidate): str =
    if (c.entrance == "plain" and REFUSES_PLAIN_COMMIT) "plain refused"
    else if (c.entrance == "foreign installation") "program mismatch"
    else if (c.entrance == "direct denied") "direct denied"
    else if (CHECKS_EXACT_FACTS and c.facts != exactFacts(c.kind)) "program mismatch"
    else if (CHECKS_EXACT_EFFECTS and c.effects != exactEffects(c.kind)) "program mismatch"
    else if (CHECKS_CURRENTNESS and not(current(c))) "currentness denied"
    else if (c.entrance == "stale") "stale"
    else if (c.entrance == "unresolved") "indeterminate"
    else "landed"

  action init = all {
    landed' = List(),
    available' = Set("request", "revocation", "delegation"),
    last' = { kind: "", outcome: "", predecessorReturned: false },
  }

  def records(kind: str): List[Candidate] = landed.select(c => c.kind == kind)

  action submit(c: Candidate): bool = {
    val prior = records(c.kind).length() > 0
    val outcome = classify(c)
    val returned = predecessor(c.kind)
      and outcome != "landed" and outcome != "indeterminate" and HANDS_BACK_PREDECESSOR
    val advanced = if (outcome == "landed") nextKind(c.kind) else Set()
    val consumes = outcome == "landed" or outcome == "indeterminate"
      or (predecessor(c.kind) and not(returned))
    all {
      available.contains(c.kind) or (not(SINGLE_USE_AUTHORITY) and prior),
      landed' = if (outcome == "landed") landed.append(c) else landed,
      available' = (if (consumes) available.exclude(Set(c.kind)) else available).union(advanced),
      last' = { kind: c.kind, outcome: outcome, predecessorReturned: returned },
    }
  }

  action step = {
    nondet kind = oneOf(KINDS)
    nondet effects = oneOf(Set(exactEffects(kind), exactEffects(kind).append("extra write")))
    nondet facts = oneOf(Set(exactFacts(kind), exactFacts(kind).union(Set("wrong subject"))))
    nondet now = oneOf(Set(0, 1, 2))
    nondet closure = oneOf(Set("revoked", "expired"))
    nondet entrance = oneOf(Set("installed", "plain", "foreign installation",
      "direct denied", "stale", "unresolved"))
    submit({ kind: kind, effects: effects, facts: facts, now: now, issued: 1,
      expires: 2, closure: closure, entrance: entrance })
  }

  val ExactMeaning = landed.foldl(true, (ok, c) => ok
    and c.effects == exactEffects(c.kind) and c.facts == exactFacts(c.kind))

  val DeclaredCurrentness = and {
    landed.foldl(true, (ok, c) => ok and current(c)),
    // On a valid closed obligation, expiry alone never produces a refusal.
    last.kind != "review" or last.outcome != "currentness denied",
  }

  val SingleUseCustody = and {
    KINDS.forall(kind => records(kind).length() <= 1),
    KINDS.forall(kind => records(kind).length() > 0 implies not(available.contains(kind))),
    (predecessor(last.kind) and last.outcome != "landed" and last.outcome != "indeterminate")
      implies (last.predecessorReturned and available.contains(last.kind)),
  }

  val PlainCommitRefused = landed.foldl(true, (ok, c) => ok and c.entrance != "plain")
}

module GovernanceLifecycle {
  import LifecycleRules(CHECKS_EXACT_EFFECTS = true, CHECKS_EXACT_FACTS = true,
    CHECKS_CURRENTNESS = true, HANDS_BACK_PREDECESSOR = true,
    REFUSES_PLAIN_COMMIT = true, SINGLE_USE_AUTHORITY = true).*
}
