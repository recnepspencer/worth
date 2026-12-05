//! The successor's construction order does not identify a persisted definition.
use super::{BridgeAuthoredProgrammeHandoffDenial as Denial, BridgeConditionalRuntimeBuilder};
use crate::conditional_execution::{
    authored_declaration::DeclarationKey, BridgeAuthoredReadmissionDenial,
    BridgeReadmittedAuthoredAssembly,
};
use std::collections::BTreeMap;
use worth_foundational::facade::DurableSignalBranchIdentity;
use worth_signal::facade::NodeId;

impl BridgeReadmittedAuthoredAssembly {
    pub(super) fn successor_slot_order(
        &self,
        builder: &BridgeConditionalRuntimeBuilder,
        branch: DurableSignalBranchIdentity,
    ) -> Result<BTreeMap<NodeId, NodeId>, Denial> {
        let projection = self
            .branches
            .projection(branch)
            .map_err(|_| Denial::BranchUnavailable)?;
        let serving = projection
            .serving(branch)
            .map_err(|_| Denial::BranchUnavailable)?;
        let installed = serving
            .declarations
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fresh = builder
            .runtime
            .conditional_lowerings
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut order = BTreeMap::new();
        for declaration in fresh.values() {
            let key = DeclarationKey::of(declaration);
            if let Some(old) = installed.get(&key) {
                let local = declaration.signal_node();
                let original = old.signal_node();
                if local != original && order.insert(local, original).is_some() {
                    return Err(Denial::Readmission(Box::new(
                        BridgeAuthoredReadmissionDenial::ConditionalDefinitionMismatch,
                    )));
                }
            }
        }
        Ok(order)
    }
}
