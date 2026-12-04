// -*- mode: Bluespec; -*-
module IgnoresRetryIdentity {
  import OperationRecovery(CHECKS_RETRY_IDENTITY = false, REFUSES_STALE_OCCURRENCE = true,
    SINGLE_PUBLICATION = true, RELEASE_RETURNS_CUSTODY = true).* from "./OperationRecovery"
}
module AdvancesStaleOccurrence {
  import OperationRecovery(CHECKS_RETRY_IDENTITY = true, REFUSES_STALE_OCCURRENCE = false,
    SINGLE_PUBLICATION = true, RELEASE_RETURNS_CUSTODY = true).* from "./OperationRecovery"
}
module RepublishesUnsettled {
  import OperationRecovery(CHECKS_RETRY_IDENTITY = true, REFUSES_STALE_OCCURRENCE = true,
    SINGLE_PUBLICATION = false, RELEASE_RETURNS_CUSTODY = true).* from "./OperationRecovery"
}
module DropsReleaseCustody {
  import OperationRecovery(CHECKS_RETRY_IDENTITY = true, REFUSES_STALE_OCCURRENCE = true,
    SINGLE_PUBLICATION = true, RELEASE_RETURNS_CUSTODY = false).* from "./OperationRecovery"
}
