//! The installed World issuer authorizes retirement after releasing product custody.
use super::*;
use crate::branch::WorldOwnedSignalRetirement;
use worth_foundational::facade::DurableSignalBranchIdentity;
use worth_signal::facade::branch::{
    ManagedSignalBranchReferenceAdmissionDenial as ManagedDenial,
    SignalBranchBasisObservationDenial,
};
use worth_signal::facade::durability::{SignalDurableBranchHandle, SignalDurableSourceDenial};

#[derive(Debug)]
pub enum WorldSignalRetirementDenial {
    OwnerUnavailable,
    ForeignWorld,
    Observation(SignalBranchBasisObservationDenial),
    Source(SignalDurableSourceDenial),
    Signal(Box<worth_signal::facade::durability::SignalDurableRetirementDenial>),
    Bridge(Box<worth_runtime_bridge::facade::BridgeAuthoredBranchRetirementDenial>),
}

impl WorldSignalRetirementDenial {
    pub fn requires_readmission(&self) -> bool {
        use worth_runtime_bridge::facade::BridgeAuthoredBranchRetirementDenial as Bridge;
        use worth_signal::facade::durability::{
            SignalDurableAdvanceDenial, SignalDurableRetirementDenial,
        };

        let signal = match self {
            Self::Signal(cause) => cause,
            Self::Bridge(cause) => match cause.as_ref() {
                Bridge::Signal(cause) => cause,
                Bridge::Projection(_) => return false,
            },
            _ => return false,
        };
        matches!(
            signal.as_ref(),
            SignalDurableRetirementDenial::Publication(
                SignalDurableAdvanceDenial::PublicationUnsettled { .. }
            )
        )
    }
}

impl<D, I, E, Ctx, T> RuntimeWorldAuthoredSignalAttachment<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(in crate::lifecycle) fn retire_released_branch(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        retirement: &WorldOwnedSignalRetirement,
    ) -> Result<(), WorldSignalRetirementDenial> {
        use WorldSignalRetirementDenial as Denial;
        let basis = match self.basis_port().observe_current(retirement.reference()) {
            Ok(basis) => basis,
            Err(SignalBranchBasisObservationDenial::ManagedReferenceDenied {
                denial: ManagedDenial::BranchLifecycleEnded,
            }) => return Ok(()),
            Err(cause) => return Err(Denial::Observation(cause)),
        };
        let branch = DurableSignalBranchIdentity::from_recorded(self.identity, basis.branch_id().0);
        let source = self.services.source_port();
        let descriptor = source.observe(branch).map_err(Denial::Source)?;
        let expected = source
            .readmit_descriptor(&descriptor)
            .map_err(Denial::Source)?;
        if expected.basis().admission_identity() != basis.admission_identity() {
            return Err(Denial::Source(
                SignalDurableSourceDenial::DescriptorMismatch,
            ));
        }
        drop(basis);
        self.retire_selected_branch(execution, expected)
    }

    pub(in crate::lifecycle) fn retire_selected_branch(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        expected: SignalDurableBranchHandle,
    ) -> Result<(), WorldSignalRetirementDenial> {
        use WorldSignalRetirementDenial as Denial;
        let grant = self.issuer.admit_original(expected.retirement_commitment());
        match &self.projection {
            WorldAuthoredSignalProjectionOwner::SignalOnly => self
                .services
                .mutation_port()
                .retire_composite_branch(execution, expected, grant, || {})
                .map(|_| ())
                .map_err(|cause| Denial::Signal(Box::new(cause))),
            WorldAuthoredSignalProjectionOwner::Bridge(assembly) => assembly
                .upgrade()
                .ok_or(Denial::OwnerUnavailable)?
                .retire_composed_branch(execution, expected, grant)
                .map_err(|cause| Denial::Bridge(Box::new(cause))),
        }
    }
}
