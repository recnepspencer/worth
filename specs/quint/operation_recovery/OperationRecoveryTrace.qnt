// -*- mode: Bluespec; -*-
module OperationRecoveryTrace {
  import OperationRecovery(CHECKS_RETRY_IDENTITY = true, REFUSES_STALE_OCCURRENCE = true, SINGLE_PUBLICATION = true, RELEASE_RETURNS_CUSTODY = true).* from "./OperationRecovery"

  type State = {
    actionName: str,
    published: bool,
    recordPresent: bool,
    returnedCustody: bool,
    stop: str,
  }

  action start = init

  action replay(s: State): bool = any {
    all { s.actionName == "foreign_retry", retry(2, true, true) },
    all { s.actionName == "denied_retry", retry(1, false, true) },
    all { s.actionName == "interrupted_retry", retry(1, true, false) },
    all { s.actionName == "retry", retry(1, true, true) },
    all { s.actionName == "release", release },
  }

  def matches(s: State): bool = and {
    AdvancesHeldOccurrence,
    SinglePublication,
    ReleaseReturnsCustody,
    CrashLeavesRecoverableState,
    s.published == (recovery.publications > 0),
    s.recordPresent == recovery.worldRecord,
    s.returnedCustody == recovery.returnedCustody,
    s.stop == recovery.stop,
  }
}
