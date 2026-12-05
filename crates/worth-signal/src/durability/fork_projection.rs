//! Retain the authored projection section apart from graph and runtime bodies.
use super::{
    frame, SignalBridgeAuthoredSection, SignalDefinitionTransitionArtifact,
    SignalDurableFrameDenial,
};
use worth_execution::{ExecutionImmutableBytes, ExecutionRequest};
use worth_foundational::facade::DurableSignalConditionalDefinitionOccurrence;

#[derive(Clone, Debug)]
pub(crate) struct SignalForkProjection {
    bridge: SignalBridgeAuthoredSection,
    occurrences: ExecutionImmutableBytes,
}

impl SignalForkProjection {
    pub(crate) fn capture(
        artifact: &SignalDefinitionTransitionArtifact,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, SignalDurableFrameDenial> {
        Ok(Self {
            bridge: SignalBridgeAuthoredSection::from_bridge_bytes(frame::copy_bytes(
                execution,
                artifact.bridge_bytes(),
            )?)?,
            occurrences: frame::copy_bytes(execution, artifact.conditional_bytes())?,
        })
    }

    pub(crate) fn bridge(&self) -> &SignalBridgeAuthoredSection {
        &self.bridge
    }

    pub(crate) fn occurrences(
        &self,
    ) -> impl ExactSizeIterator<Item = DurableSignalConditionalDefinitionOccurrence> + '_ {
        conditional_occurrences(self.occurrences.bytes())
    }
}

pub(super) fn conditional_occurrences(
    bytes: &[u8],
) -> impl ExactSizeIterator<Item = DurableSignalConditionalDefinitionOccurrence> + '_ {
    bytes.as_chunks::<80>().0.iter().map(|bytes| {
        let mut input = frame::Reader { bytes, position: 0 };
        input
            .conditional_definition()
            .expect("validated immutable conditional occurrence")
    })
}
