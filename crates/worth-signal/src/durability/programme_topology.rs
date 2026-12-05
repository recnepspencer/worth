//! The original Signal owner prepares the new topology on one exact source point.
use super::{SignalDurableBranchDescriptor, SignalDurableConditionalDefinitionChange};
use crate::data::graph::SignalGraph;
use crate::logic::transaction::SignalRuntimeConfig;

/// The replacement graph uses the current graph's authority. This custody
/// carries no permission to publish and cannot change to a different head.
pub struct SignalPreparedProgrammeTopology<T: Copy + Ord> {
    pub(crate) source: SignalDurableBranchDescriptor,
    pub(crate) graph: Box<SignalGraph>,
    pub(crate) config: SignalRuntimeConfig<T>,
}
impl<T: Copy + Ord> SignalPreparedProgrammeTopology<T> {
    pub fn readmit_projection(
        &self,
        definition: &super::SignalDefinitionTransitionArtifact,
        contracts: &[crate::data::conditional_execution::InstalledSignalConditionalContract],
        installation: &mut dyn super::SignalAuthoredOwnerInstallation,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), crate::branch::owner_services::SignalDurableSourceDenial> {
        use crate::branch::owner_services::SignalDurableSourceDenial as Denial;
        if self.source.definition() != definition.reference()
            || self.source.branch() != definition.branch()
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

    pub fn source(&self) -> &SignalDurableBranchDescriptor {
        &self.source
    }
}
pub(crate) enum SignalDurableAuthoredChange<T: Copy + Ord> {
    Conditional(Box<SignalDurableConditionalDefinitionChange>),
    Programme(Box<SignalPreparedProgrammeTopology<T>>),
}
