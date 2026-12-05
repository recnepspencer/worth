//! The original Signal owner prepares the new topology on one exact source point.
use super::{SignalDurableBranchDescriptor, SignalDurableConditionalDefinitionChange};
use crate::data::graph::SignalGraph;
use crate::logic::transaction::SignalRuntimeConfig;

/// The replacement graph uses the current graph's authority. This custody
/// carries no permission to publish and cannot change to a different head.
pub struct SignalPreparedProgrammeTopology {
    pub(crate) expected: crate::branch::owner_services::SignalDurableBranchHandle,
    pub(crate) graph: Box<SignalGraph>,
    pub(crate) runtime: super::SignalRuntimeAuthoredImage,
}
impl SignalPreparedProgrammeTopology {
    pub fn readmit_projection(
        &self,
        definition: &super::SignalDefinitionTransitionArtifact,
        contracts: &[crate::data::conditional_execution::InstalledSignalConditionalContract],
        installation: &mut dyn super::SignalAuthoredOwnerInstallation,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), crate::branch::owner_services::SignalDurableSourceDenial> {
        use crate::branch::owner_services::SignalDurableSourceDenial as Denial;
        if self.source().definition() != definition.reference()
            || self.source().branch() != definition.branch()
        {
            return Err(Denial::DescriptorMismatch);
        }
        super::readmit_retained_programme_projection(
            &self.graph,
            definition,
            contracts,
            installation,
            execution,
        )
    }

    pub fn admits_basis(&self, basis: &crate::branch::AdmittedSignalBranchBasis) -> bool {
        self.expected.basis().admission_identity() == basis.admission_identity()
    }

    pub fn source(&self) -> &SignalDurableBranchDescriptor {
        self.expected.descriptor()
    }
}
pub(crate) struct SignalProgrammeInstallation<T: Copy + Ord> {
    pub(crate) source: SignalDurableBranchDescriptor,
    pub(crate) graph: Box<SignalGraph>,
    pub(crate) config: SignalRuntimeConfig<T>,
}
pub(crate) enum SignalDurableAuthoredChange<T: Copy + Ord> {
    Conditional(Box<SignalDurableConditionalDefinitionChange>),
    Programme(Box<SignalProgrammeInstallation<T>>),
}
