use worth_proof::NonEmpty;

use super::{indeterminate, one};
use crate::physical_runtime::record_serving::publication::director::RecordPublicationDirector;
use crate::physical_runtime::{
    PhysicalMutationAttempt, PhysicalMutationIndeterminateStage,
    PhysicalMutationPreSealAdmissionDetail as Detail, PhysicalMutationProgressPhase,
    PhysicalMutationProvenNoEffectCause as Cause, PhysicalMutationTerminalFact,
    PhysicalWalGroupAppendFailureCause, PhysicalWalGroupAppendOutcome, PreparedPhysicalMutation,
    RecordAppendDenial, SealedPhysicalDurabilityGroupMembers,
};

impl RecordPublicationDirector {
    pub(super) fn append_managed_wal(
        &self,
        prepared: PreparedPhysicalMutation,
        attempt: &PhysicalMutationAttempt,
        wal_first: &mut bool,
    ) -> Result<SealedPhysicalDurabilityGroupMembers, PhysicalMutationTerminalFact> {
        let effect_cutover = attempt.effect_cutover();
        if let Some(cause) = self.pre_seal_denial(attempt) {
            return Err(self.pre_effect_terminal(prepared, attempt, cause));
        }
        attempt.enter(PhysicalMutationProgressPhase::WalAppend);
        let has_extent_copy = prepared.extent_copy_source().is_some();
        let planned = match self.plan_prepared_group_for_wal(NonEmpty::new(prepared, Vec::new())) {
            Ok(planned) => planned,
            Err((members, denial)) => {
                let prepared = one(members);
                // One anchor of the batch no longer at its expected generation
                // means the committed root moved under the whole batch: no
                // anchor advances and nothing reaches the WAL.
                let cause = if self.rewrite_source_changed(&prepared)
                    || denial == RecordAppendDenial::RecordAnchorConflict
                {
                    Cause::SourceChanged
                } else if denial == RecordAppendDenial::RetentionPressure {
                    Cause::RetentionPressure
                } else {
                    Cause::AdmissionDeniedBeforeGroupSeal
                };
                return Err(self.pre_effect_terminal_with_admission_detail(
                    prepared,
                    attempt,
                    cause,
                    Some(Detail::RecordPlanning(denial)),
                ));
            }
        };
        if *wal_first {
            match self.wal_first_planned_admission(planned.first(), attempt) {
                Ok(keep) => *wal_first = keep,
                Err(cause) => return Err(self.pre_effect_terminal(one(planned), attempt, cause)),
            }
        }
        self.roots.mutations.reach_checkpoint(
            crate::physical_runtime::durability::PhysicalMutationCheckpoint::BeforeWalAppend,
        );
        match self.roots.wal.append_prepared_group(planned) {
            PhysicalWalGroupAppendOutcome::Appended(appended) => {
                attempt.commit_settlement();
                drop(effect_cutover);
                self.roots.mutations.reach_checkpoint(
                    crate::physical_runtime::durability::PhysicalMutationCheckpoint::AfterGroupSeal,
                );
                Ok(appended)
            }
            PhysicalWalGroupAppendOutcome::NotAdmitted { members, cause } => {
                let control_stop =
                    if cause == PhysicalWalGroupAppendFailureCause::OriginalRequestCancelled {
                        Some(Cause::CancelledBeforeGroupSeal)
                    } else if cause
                        == PhysicalWalGroupAppendFailureCause::OriginalRequestDeadlineElapsed
                    {
                        Some(Cause::DeadlineElapsedBeforeGroupSeal)
                    } else {
                        None
                    };
                if let Some(cause) = control_stop {
                    // A request stop is not a failed WAL admission. Preserve
                    // the existing NoEffect provenance restriction unchanged.
                    return Err(self.pre_effect_terminal(one(members), attempt, cause));
                }
                let broad = if cause == PhysicalWalGroupAppendFailureCause::PublicationGrowth {
                    Cause::RetentionPressure
                } else {
                    Cause::AdmissionDeniedBeforeGroupSeal
                };
                Err(self.pre_effect_terminal_with_admission_detail(
                    one(members),
                    attempt,
                    broad,
                    Some(Detail::WalAdmission(cause)),
                ))
            }
            PhysicalWalGroupAppendOutcome::AdmissionRejected(rejected) => {
                let detail = Detail::GroupAdmission(rejected.cause());
                Err(self.pre_effect_terminal_with_admission_detail(
                    one(rejected.into_members()),
                    attempt,
                    Cause::AdmissionDeniedBeforeGroupSeal,
                    Some(detail),
                ))
            }
            PhysicalWalGroupAppendOutcome::NotStarted(continuation) => {
                if !has_extent_copy
                    && let Some(terminal) = self.wal.settle_unstarted_managed_append(continuation)
                {
                    let terminal = PhysicalMutationTerminalFact::ProvenNoEffect(terminal);
                    attempt.install_terminal(terminal.clone());
                    return Err(terminal);
                }
                attempt.commit_settlement();
                drop(effect_cutover);
                Err(indeterminate(
                    attempt,
                    PhysicalMutationIndeterminateStage::WalAppend,
                    0,
                ))
            }
            PhysicalWalGroupAppendOutcome::PartiallyAppended(_)
            | PhysicalWalGroupAppendOutcome::Indeterminate(_) => {
                attempt.commit_settlement();
                drop(effect_cutover);
                Err(indeterminate(
                    attempt,
                    PhysicalMutationIndeterminateStage::WalAppend,
                    1,
                ))
            }
        }
    }
}
