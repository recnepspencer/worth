// -*- mode: Bluespec; -*-
// The court retries one cancellation key after a stale read set. Only its
// outcome and receipt posture are observed. Installation succeeded in this
// fixture, so authorization booleans are model inputs for that scenario.
module WorkflowPublicationTrace {
  import WorkflowPublicationRules(REQUIRES_SEALED_CANDIDATE = true, CHECKS_MEMBERSHIP = true, CHECKS_READMISSION = true,
    PRESERVES_PRECEDENCE = true, PRESERVES_RECOVERY = true).* from "./WorkflowPublication"

  type State = { kind: str, stale: bool, outcome: str }

  action start = init

  action replay(state: State): bool =
    submit({
      kind: state.kind,
      sealed: true,
      presented: true,
      readmitted: true,
      native: if (state.stale) "stale" else "landed",
    })

  def matches(state: State): bool =
    SpecializedCandidateRequired and PublicationRequiresBothAuthorities and DeclaredDenialOrder and RecoveryRemainsDistinct
      and last.attempt.kind == state.kind and last.outcome == state.outcome
}
