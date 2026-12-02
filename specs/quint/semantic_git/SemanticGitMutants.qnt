// -*- mode: Bluespec; -*-
/**
 * Each named mutant of milestones/semantic-git.md §9.3 the model can express, and
 * the run that kills it: the Home the run drives is the one SemanticGitSound
 * answers soundly, and the mutant loses the invariant named beside it.
 *
 *   quint test SemanticGitMutants.qnt --main=<Mutant>
 *
 * M6a, M6b and M14a are scope and ReBAC disclosure: the paired world differs only
 * in what the restricted principal may not see. M9 (canonical-key bytes after a
 * digest bucket) is below this model's abstraction and is killed in the Verus
 * reconciler and DST S2. M16 is forward compatibility: WORTH has no record
 * erasure.
 */

// M1, dropping MonotonicCounter's policy-first dispatch: the counter merges as a
// field. Loses CounterDeltaConservation.
module M1aCounterMergedAsField {
  import SemanticGit(MUTANT = "M1a", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = shipments(1, 2).expect(not(CounterDeltaConservation))
}

// M1, deduplicating independent branches by their local idempotency key.
module M1bDedupesByLocalKey {
  import SemanticGit(MUTANT = "M1b", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = shipments(1, 1).expect(not(CounterDeltaConservation))
}

// M2: ChooseAncestor reads one criss-cross base. Loses AllBasesAgree.
module M2ReadsOneBase {
  import SemanticGit(MUTANT = "M2", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = crissCrossConflict.expect(not(AllBasesAgree))
}

// M3: the parent's segment is reclaimed while a nested child's reader loan reaches
// it. Loses StoreGCPinSafety.
module M3ReclaimsUnderNestedLoan {
  import SemanticGit(MUTANT = "M3", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = reclaimUnderLoan.expect(not(StoreGCPinSafety))
}

// M4: reopen dispatches a sandbox's inherited outbox before its posture check.
// Loses SandboxNoOutboundBleed.
module M4DispatchesFromSandbox {
  import SemanticGit(MUTANT = "M4", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = sandboxReopen.expect(not(SandboxNoOutboundBleed))
}

// M5: promote_from_fork settles before importing the fork's closure. Loses
// NoDanglingParent once the fork is discarded.
module M5SettlesBeforeImport {
  import SemanticGit(MUTANT = "M5", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = promotionDiscarded.expect(not(NoDanglingParent))
}

// M6a: a data-driven Withheld row. Loses DiffNonInterference.
module M6aWithholdsByData {
  import SemanticGit(MUTANT = "M6a", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = hiddenEdit("h").expect(not(DiffNonInterference))
}

// M6b: the preview gated on the data-dependent footprint, not the predeclared scope.
module M6bGatesOnFootprint {
  import SemanticGit(MUTANT = "M6b", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = hiddenBesideShown.expect(not(DiffNonInterference))
}

// S16(b): currentness decided from the raw tips, so a source holding only hidden
// edits previews where one equal to the target is AlreadyCurrent.
module CurrentByRawTips {
  import SemanticGit(MUTANT = "CurrentByRawTips", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = hiddenEdit("h").expect(not(DiffNonInterference))
}

// M7a-integrate: a direct write integrates into protected main. Loses ProtectionAtCAS.
module M7aIntegrate {
  import SemanticGit(MUTANT = "M7a-integrate", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = directWrite.expect(not(ProtectionAtCAS))
}

module M7aCherryPick {
  import SemanticGit(MUTANT = "M7a-cherry-pick", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = protectedPick.expect(not(ProtectionAtCAS))
}

module M7aRevert {
  import SemanticGit(MUTANT = "M7a-revert", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = protectedRevert.expect(not(ProtectionAtCAS))
}

// M7b: retirement ignores forbid_delete.
module M7bRetiresProtected {
  import SemanticGit(MUTANT = "M7b", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = protectedRetire.expect(not(ProtectionAtCAS))
}

// M7c-policy-epoch: a permit from an earlier protection epoch moves main.
module M7cPolicyEpoch {
  import SemanticGit(MUTANT = "M7c-policy-epoch", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = epochDrift.expect(not(ProtectionAtCAS))
}

// M7c-review-digest: a re-proposal keeps an approval of other heads.
module M7cReviewDigest {
  import SemanticGit(MUTANT = "M7c-review-digest", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = staleDigest.expect(not(ProtectionAtCAS))
}

// M8: a ref-only fast-forward onto a commit the branch is only a second parent of.
// Loses ParentOrderCanonical (WorkspaceRefPreserved's first-parent history).
module M8SecondParentFastForward {
  import SemanticGit(MUTANT = "M8", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = secondParentOnly.expect(not(ParentOrderCanonical))
}

// M10: into_dry_run writes a partial V2 generation durably. Loses DryRunAtomic.
module M10PartialDryRun {
  import SemanticGit(MUTANT = "M10", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = dryRunCrash.expect(not(DryRunAtomic))
}

// M11: no PromotionKey fate, so recover_promotion replays a settled promotion.
// Loses SessionDurableCompletesOnce.
module M11ReplaysPromotion {
  import SemanticGit(MUTANT = "M11", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = promotionLost.expect(not(SessionDurableCompletesOnce))
}

// M12a: NamingConflict resolved by the raw authored value. Loses LineageReplayExact.
module M12aRawNameValue {
  import SemanticGit(MUTANT = "M12a", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = splitAndAmend.expect(not(LineageReplayExact))
}

// M12b: reopen serves the index file without folding the lineage it reads back.
module M12bSkipsLineageFold {
  import SemanticGit(MUTANT = "M12b", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = indexLoss.expect(not(LineageReplayExact))
}

// M13: revert of a MonotonicCounter by a non-compensating inverse. Loses
// CherryPickAndRevertSoundness and CounterDeltaConservation.
module M13NonCompensatingRevert {
  import SemanticGit(MUTANT = "M13", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = revertShipment.expect(and {
    not(CherryPickAndRevertSoundness), not(CounterDeltaConservation) })
}

// M14a: diff_within shows a ReBAC-denied subject. Loses DiffNonInterference.
module M14aSkipsSubjectFilter {
  import SemanticGit(MUTANT = "M14a", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = hiddenEdit("b").expect(not(DiffNonInterference))
}

// A fork write judged by the ceiling the fork was granted, not the live one: a
// revocation after the fork does not reach it. Loses ForkGrantCeiling.
module ForkCeilingIgnoresLiveGrant {
  import SemanticGit(MUTANT = "ForkCeilingIgnoresLiveGrant", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = forkThenRevoked.expect(and {
    outcome == "ForkWritten", not(ForkGrantCeiling) })
  run killedByAncestorForkerRevocationTest = ancestorForkerRevoked.expect(and {
    outcome == "ForkWritten", not(ForkGrantCeiling) })
}

// A fork granted the full ceiling whatever the live grant and its parent hold.
module ForkCeilingUnbound {
  import SemanticGit(MUTANT = "ForkCeilingUnbound", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = revokedThenForked.expect(not(ForkGrantCeiling))
}

// M14b: an EmergencyElevation grant persists onto main.
module M14bPersistsElevation {
  import SemanticGit(MUTANT = "M14b", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = elevation.expect(not(EmergencyElevationNeverPersists))
  // A reverted elevation fast-forwarded onto main.
  run killedByFastForwardTest = elevationRevertedThenFastForwarded.expect(
    not(EmergencyElevationNeverPersists))
}

// M14c: a concurrent grant revocation is ignored.
module M14cIgnoresRevocation {
  import SemanticGit(MUTANT = "M14c", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = grantRevoked.expect(not(ConcurrentGrantRevocationConflicts))
}

// M15: a derived output merged as a field, and a deactivated arm's ghost output.
// Lose MergedDerivedEqualsFreshEval.
module M15aMergesDerivedAsField {
  import SemanticGit(MUTANT = "M15a", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = causal.expect(not(MergedDerivedEqualsFreshEval))
}

module M15bKeepsGhostArm {
  import SemanticGit(MUTANT = "M15b", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = armSwitched.expect(not(MergedDerivedEqualsFreshEval))
}

// M17: ProgramVersionMismatch and ExternalDispatchUnsettled skipped. Lose
// ProgramEpochAndCustodySoundness.
module M17aSkipsProgramVersion {
  import SemanticGit(MUTANT = "M17a", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = crossProgram.expect(not(ProgramEpochAndCustodySoundness))
  run fastForwardKilledTest = crossProgramFastForward.expect(not(ProgramEpochAndCustodySoundness))
}

module M17bCarriesUnsettledDispatch {
  import SemanticGit(MUTANT = "M17b", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = unsettledDispatch.expect(not(ProgramEpochAndCustodySoundness))
  run fastForwardKilledTest = unsettledDispatchFastForward.expect(not(ProgramEpochAndCustodySoundness))
}

// M18: a structural child orphaned by ModifyDelete, and a merge that skips the
// incremental footprint. Lose StructuralGraphAndFootprintExactness.
module M18aOrphansChild {
  import SemanticGit(MUTANT = "M18a", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = modifyDelete.expect(not(StructuralGraphAndFootprintExactness))
}

module M18bSkipsFootprint {
  import SemanticGit(MUTANT = "M18b", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = causal.expect(not(StructuralGraphAndFootprintExactness))
}

// M19: a tampered archive admitted, and a merge or refusal without its audit event.
// Lose PortableArchiveAndAuditCompleteness.
module M19aAdmitsTamperedArchive {
  import SemanticGit(MUTANT = "M19a", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = tamperedArchive.expect(not(PortableArchiveAndAuditCompleteness))
}

module M19bOmitsAudit {
  import SemanticGit(MUTANT = "M19b", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = grantRevoked.expect(not(PortableArchiveAndAuditCompleteness))
}

// Beyond §9.3: the ancestor shortcut taken before the undone-merge check. Loses
// SourceAlreadyMergedIsNoop.
module AncestryBeforeUndone {
  import SemanticGit(MUTANT = "AncestryBeforeUndone", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = mergedThenReverted.expect(not(SourceAlreadyMergedIsNoop))
}

// A resumer's step without the session_revision compare-and-swap: an approval
// read before a cancel completes the cancelled session.
module SkipsSessionRevisionCas {
  import SemanticGit(MUTANT = "CAS", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = approvedAfterCancel.expect(not(SessionDurableCompletesOnce))
}

// The main ProductRef made durable before the Store commit that carries its
// movement: a crash at the WAL barrier leaves the owners disagreeing. Loses
// PublicationAtomic.
module SplitsPublication {
  import SemanticGit(MUTANT = "SplitsPublication", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = cutMerge.expect(not(PublicationAtomic))
}

// Main's naming lineage appended to the log before the Store commit that carries
// it is durable: a crash at the WAL barrier leaves a lineage event the Home's root
// never published. Loses PublicationAtomic (NamingLineageAtomic).
module SplitsNamingLineage {
  import SemanticGit(MUTANT = "SplitsNamingLineage", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = cutSplit.expect(and { not(PublicationAtomic), not(NamingLineageAtomic) })
}

module OmitsPreserve {
  import SemanticGit(MUTANT = "OmitsPreserve", MAX_COMMITS = 8).* from "./SemanticGit"
  run killedTest = indexLoss.expect(and {
    tip(git, "main").nameValue == 1, nameIndex.get("main") == { live: 1, value: 0 },
    not(LineageReplayExact),
  })
}


// A write from a rewound head must release the previous chain's Store pin.
module WorkspaceOrphanPin {
  import SemanticGit(MUTANT = "WorkspaceOrphanPin", MAX_COMMITS = 8).* from "./SemanticGit"
  run workspaceOrphanPinKilledTest = divergedWorkspace.expect(not(RedoTipPinSafety))
}

// The World head advances with authored rows while derived rows are absent.
module SplitsDerivedSettlement {
  import AtomicDerivedSettlement(SPLIT = true).* from "./SemanticGit"
  run splitDerivedSettlementKilledTest = published.expect(not(settlementAtomic))
}
