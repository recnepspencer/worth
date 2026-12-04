module CompetingDrivers {
  import OutputDemand(SINGLE_DRIVER = false, READY_REQUIRES_CURRENT_OUTPUT = true,
    CLEANUP_RESPECTS_INTERESTS = true, REQUIRED_KEEPS_PREREQUISITES = true,
    READMISSION_CHECKS_IDENTITY = true).* from "./OutputDemand"
}

module PrematureReady {
  import OutputDemand(SINGLE_DRIVER = true, READY_REQUIRES_CURRENT_OUTPUT = false,
    CLEANUP_RESPECTS_INTERESTS = true, REQUIRED_KEEPS_PREREQUISITES = true,
    READMISSION_CHECKS_IDENTITY = true).* from "./OutputDemand"
}

module InterestedCleanup {
  import OutputDemand(SINGLE_DRIVER = true, READY_REQUIRES_CURRENT_OUTPUT = true,
    CLEANUP_RESPECTS_INTERESTS = false, REQUIRED_KEEPS_PREREQUISITES = true,
    READMISSION_CHECKS_IDENTITY = true).* from "./OutputDemand"
}

module UnheldPrerequisite {
  import OutputDemand(SINGLE_DRIVER = true, READY_REQUIRES_CURRENT_OUTPUT = true,
    CLEANUP_RESPECTS_INTERESTS = true, REQUIRED_KEEPS_PREREQUISITES = false,
    READMISSION_CHECKS_IDENTITY = true).* from "./OutputDemand"
}

module ForeignReadmission {
  import OutputDemand(SINGLE_DRIVER = true, READY_REQUIRES_CURRENT_OUTPUT = true,
    CLEANUP_RESPECTS_INTERESTS = true, REQUIRED_KEEPS_PREREQUISITES = true,
    READMISSION_CHECKS_IDENTITY = false).* from "./OutputDemand"
}
