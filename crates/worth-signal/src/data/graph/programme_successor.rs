//! Readmit successor topology on the same graph authority and preserve installed conditionals.
use super::{SignalGraph, SignalGraphInstallationBindings};
use crate::durability::{SignalAuthoredImage, SignalAuthoredImageDenial as Denial};
use worth_execution::{ExecutionOrderedMap, ExecutionRequest};

impl SignalGraph {
    pub(crate) fn prepare_programme_successor(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        image: &SignalAuthoredImage,
        issuance: ExecutionOrderedMap<u32, u32>,
    ) -> Result<Box<Self>, Denial> {
        let (mut successor, _) = SignalGraphInstallationBindings::capture(self)
            .readmit(execution, image)?
            .into_parts();

        for node in successor.live_node_ids() {
            let index = node.index() as usize;
            let after = &successor.arena.definitions[index];
            if self.is_alive(node) {
                let before = &self.arena.definitions[index];
                if before.conditional_definition.is_some() || after.conditional_definition.is_some()
                {
                    if before.conditional_definition != after.conditional_definition
                        || before.tombstoned != after.tombstoned
                        || before.declared_dependencies != after.declared_dependencies
                    {
                        return Err(Denial::ForeignConditionalBinding);
                    }
                    // A compatible declaration retains the exact original
                    // authority and occurrence, including its local tokens.
                    successor.arena.definitions[index] = before.clone();
                }
            } else {
                if after.conditional_definition.is_some() {
                    return Err(Denial::ConditionalDefinitionMissing);
                }
                if issuance
                    .get(&node.index())
                    .is_some_and(|issued| node.generation() <= *issued)
                {
                    return Err(Denial::ReusedNodeIncarnation(node));
                }
            }
        }

        if !successor.preserves_conditional_definitions_of(self) {
            return Err(Denial::ForeignConditionalBinding);
        }
        successor.install_recorded_node_issuance(issuance);
        Ok(successor)
    }
}
