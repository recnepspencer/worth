// The monitor counts model steps from an admission. It is independent of the
// Rust trace projection. The protocol permits a caller to stop driving.
module OutputDemandProgress {
  const KEEP_DRIVING: bool
  import OutputDemand(SINGLE_DRIVER = true, READY_REQUIRES_CURRENT_OUTPUT = true,
    CLEANUP_RESPECTS_INTERESTS = true, REQUIRED_KEEPS_PREREQUISITES = true,
    READMISSION_CHECKS_IDENTITY = true) as demand from "./OutputDemand"

  var elapsed: int
  pure val Bound = 5

  action init = all { demand::init, elapsed' = 0 }

  action startDemand = {
    nondet kind = Set(demand::Ordinary, demand::Required, demand::Recovery).oneOf()
    nondet prerequisite = Set(false, true).oneOf()
    all { demand::admit(1, kind, prerequisite), elapsed' = 0 }
  }

  action drive = any {
    all { demand::row.phase == demand::Admitted, demand::begin(1) },
    demand::finishScheduling(1),
    all { demand::row.phase == demand::Scheduled, demand::begin(1) },
    demand::completePrerequisite,
    demand::output(1, false),
    demand::output(1, true),
    demand::failRow(1),
  }

  action advance = all {
    elapsed' = elapsed + 1,
    any {
      drive,
      all { not(KEEP_DRIVING), any { demand::idle, demand::releaseDriver(1) } },
    },
  }

  action step =
    if (not(demand::row.live)) startDemand
    else if (demand::terminal) all { demand::idle, elapsed' = elapsed }
    else advance

  val BoundedProgress = elapsed < Bound or demand::terminal
}

module DrivenProgress {
  import OutputDemandProgress(KEEP_DRIVING = true).* from "./OutputDemandProgress"
}

module UnattendedProgress {
  import OutputDemandProgress(KEEP_DRIVING = false).* from "./OutputDemandProgress"
}

module OutputDemandRestorationProgress {
  const ADOPT_CHECKPOINT: bool
  import OutputDemand(SINGLE_DRIVER = true, READY_REQUIRES_CURRENT_OUTPUT = true,
    CLEANUP_RESPECTS_INTERESTS = true, REQUIRED_KEEPS_PREREQUISITES = true,
    READMISSION_CHECKS_IDENTITY = true) as demand from "./OutputDemand"

  var advances: int

  // Start at the selected undo head (revision 2) with the previously
  // accepted edit publication (revision 1) still in the semantic row.
  action init = all {
    demand::initAt(2, demand::EmptyRow
      .with("live", true).with("phase", demand::Output).with("interests", Set(1))
      .with("checkpoint", demand::Accepted).with("committed", true).with("outputRevision", 1)),
    advances' = 0,
  }

  action step =
    if (demand::row.certifiedRevision != 0) all { demand::idle, advances' = advances }
    else all {
      advances' = advances + 1,
      if (demand::row.outputRevision == demand::sourceRevision) demand::certifyReady(1)
      else if (ADOPT_CHECKPOINT) demand::restoreReady(1, demand::sourceRevision)
      else demand::idle,
    }

  val RestoredReadyProgress = advances < 2 or
    demand::row.certifiedRevision == demand::sourceRevision
}

module RestoredCheckpoint {
  import OutputDemandRestorationProgress(ADOPT_CHECKPOINT = true).* from "./OutputDemandProgress"
}

module StaleSemanticJoin {
  import OutputDemandRestorationProgress(ADOPT_CHECKPOINT = false).* from "./OutputDemandProgress"
}
