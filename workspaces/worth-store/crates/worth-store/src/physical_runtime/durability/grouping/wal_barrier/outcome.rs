use worth_store_physical_backend::ArtifactTreeFailure;

use super::PhysicalWalGroupBarrierDeclarationDenial;
use crate::physical_runtime::{
    PhysicalDispatchDenial, PhysicalDurabilityGroupBasis, PhysicalEffectRecoveryObligation,
    PhysicalExecutorCommandDenial, PhysicalWorkPreEffectDenial,
    SealedPhysicalDurabilityGroupMembers, WalDurablePhysicalMutationMembers,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalWalGroupBarrierFailureCause {
    RuntimeReleased,
    Declaration(PhysicalWalGroupBarrierDeclarationDenial),
    SubmissionDenied(crate::physical_runtime::PhysicalWorkSubmissionDenial),
    SubmissionDeferred(crate::physical_runtime::PhysicalWorkSubmissionDeferred),
    SubmissionStale(crate::physical_runtime::PhysicalWorkSubmissionStale),
    SubmissionFailed(crate::physical_runtime::PhysicalWorkSubmissionFailure),
    PreEffect(PhysicalWorkPreEffectDenial),
    Dispatch(PhysicalDispatchDenial),
    Command(PhysicalExecutorCommandDenial),
    MediaDeniedBeforeEffect(ArtifactTreeFailure),
}

pub struct IndeterminatePhysicalWalGroupBarrier {
    appended: SealedPhysicalDurabilityGroupMembers,
    recovery: PhysicalEffectRecoveryObligation,
}

pub enum PhysicalWalGroupBarrierOutcome {
    Durable(WalDurablePhysicalMutationMembers),
    BarrierNotStarted {
        appended: SealedPhysicalDurabilityGroupMembers,
        cause: PhysicalWalGroupBarrierFailureCause,
    },
    Indeterminate(IndeterminatePhysicalWalGroupBarrier),
}

impl IndeterminatePhysicalWalGroupBarrier {
    pub(in crate::physical_runtime) const fn new(
        appended: SealedPhysicalDurabilityGroupMembers,
        recovery: PhysicalEffectRecoveryObligation,
    ) -> Self {
        Self { appended, recovery }
    }

    /// What the barrier's settlement left in the recovery journal: a failed
    /// flush whose recovery record could not be written either reports
    /// `RetainedWithoutRecord`.
    pub const fn recovery_obligation(&self) -> PhysicalEffectRecoveryObligation {
        self.recovery
    }

    pub const fn basis(&self) -> PhysicalDurabilityGroupBasis {
        self.appended.basis()
    }

    pub fn member_count(&self) -> usize {
        self.appended.members().len()
    }
}
