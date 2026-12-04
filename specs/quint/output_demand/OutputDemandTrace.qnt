module OutputDemandTrace {
  import OutputDemand(SINGLE_DRIVER = true, READY_REQUIRES_CURRENT_OUTPUT = true,
    CLEANUP_RESPECTS_INTERESTS = true, REQUIRED_KEEPS_PREREQUISITES = true,
    READMISSION_CHECKS_IDENTITY = true).* from "./OutputDemand"

  type State = {
    took: str, caller: int, phase: str, stage: str,
    interests: int, prerequisites: int, committed: bool,
  }

  action start = init

  action replay(s: State): bool = any {
    all { s.took == "Admit", admit(s.caller, Ordinary, false) },
    all { s.took == "Join", join(s.caller) },
    all { s.took == "Begin", begin(s.caller) },
    all { s.took == "Pending", pending(s.caller) },
    all { s.took == "FinishScheduling", finishScheduling(s.caller) },
    all { s.took == "WorkBudgetExceeded", releaseDriver(s.caller) },
    all { s.took == "ProducerUnavailable", failRow(s.caller) },
    all { s.took == "BeginAfterStop", if (row.phase == Failed) idle else begin(s.caller) },
    all { s.took == "ReleaseDriver", releaseDriver(s.caller) },
    // The existing court's publish helper asserts scheduling, execution and
    // installation with an authentic committed receipt before it returns.
    all { s.took == "Publish", begin(s.caller).then(finishScheduling(s.caller))
      .then(begin(s.caller)).then(output(s.caller, false)) },
  }

  def phaseLabel: str = if (not(row.live)) "Absent" else match row.phase {
    | Admitted => "Admitted"
    | Scheduling => "Scheduling"
    | Scheduled => "Scheduled"
    | Running => "Running"
    | Output => "Output"
    | Failed => "Failed"
  }

  def stageLabel: str = if (not(row.live)) "Absent" else match rowStage {
    | BeforeReady => "BeforeReady"
    | Driven => "Driven"
    | Stopped => "Stopped"
    | PublicationPending => "PublicationPending"
    | Published => "Published"
    | Ready => "Ready"
  }

  def matches(s: State): bool = and {
    Safety,
    phaseLabel == s.phase,
    stageLabel == s.stage,
    row.interests.size() == s.interests,
    (if (row.prerequisite) 1 else 0) == s.prerequisites,
    row.committed == s.committed,
  }
}
