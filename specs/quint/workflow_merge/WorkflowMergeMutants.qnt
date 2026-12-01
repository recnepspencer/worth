// -*- mode: Bluespec; -*-
/** Each rule of the participant turned off, and the invariant that falls with it. */

// The participant never sees a workflow record, as before #620. Loses
// `NoOrphanedWorkflowSubject`.
module DropsWorkflows {
  import WorkflowMerge(CARRIES_WORKFLOWS = false, CHECKS_EVIDENCE = true,
    CHECKS_PROGRESS = true, CHECKS_PLACES = true, KEEPS_STAMPS = true,
    COMPARES_VALUES = true, REFUSES_UNPERFORMED = true).* from "./WorkflowMerge"
}

// Loses `NoStaleApprovalSurvivesMerge`.
module IgnoresEvidence {
  import WorkflowMerge(CARRIES_WORKFLOWS = true, CHECKS_EVIDENCE = false,
    CHECKS_PROGRESS = true, CHECKS_PLACES = true, KEEPS_STAMPS = true,
    COMPARES_VALUES = true, REFUSES_UNPERFORMED = true).* from "./WorkflowMerge"
}

// Gives a carried approval the merge's own revision, which forges its standing.
// Loses `NoStaleApprovalSurvivesMerge` where evidence is not checked.
module RestampsApprovals {
  import WorkflowMerge(CARRIES_WORKFLOWS = true, CHECKS_EVIDENCE = false,
    CHECKS_PROGRESS = true, CHECKS_PLACES = true, KEEPS_STAMPS = false,
    COMPARES_VALUES = true, REFUSES_UNPERFORMED = true).* from "./WorkflowMerge"
}

// Loses `DivergentTransitionsConflict`.
module JoinsHistories {
  import WorkflowMerge(CARRIES_WORKFLOWS = true, CHECKS_EVIDENCE = true,
    CHECKS_PROGRESS = false, CHECKS_PLACES = true, KEEPS_STAMPS = true,
    COMPARES_VALUES = true, REFUSES_UNPERFORMED = true).* from "./WorkflowMerge"
}

// Loses `SingleLiveInstancePerSubjectLineage`.
module IgnoresPlaces {
  import WorkflowMerge(CARRIES_WORKFLOWS = true, CHECKS_EVIDENCE = true,
    CHECKS_PROGRESS = true, CHECKS_PLACES = false, KEEPS_STAMPS = true,
    COMPARES_VALUES = true, REFUSES_UNPERFORMED = true).* from "./WorkflowMerge"
}

// Takes a value the first merge wrote again for an edit. Loses `StaleNamesAChange`.
module ComparesRevisions {
  import WorkflowMerge(CARRIES_WORKFLOWS = true, CHECKS_EVIDENCE = true,
    CHECKS_PROGRESS = true, CHECKS_PLACES = true, KEEPS_STAMPS = true,
    COMPARES_VALUES = false, REFUSES_UNPERFORMED = true).* from "./WorkflowMerge"
}

// Lands an approval nothing on the target can perform. Loses
// `ApprovalsOpenWhereTheyRun`.
module CarriesUnperformed {
  import WorkflowMerge(CARRIES_WORKFLOWS = true, CHECKS_EVIDENCE = true,
    CHECKS_PROGRESS = true, CHECKS_PLACES = true, KEEPS_STAMPS = true,
    COMPARES_VALUES = true, REFUSES_UNPERFORMED = false).* from "./WorkflowMerge"
}
