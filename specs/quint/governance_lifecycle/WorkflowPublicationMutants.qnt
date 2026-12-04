// -*- mode: Bluespec; -*-

module SkipsWorkflowMembership {
  import WorkflowPublicationRules(REQUIRES_SEALED_CANDIDATE = true, CHECKS_MEMBERSHIP = false, CHECKS_READMISSION = true,
    PRESERVES_PRECEDENCE = true, PRESERVES_RECOVERY = true).* from "./WorkflowPublication"
}

module SkipsWorkflowReadmission {
  import WorkflowPublicationRules(REQUIRES_SEALED_CANDIDATE = true, CHECKS_MEMBERSHIP = true, CHECKS_READMISSION = false,
    PRESERVES_PRECEDENCE = true, PRESERVES_RECOVERY = true).* from "./WorkflowPublication"
}

module ReversesWorkflowDenials {
  import WorkflowPublicationRules(REQUIRES_SEALED_CANDIDATE = true, CHECKS_MEMBERSHIP = true, CHECKS_READMISSION = true,
    PRESERVES_PRECEDENCE = false, PRESERVES_RECOVERY = true).* from "./WorkflowPublication"
}

module LosesWorkflowRecovery {
  import WorkflowPublicationRules(REQUIRES_SEALED_CANDIDATE = true, CHECKS_MEMBERSHIP = true, CHECKS_READMISSION = true,
    PRESERVES_PRECEDENCE = true, PRESERVES_RECOVERY = false).* from "./WorkflowPublication"
}

module AllowsUnsealedPublication {
  import WorkflowPublicationRules(REQUIRES_SEALED_CANDIDATE = false, CHECKS_MEMBERSHIP = true,
    CHECKS_READMISSION = true, PRESERVES_PRECEDENCE = true, PRESERVES_RECOVERY = true).* from "./WorkflowPublication"
}
