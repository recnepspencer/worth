use std::collections::HashMap;

use worth_signal::facade::{
    AsyncNodeCapabilityDeclaration, NodeId, ResourceNodeDeclaration, ResourceNodeId, SignalError,
    TemporalWakeOwner,
};

use crate::source::{
    remap_async_node_declaration_to_live_graph, remap_resource_declaration_to_live_graph,
};

use super::{new_signal_runtime, BridgeSignalRuntime};

#[derive(Default)]
pub(crate) struct BridgeSignalState {
    pub(crate) runtime: Option<Box<BridgeSignalRuntime>>,
    declarations: HashMap<String, LiveDeclaration>,
}

#[derive(Clone)]
struct LiveDeclaration {
    node: NodeId,
    dependents: Box<[NodeId]>,
}

impl BridgeSignalState {
    pub(crate) fn runtime(&mut self) -> &mut BridgeSignalRuntime {
        self.runtime
            .get_or_insert_with(|| Box::new(new_signal_runtime()))
    }

    pub(crate) fn live_resource_node(
        &mut self,
        lowering: &str,
        declaration: &ResourceNodeDeclaration,
    ) -> Result<ResourceNodeId, SignalError> {
        if let Some(live) = self.declarations.get(lowering) {
            return Ok(ResourceNodeId::from_node(live.node));
        }
        let runtime = self.runtime();
        let live = remap_resource_declaration_to_live_graph(runtime, declaration);
        let node = live.node();
        let dependents = live
            .declared_dependent_cancellation_nodes()
            .iter()
            .map(|dependent| dependent.node())
            .collect();
        runtime.declare_resource_node(live)?;
        self.declarations.insert(
            lowering.to_owned(),
            LiveDeclaration {
                node: node.node(),
                dependents,
            },
        );
        Ok(node)
    }

    pub(crate) fn live_async_node(
        &mut self,
        lowering: &str,
        declaration: &AsyncNodeCapabilityDeclaration,
    ) -> Result<NodeId, SignalError> {
        if let Some(live) = self.declarations.get(lowering) {
            return Ok(live.node);
        }
        let runtime = self.runtime();
        let live = remap_async_node_declaration_to_live_graph(runtime, declaration);
        let node = live.node();
        let dependents = live
            .declared_dependent_cancellation_nodes()
            .into_boxed_slice();
        runtime.declare_async_node_capability(live)?;
        self.declarations
            .insert(lowering.to_owned(), LiveDeclaration { node, dependents });
        Ok(node)
    }

    pub(crate) fn unregister_declaration(&mut self, lowering: &str) -> Result<bool, SignalError> {
        let Some(declaration) = self.declarations.get(lowering).cloned() else {
            return Ok(false);
        };
        let runtime = self.runtime();
        let node = declaration.node;
        if runtime
            .async_node_gate_state_report(node)?
            .active_request_handle()
            .is_some()
        {
            return Err(SignalError::invalid_input(
                "cannot unregister a Bridge async declaration with an active request",
            ));
        }

        runtime.retire_temporal_wakes_for_owner(
            TemporalWakeOwner::ResourceNode(node),
            worth_signal::facade::runtime::TemporalWakeRetirementReason::Disposed,
        )?;
        runtime.unregister_node(node)?;
        for dependent in &declaration.dependents {
            runtime.unregister_node(*dependent)?;
        }
        self.declarations.remove(lowering);
        Ok(true)
    }

    #[cfg(test)]
    pub(crate) fn retained_declarations(&self) -> usize {
        self.declarations.len()
    }
}
