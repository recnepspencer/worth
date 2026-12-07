use worth_store_buffer_pool::{
    BufferPoolQueueWriteDurability, BufferPoolWritebackQueueExecutionDeclaration,
    PhysicalResidencyDenial, PhysicalWritebackClaim, PhysicalWritebackRangePosture,
};

use crate::physical_runtime::{
    PhysicalDispatchCompletion, PhysicalDispatchPlan, PhysicalWorkIntent,
    PhysicalWorkOperationFamily,
};
use worth_store_physical_backend::{
    ArtifactRangeWriteDurabilityRequirement, ArtifactTreeFailure, BackendQueueExecutionAdaptation,
    BackendQueueSpeculativeScope, CompletedArtifactRangeWrite,
    CompletedScheduledArtifactRangeWrite, IndeterminateArtifactRangeWrite,
    ScheduledArtifactRangeWriteOutcome,
};

use super::artifact_tree::PhysicalRecordArtifactTree;

#[cfg(test)]
#[path = "scheduled_writeback/tests.rs"]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalScheduledWritebackAdmissionDenial {
    ServingRequiresInspection,
    ClaimCardinalityMismatch,
    StoreMismatch,
    PoolIncarnationMismatch,
    FrameMismatch,
    RangePostureMismatch,
    SecurityScopeMismatch,
    CanonicalWorkMismatch,
    Residency(PhysicalResidencyDenial),
}

#[derive(Debug)]
pub(in crate::physical_runtime) struct PhysicalScheduledWriteback {
    plan: PhysicalDispatchPlan,
    claim: PhysicalWritebackClaim,
    declaration: BufferPoolWritebackQueueExecutionDeclaration,
    durability: ArtifactRangeWriteDurabilityRequirement,
    range_posture: PhysicalWritebackRangePosture,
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

impl PhysicalScheduledWriteback {
    pub(in crate::physical_runtime) fn admit(
        claim: PhysicalWritebackClaim,
        declaration: BufferPoolWritebackQueueExecutionDeclaration,
        intent: &PhysicalWorkIntent,
        plan: PhysicalDispatchPlan,
    ) -> Result<Self, PhysicalScheduledWritebackAdmissionDenial> {
        Self::validate(&claim, &declaration, intent)?;
        Ok(Self {
            plan,
            claim,
            declaration,
            durability: durability(declaration.durability()),
            range_posture: declaration.range_posture(),
        })
    }

    pub(in crate::physical_runtime) const fn range_posture(&self) -> PhysicalWritebackRangePosture {
        self.range_posture
    }

    /// Requires the pool's declaration to name exactly the claimed frame of
    /// `intent`: one frame of the same store, pool incarnation, coordinate,
    /// range posture and security scope.
    pub(in crate::physical_runtime) fn validate(
        claim: &PhysicalWritebackClaim,
        declaration: &BufferPoolWritebackQueueExecutionDeclaration,
        intent: &PhysicalWorkIntent,
    ) -> Result<(), PhysicalScheduledWritebackAdmissionDenial> {
        let [claimed] = claim.frames() else {
            return Err(PhysicalScheduledWritebackAdmissionDenial::ClaimCardinalityMismatch);
        };
        if declaration.store() != claim.store_identity()
            || declaration.store() != intent.identity().store()
        {
            return Err(PhysicalScheduledWritebackAdmissionDenial::StoreMismatch);
        }
        if declaration.pool() != claim.pool_incarnation() {
            return Err(PhysicalScheduledWritebackAdmissionDenial::PoolIncarnationMismatch);
        }
        if declaration.frame() != claimed.coordinate()
            || intent.scope().coordinates() != [declaration.frame()]
        {
            return Err(PhysicalScheduledWritebackAdmissionDenial::FrameMismatch);
        }
        require_matching_range_posture(claim.range_posture(0), declaration.range_posture())?;
        if declaration.grouping_scope().security_scope_identity() != intent.security() {
            return Err(PhysicalScheduledWritebackAdmissionDenial::SecurityScopeMismatch);
        }
        if intent.operation() != PhysicalWorkOperationFamily::ArtifactRangeWrite {
            return Err(PhysicalScheduledWritebackAdmissionDenial::CanonicalWorkMismatch);
        }
        Ok(())
    }

    pub(in crate::physical_runtime) fn execute_effect(
        self,
        artifacts: &PhysicalRecordArtifactTree<'_>,
        adaptation: BackendQueueExecutionAdaptation,
    ) -> PhysicalScheduledWritebackEffectResult {
        let grouping = self.declaration.grouping_scope();
        let scope = BackendQueueSpeculativeScope::admitted(
            grouping.security_scope_identity(),
            grouping.tenant_scope(),
            grouping.key_scope(),
        );
        let coordinate = self.claim.frames()[0].coordinate();
        let bytes = self.claim.frame_bytes(0).expect("one admitted frame");
        let binding = self.plan.binding();
        let physical = match self.range_posture {
            PhysicalWritebackRangePosture::ExistingRange => artifacts.write_scheduled_exact_at(
                coordinate,
                bytes,
                binding,
                adaptation,
                scope,
                self.durability,
            ),
            PhysicalWritebackRangePosture::CandidateArtifactTail => artifacts
                .append_scheduled_writeback_at_eof(
                    coordinate,
                    bytes,
                    binding,
                    adaptation,
                    scope,
                    self.durability,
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
            claim: self.claim,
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

fn require_matching_range_posture(
    claimed: Option<PhysicalWritebackRangePosture>,
    declared: PhysicalWritebackRangePosture,
) -> Result<PhysicalWritebackRangePosture, PhysicalScheduledWritebackAdmissionDenial> {
    match claimed {
        Some(claimed) if claimed == declared => Ok(declared),
        _ => Err(PhysicalScheduledWritebackAdmissionDenial::RangePostureMismatch),
    }
}

const fn durability(
    declared: BufferPoolQueueWriteDurability,
) -> ArtifactRangeWriteDurabilityRequirement {
    match declared {
        BufferPoolQueueWriteDurability::BufferedWrite => {
            ArtifactRangeWriteDurabilityRequirement::BufferedWrite
        }
        BufferPoolQueueWriteDurability::FileDataSynchronization => {
            ArtifactRangeWriteDurabilityRequirement::FileDataSynchronization
        }
    }
}
