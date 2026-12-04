// -*- mode: Bluespec; -*-

// Violates ExactMeaning.
module IgnoresEffects {
  import LifecycleRules(CHECKS_EXACT_EFFECTS = false, CHECKS_EXACT_FACTS = true,
    CHECKS_CURRENTNESS = true, HANDS_BACK_PREDECESSOR = true,
    REFUSES_PLAIN_COMMIT = true, SINGLE_USE_AUTHORITY = true).* from "./GovernanceLifecycle"
}

// Violates ExactMeaning.
module IgnoresFacts {
  import LifecycleRules(CHECKS_EXACT_EFFECTS = true, CHECKS_EXACT_FACTS = false,
    CHECKS_CURRENTNESS = true, HANDS_BACK_PREDECESSOR = true,
    REFUSES_PLAIN_COMMIT = true, SINGLE_USE_AUTHORITY = true).* from "./GovernanceLifecycle"
}

// Violates DeclaredCurrentness.
module IgnoresCurrentness {
  import LifecycleRules(CHECKS_EXACT_EFFECTS = true, CHECKS_EXACT_FACTS = true,
    CHECKS_CURRENTNESS = false, HANDS_BACK_PREDECESSOR = true,
    REFUSES_PLAIN_COMMIT = true, SINGLE_USE_AUTHORITY = true).* from "./GovernanceLifecycle"
}

// Violates SingleUseCustody.
module DropsPredecessor {
  import LifecycleRules(CHECKS_EXACT_EFFECTS = true, CHECKS_EXACT_FACTS = true,
    CHECKS_CURRENTNESS = true, HANDS_BACK_PREDECESSOR = false,
    REFUSES_PLAIN_COMMIT = true, SINGLE_USE_AUTHORITY = true).* from "./GovernanceLifecycle"
}

// Violates PlainCommitRefused.
module AllowsPlainCommit {
  import LifecycleRules(CHECKS_EXACT_EFFECTS = true, CHECKS_EXACT_FACTS = true,
    CHECKS_CURRENTNESS = true, HANDS_BACK_PREDECESSOR = true,
    REFUSES_PLAIN_COMMIT = false, SINGLE_USE_AUTHORITY = true).* from "./GovernanceLifecycle"
}

// Violates SingleUseCustody.
module ReusesAuthority {
  import LifecycleRules(CHECKS_EXACT_EFFECTS = true, CHECKS_EXACT_FACTS = true,
    CHECKS_CURRENTNESS = true, HANDS_BACK_PREDECESSOR = true,
    REFUSES_PLAIN_COMMIT = true, SINGLE_USE_AUTHORITY = false).* from "./GovernanceLifecycle"
}
