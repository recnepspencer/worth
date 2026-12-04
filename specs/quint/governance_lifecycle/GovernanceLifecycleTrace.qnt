// -*- mode: Bluespec; -*-
// Replay observed commit outcomes, predecessor custody, and the real fixture
// clock boundary. The abstract binding's facts and effects come from the
// protocol model. The trace makes no measurement claim about them.
module GovernanceLifecycleTrace {
  import LifecycleRules(CHECKS_EXACT_EFFECTS = true, CHECKS_EXACT_FACTS = true,
    CHECKS_CURRENTNESS = true, HANDS_BACK_PREDECESSOR = true,
    REFUSES_PLAIN_COMMIT = true, SINGLE_USE_AUTHORITY = true).* from "./GovernanceLifecycle"

  type State = {
    kind: str,
    window: List[int],
    trustedSeconds: int,
    closure: str,
    entrance: str,
    outcome: str,
    predecessorReturned: bool,
  }

  action start = init

  action replay(s: State): bool =
    submit({
      kind: s.kind,
      effects: exactEffects(s.kind),
      facts: exactFacts(s.kind),
      now: s.trustedSeconds,
      issued: if (s.window.length() == 2) s.window.nth(0) else s.trustedSeconds,
      expires: if (s.window.length() == 2) s.window.nth(1) else s.trustedSeconds,
      closure: s.closure,
      entrance: s.entrance,
    })

  def matches(s: State): bool = and {
    ExactMeaning,
    DeclaredCurrentness,
    SingleUseCustody,
    PlainCommitRefused,
    last.kind == s.kind,
    last.outcome == s.outcome,
    last.predecessorReturned == s.predecessorReturned,
  }
}
