// -*- mode: Bluespec; -*-
module OperationRecovery {
  const CHECKS_RETRY_IDENTITY: bool
  const REFUSES_STALE_OCCURRENCE: bool
  const SINGLE_PUBLICATION: bool
  const RELEASE_RETURNS_CUSTODY: bool

  // Identities 1 and 2 are respectively the held occurrence and a distinct
  // occurrence. A foreign retry may present 2 even while the head is still 1.
  val held = 1
  type Recovery = {
    phase: str,
    head: int,
    worldRecord: bool,
    publications: int,
    advances: Set[(int, int)],
    abandoned: bool,
    released: bool,
    returnedCustody: bool,
    stop: str,
  }

  var recovery: Recovery

  action init = recovery' = {
    phase: "unpublished",
    head: held,
    worldRecord: true,
    publications: 0,
    advances: Set(),
    abandoned: false,
    released: false,
    returnedCustody: false,
    stop: "none",
  }

  pure def reconstructed(s: Recovery): str =
    if (s.released) "released"
    else if (not(s.worldRecord)) "settled"
    else if (s.publications > 0) "published_unsettled"
    else if (s.head != held) "stale"
    else "unpublished"

  action crash = recovery' = { ...recovery, phase: reconstructed(recovery), stop: "none" }

  action external_head_movement = all {
    recovery.phase == "unpublished",
    recovery' = { ...recovery, phase: "stale", head: 2, stop: "none" },
  }

  action retry(presented: int, executionAdmitted: bool, settle: bool): bool = all {
    recovery.worldRecord,
    not(recovery.abandoned),
    recovery' =
      if (not(executionAdmitted))
        { ...recovery, stop: "execution_denied" }
      else if ((CHECKS_RETRY_IDENTITY and presented != held)
        or (REFUSES_STALE_OCCURRENCE and recovery.phase == "stale"))
        { ...recovery, stop: "stale_occurrence" }
      else {
        val afterPublication =
          if (SINGLE_PUBLICATION and recovery.phase == "published_unsettled")
            recovery
          else { ...recovery,
            publications: recovery.publications + 1,
            advances: recovery.advances.union(Set((presented, recovery.head))),
          }
        if (settle)
          { ...afterPublication, phase: "settled", worldRecord: false, stop: "none" }
        else
          { ...afterPublication, phase: "published_unsettled", stop: "handoff" }
      },
  }

  action release = all {
    recovery.phase != "released",
    recovery' =
      if (recovery.phase == "published_unsettled")
        { ...recovery, stop: "pending_settlement" }
      else
        { ...recovery,
          phase: "released",
          released: true,
          abandoned: recovery.worldRecord,
          returnedCustody: RELEASE_RETURNS_CUSTODY,
          stop: "none",
        },
  }

  action step = any {
    {
      nondet presented = Set(1, 2).oneOf()
      nondet admitted = Set(false, true).oneOf()
      nondet settle = Set(false, true).oneOf()
      retry(presented, admitted, settle)
    },
    crash,
    external_head_movement,
    release,
  }

  val AdvancesHeldOccurrence = recovery.advances.forall(pair => pair == (held, held))
  val SinglePublication = recovery.publications <= 1
  val ReleaseReturnsCustody = recovery.phase != "released" or and {
    recovery.returnedCustody,
    if (recovery.abandoned)
      recovery.worldRecord and recovery.publications == 0
    else
      not(recovery.worldRecord) and recovery.publications == 1,
  }
  val CrashLeavesRecoverableState = and {
    // The volatile phase can be reconstructed from the durable disposition
    // and current head. Terminal release preserves the transferred custody.
    recovery.phase == reconstructed(recovery),
    (recovery.phase == "unpublished" or recovery.phase == "published_unsettled" or recovery.phase == "stale")
      implies (recovery.worldRecord and not(recovery.abandoned)),
    recovery.phase == "settled" implies (not(recovery.worldRecord) and recovery.publications > 0),
  }
}

module CheckedOperationRecovery {
  import OperationRecovery(CHECKS_RETRY_IDENTITY = true, REFUSES_STALE_OCCURRENCE = true,
    SINGLE_PUBLICATION = true, RELEASE_RETURNS_CUSTODY = true).*
}
