use crate::physical_runtime::cache::staging::{
    PhysicalResidencyDenial, PhysicalWritebackClaim, PhysicalWritebackRangePosture,
};

use crate::physical_runtime::{
    PhysicalDispatchCompletion, PhysicalDispatchPlan, PhysicalWorkDurabilityRequirement,
    PhysicalWorkIntent, PhysicalWorkOperationFamily,
};
use worth_store_physical_backend::{
    ArtifactRangeWriteDurabilityRequirement, ArtifactTreeFailure, BackendQueueExecutionAdaptation,
    BackendQueueSpeculativeScope, CompletedArtifactRangeWrite,
    CompletedScheduledArtifactRangeWrite, IndeterminateArtifactRangeWrite,
    ScheduledArtifactRangeWriteOutcome,
};

use super::artifact_tree::PhysicalRecordArtifactTree;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalScheduledWritebackAdmissionDenial {
    StoreMismatch,
    FrameMismatch,
    CanonicalWorkMismatch,
    Residency(PhysicalResidencyDenial),
}

/// A single claimed frame bound to the canonical writeback intent.
#[derive(Debug)]
pub(in crate::physical_runtime) struct AdmittedWritebackFrame {
    claim: PhysicalWritebackClaim,
    coordinate: worth_store_physical_format::RecordFrameCoordinate,
    custody: worth_store_physical_format::StoreCustodyScopeIdentity,
    durability: ArtifactRangeWriteDurabilityRequirement,
    range_posture: PhysicalWritebackRangePosture,
}

#[derive(Debug)]
pub(in crate::physical_runtime) struct PhysicalScheduledWriteback {
    plan: PhysicalDispatchPlan,
    frame: AdmittedWritebackFrame,
}

#[derive(Debug)]
pub(in crate::physical_runtime) enum PhysicalScheduledWritebackOutcome {
    RetryableBeforeEffect(ArtifactTreeFailure),
    InspectionRequired(IndeterminateArtifactRangeWrite),
    WrittenButNotApplied {
        physical: CompletedArtifactRangeWrite,
        execution: PhysicalDispatchCompletion,
    },
    Completed {
        physical: CompletedArtifactRangeWrite,
        execution: PhysicalDispatchCompletion,
        claim: PhysicalWritebackClaim,
    },
}

pub(in crate::physical_runtime) struct PhysicalScheduledWritebackEffect {
    plan: PhysicalDispatchPlan,
    claim: PhysicalWritebackClaim,
    completed: Box<CompletedScheduledArtifactRangeWrite>,
}

pub(in crate::physical_runtime) type PhysicalScheduledWritebackEffectResult =
    Result<PhysicalScheduledWritebackEffect, Box<PhysicalScheduledWritebackOutcome>>;

const _: () = assert!(
    std::mem::size_of::<PhysicalScheduledWritebackEffectResult>()
        <= std::mem::size_of::<PhysicalScheduledWritebackEffect>() + std::mem::size_of::<usize>()
);

impl AdmittedWritebackFrame {
    pub(in crate::physical_runtime) fn bind(
        claim: PhysicalWritebackClaim,
        intent: &PhysicalWorkIntent,
    ) -> Result<Self, PhysicalScheduledWritebackAdmissionDenial> {
        use PhysicalScheduledWritebackAdmissionDenial as Denial;
        let claimed = claim.key();
        if claimed.store() != intent.identity().store() {
            return Err(Denial::StoreMismatch);
        }
        let coordinate = claimed.coordinate();
        if intent.scope().coordinates() != [coordinate] {
            return Err(Denial::FrameMismatch);
        }
        let PhysicalWorkDurabilityRequirement::ArtifactRangeWrite(durability) = intent.durability()
        else {
            return Err(Denial::CanonicalWorkMismatch);
        };
        if intent.operation() != PhysicalWorkOperationFamily::ArtifactRangeWrite {
            return Err(Denial::CanonicalWorkMismatch);
        }
        let range_posture = claim.range_posture();
        Ok(Self {
            claim,
            coordinate,
            custody: intent.custody_scope(),
            durability,
            range_posture,
        })
    }

    pub(in crate::physical_runtime) const fn claim(&self) -> &PhysicalWritebackClaim {
        &self.claim
    }

    pub(in crate::physical_runtime) const fn coordinate(
        &self,
    ) -> worth_store_physical_format::RecordFrameCoordinate {
        self.coordinate
    }

    pub(in crate::physical_runtime) fn bytes(&self) -> &[u8] {
        self.claim.bytes()
    }
}

impl PhysicalScheduledWriteback {
    pub(in crate::physical_runtime) const fn new(
        frame: AdmittedWritebackFrame,
        plan: PhysicalDispatchPlan,
    ) -> Self {
        Self { plan, frame }
    }

    pub(in crate::physical_runtime) const fn range_posture(&self) -> PhysicalWritebackRangePosture {
        self.frame.range_posture
    }

    pub(in crate::physical_runtime) fn execute_effect(
        self,
        artifacts: &PhysicalRecordArtifactTree<'_>,
        adaptation: BackendQueueExecutionAdaptation,
    ) -> PhysicalScheduledWritebackEffectResult {
        let scope = BackendQueueSpeculativeScope::admitted(self.frame.custody);
        let coordinate = self.frame.coordinate();
        let bytes = self.frame.bytes();
        let binding = self.plan.binding();
        let physical = match self.frame.range_posture {
            PhysicalWritebackRangePosture::ExistingRange => artifacts.write_scheduled_exact_at(
                coordinate,
                bytes,
                binding,
                adaptation,
                scope,
                self.frame.durability,
            ),
            PhysicalWritebackRangePosture::CandidateArtifactTail => artifacts
                .append_scheduled_writeback_at_eof(
                    coordinate,
                    bytes,
                    binding,
                    adaptation,
                    scope,
                    self.frame.durability,
                ),
        };
        let completed = match physical {
            ScheduledArtifactRangeWriteOutcome::DeniedBeforeEffect(failure) => {
                return Err(Box::new(
                    PhysicalScheduledWritebackOutcome::RetryableBeforeEffect(failure),
                ));
            }
            ScheduledArtifactRangeWriteOutcome::Indeterminate(failure) => {
                return Err(Box::new(
                    PhysicalScheduledWritebackOutcome::InspectionRequired(failure),
                ));
            }
            ScheduledArtifactRangeWriteOutcome::Completed(completed) => completed,
        };
        Ok(PhysicalScheduledWritebackEffect {
            plan: self.plan,
            claim: self.frame.claim,
            completed,
        })
    }
}

impl PhysicalScheduledWritebackEffect {
    pub(in crate::physical_runtime) fn settle(self) -> PhysicalScheduledWritebackOutcome {
        let Self {
            plan,
            claim,
            completed,
        } = self;
        let physical = completed.physical().clone();
        let execution = plan.complete(completed.queue());
        if !matches!(execution, PhysicalDispatchCompletion::Bound) {
            return PhysicalScheduledWritebackOutcome::WrittenButNotApplied {
                physical,
                execution,
            };
        }
        PhysicalScheduledWritebackOutcome::Completed {
            physical,
            execution,
            claim,
        }
    }
}
