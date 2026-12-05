//! Exact definition coordinates and their readmitted authored topology.
use super::{SignalDefinitionTopology, SignalDefinitionTransitionArtifact};
use worth_foundational::facade::SignalDefinitionTransitionReference;

/// The exact transition and the immutable body its topology names, admitted
/// from one protected owner source. This record grants no branch authority.
#[derive(Clone, Debug)]
pub struct SignalReadmittedDefinition {
    transition: SignalDefinitionTransitionArtifact,
    topology_reference: SignalDefinitionTransitionReference,
    topology: SignalDefinitionTopology,
}

impl SignalReadmittedDefinition {
    pub(super) fn new(
        transition: SignalDefinitionTransitionArtifact,
        topology_reference: SignalDefinitionTransitionReference,
        topology: SignalDefinitionTopology,
    ) -> Self {
        Self {
            transition,
            topology_reference,
            topology,
        }
    }

    pub fn transition(&self) -> &SignalDefinitionTransitionArtifact {
        &self.transition
    }

    pub fn topology(&self) -> &SignalDefinitionTopology {
        &self.topology
    }

    pub fn topology_reference(&self) -> SignalDefinitionTransitionReference {
        self.topology_reference
    }
}
