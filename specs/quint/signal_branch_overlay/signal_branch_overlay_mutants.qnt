module EagerSignalBranchFork {
  import signal_branch_overlay(EAGER_FORK = true, MISSING_FALLBACK = false, IGNORE_CUTOFF = false).* from "./signal_branch_overlay"
}

module MissingSignalBranchFallback {
  import signal_branch_overlay(EAGER_FORK = false, MISSING_FALLBACK = true, IGNORE_CUTOFF = false).* from "./signal_branch_overlay"
}

module MissingSignalBranchCutoff {
  import signal_branch_overlay(EAGER_FORK = false, MISSING_FALLBACK = false, IGNORE_CUTOFF = true).* from "./signal_branch_overlay"
}
