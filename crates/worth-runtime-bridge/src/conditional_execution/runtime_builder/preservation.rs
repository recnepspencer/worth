//! A complete successor has to accept the durable runtime-authored definitions.
use super::BridgeFreshAuthoredBindings;
use crate::conditional_execution::{
    BridgeAuthoredBranchDenial, BridgeAuthoredReadmissionDenial, BridgeReadmittedAuthoredAssembly,
};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::DurableSignalNodeIdentity;
use worth_signal::facade::durability::{SignalDurableSourceDenial, SignalOwnerReadmissionDenial};

#[derive(Debug)]
pub enum BridgeAuthoredPreservationDenial {
    Branch(BridgeAuthoredBranchDenial),
    SignalSource(Box<SignalDurableSourceDenial>),
    SignalDefinition(Box<SignalOwnerReadmissionDenial>),
    Definition {
        node: DurableSignalNodeIdentity,
        cause: Box<BridgeAuthoredReadmissionDenial>,
    },
}

impl BridgeReadmittedAuthoredAssembly {
    /// Validate before reserving the transition intent, while this Home serves
    /// no concurrent writer. Durable lineage determines which definitions were
    /// authored at runtime, even when their provider bytes match the default.
    pub fn validate_runtime_authored_preservation(
        &self,
        successor: &BridgeFreshAuthoredBindings,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<(), BridgeAuthoredPreservationDenial> {
        use BridgeAuthoredPreservationDenial as Denial;
        let signal = self.signal_owner();
        let source = signal.source_port();
        let branches = source
            .branches()
            .map_err(|cause| Denial::SignalSource(Box::new(cause)))?;
        for (branch, _) in branches {
            let descriptor = source
                .observe(branch)
                .map_err(|cause| Denial::SignalSource(Box::new(cause)))?;
            let authored = signal
                .runtime_authored_conditional_definitions(&descriptor, execution)
                .map_err(|cause| Denial::SignalDefinition(Box::new(cause)))?;
            let projection = self.branches.projection(branch).map_err(Denial::Branch)?;
            let serving = projection.serving(branch).map_err(Denial::Branch)?;
            let lowerings = serving
                .lowerings
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for node in authored.elements() {
                let denial = |cause| Denial::Definition {
                    node: *node,
                    cause: Box::new(cause),
                };
                let predecessor = lowerings
                    .values()
                    .find(|lowering| {
                        let signal = lowering.signal_node();
                        signal.index() == node.index() && signal.generation() == node.generation()
                    })
                    .ok_or_else(|| {
                        denial(BridgeAuthoredReadmissionDenial::ConditionalDefinitionMismatch)
                    })?;
                successor
                    .preserve_runtime_authored_definition(predecessor, execution)
                    .map_err(denial)?;
            }
        }
        Ok(())
    }
}
