// proof-mirror: workspaces/worth-query/crates/worth-query-execution-kernel/src/specialized_publication.rs:26-67 sha256:410332cb260680de1358b5c71414f7aa046492b2ec2b974f336a6ef2c020dd15
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/provider_execution/phase/prepared/entry_custody/specialized.rs:52-131 sha256:8f77dd58859c3c35d114a2cdee0fd4d18369c595f4c07bae0a78c0e93f21cb3d
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/workflow_definition_program/publication/coordination.rs:30-36 sha256:72e58608658a57872643732f4aa701bf98d2f69478433addba68f923082228b4
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/workflow_definition_program/retirement/outcome/coordination.rs:25-31 sha256:72e58608658a57872643732f4aa701bf98d2f69478433addba68f923082228b4
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/workflow_instance_program/publication/coordination.rs:42-48 sha256:6838fcd1cbf1c73683755ef564d5cd650921f2fd724905d81172ed0528905bf5
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/workflow_instance_program/cancellation/commit/coordination.rs:46-52 sha256:7d83a1cdd70cc39d6c2633438ccbdf4c610ab2f7eca7521640b68c67e1dba1f4
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/workflow_proposal_program/publication/coordination.rs:95-103 sha256:388a187c9b32be90c0e1573ee6e6ed320fe9989329463c6ea1cd34c4045048c5
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/workflow_transition_program/publication/commit/coordination.rs:187-193 sha256:5f16dcc30d72a64f76351aa8f0bdb11856a0c1b76406f45e8cd7d2cb1a1a6a92
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/workflow_transition_program/publication/deadline/coordination.rs:32-38 sha256:6fc48f84597270444830826f906d11b95247db851d5a899b36096b91eed45208
// -*- mode: Bluespec; -*-
// The installed specialization of the shared lifecycle publication boundary.
// Membership and readmission produce denials independently. A caller sees
// the first one required by its lifecycle kind.
module WorkflowPublicationRules {
  const REQUIRES_SEALED_CANDIDATE: bool
  const CHECKS_MEMBERSHIP: bool
  const CHECKS_READMISSION: bool
  const PRESERVES_PRECEDENCE: bool
  const PRESERVES_RECOVERY: bool

  pure val KINDS = Set("definition publication", "definition retirement",
    "instance start", "proposal", "advance", "cancellation", "deadline")
  pure val NATIVE = Set("landed", "stale", "publication denied")
  pure val TERMINALS = NATIVE.union(Set("recovered"))

  type Attempt = {
    kind: str,
    sealed: bool,
    presented: bool,
    readmitted: bool,
    native: str,
  }
  type Observation = {
    attempt: Attempt,
    previouslyLanded: bool,
    outcome: str,
  }
  var claimed: Set[str]
  var last: Observation

  pure def readmissionFirst(kind: str): bool =
    Set("definition publication", "definition retirement").contains(kind)

  pure def settle(input: Attempt, previouslyLanded: bool): str = {
    val noMembership = CHECKS_MEMBERSHIP and not(input.presented)
    val noReadmission = CHECKS_READMISSION and not(input.readmitted)
    val readmitFirst = PRESERVES_PRECEDENCE == readmissionFirst(input.kind)
    if (REQUIRES_SEALED_CANDIDATE and not(input.sealed)) "sealed candidate required"
    else if (noReadmission and (readmitFirst or not(noMembership))) "entry denied"
    else if (noMembership) "program required"
    else if (previouslyLanded and PRESERVES_RECOVERY) "recovered"
    else input.native
  }

  action init = all {
    claimed' = Set(),
    last' = {
      attempt: { kind: "", sealed: false, presented: false, readmitted: false, native: "" },
      previouslyLanded: false,
      outcome: "",
    },
  }

  action submit(attempt: Attempt): bool = {
    val previouslyLanded = claimed.contains(attempt.kind)
    val outcome = settle(attempt, previouslyLanded)
    all {
      claimed' = if (outcome == "landed") claimed.union(Set(attempt.kind)) else claimed,
      last' = { attempt: attempt, previouslyLanded: previouslyLanded, outcome: outcome },
    }
  }

  action step = {
    nondet kind = oneOf(KINDS)
    nondet sealed = oneOf(Set(false, true))
    nondet presented = oneOf(Set(false, true))
    nondet readmitted = oneOf(Set(false, true))
    nondet native = oneOf(NATIVE)
    submit({ kind: kind, sealed: sealed, presented: presented, readmitted: readmitted, native: native })
  }

  val SpecializedCandidateRequired = TERMINALS.contains(last.outcome) implies last.attempt.sealed

  val PublicationRequiresBothAuthorities =
    TERMINALS.contains(last.outcome) implies (last.attempt.presented and last.attempt.readmitted)

  val DeclaredDenialOrder =
    (KINDS.contains(last.attempt.kind) and last.attempt.sealed and not(last.attempt.presented) and not(last.attempt.readmitted))
      implies (last.outcome == (if (readmissionFirst(last.attempt.kind)) "entry denied" else "program required"))

  val RecoveryRemainsDistinct =
    (last.attempt.sealed and last.attempt.presented and last.attempt.readmitted and last.previouslyLanded)
      implies last.outcome == "recovered"
}

module WorkflowPublication {
  import WorkflowPublicationRules(REQUIRES_SEALED_CANDIDATE = true, CHECKS_MEMBERSHIP = true, CHECKS_READMISSION = true,
    PRESERVES_PRECEDENCE = true, PRESERVES_RECOVERY = true).*
}
