module EagerSignalBranchFork {
  import signal_branch_overlay(MUTANT = 1).* from "./signal_branch_overlay"
}

module MissingSignalBranchFallback {
  import signal_branch_overlay(MUTANT = 2).* from "./signal_branch_overlay"
}

module MissingSignalBranchCutoff {
  import signal_branch_overlay(MUTANT = 3).* from "./signal_branch_overlay"
}

module MissingDisclosureScope {
  import signal_branch_overlay(MUTANT = 4).* from "./signal_branch_overlay"
}

module MissingSchemaVersion {
  import signal_branch_overlay(MUTANT = 5).* from "./signal_branch_overlay"
}

module PersistedVolatileInput {
  import signal_branch_overlay(MUTANT = 6).* from "./signal_branch_overlay"
}

module LeakedBranchResources {
  import signal_branch_overlay(MUTANT = 7).* from "./signal_branch_overlay"
}

module MissingPayloadChecksum {
  import signal_branch_overlay(MUTANT = 8).* from "./signal_branch_overlay"
}

module MissingBranchBasis {
  import signal_branch_overlay(MUTANT = 9).* from "./signal_branch_overlay"
}

module MissingPageSchemaVersion {
  import signal_branch_overlay(MUTANT = 10).* from "./signal_branch_overlay"
}

module RepeatedSignalTransitionEffect {
  import mixed_signal_transition(MUTANT = 1).* from "./signal_branch_overlay"
}

module WorldSelectsBeforeSignal {
  import mixed_signal_transition(MUTANT = 2).* from "./signal_branch_overlay"
}

module IncompatibleDefinitionPermitsProgramEffects {
  import preserved_signal_home(MUTANT = 1).* from "./signal_branch_overlay"
}

module MixedSignalKeepsPredecessorTopology {
  import mixed_signal_transition(MUTANT = 3).* from "./signal_branch_overlay"
}

module MixedSignalReissuesExistingDeclaration {
  import mixed_signal_transition(MUTANT = 4).* from "./signal_branch_overlay"
}

module MixedSignalAcceptsDifferentStaging {
  import mixed_signal_transition(MUTANT = 5).* from "./signal_branch_overlay"
}
