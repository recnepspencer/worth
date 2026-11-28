use std::collections::HashMap;

use worth_signal::facade::{ResourceNodeDeclaration, ResourceNodeId, SignalError};

use crate::source::{LoweredBridgeAsyncSourceDeclaration, OriginalLoweringStorage};

use super::{new_signal_runtime, BridgeSignalRuntime};

#[derive(Default)]
pub(crate) struct BridgeSignalState {
    pub(crate) runtime: Option<Box<BridgeSignalRuntime>>,
    declarations: HashMap<String, ResourceNodeId>,
}

impl BridgeSignalState {
    pub(crate) fn runtime(&mut self) -> &mut BridgeSignalRuntime {
        self.runtime
            .get_or_insert_with(|| Box::new(new_signal_runtime()))
    }

    pub(crate) fn lower_local_resource(
        &mut self,
        identity: std::sync::Arc<str>,
        install: impl FnOnce(ResourceNodeId) -> ResourceNodeDeclaration,
        storage: Option<OriginalLoweringStorage>,
    ) -> Result<LoweredBridgeAsyncSourceDeclaration, SignalError> {
        let node = self.install_local_resource(&identity, install)?;
        let descriptor = self
            .runtime()
            .resource_descriptor_for_node(node)
            .expect("installed Bridge resource has a Signal descriptor")
            .clone();
        Ok(LoweredBridgeAsyncSourceDeclaration::from_installed(
            identity, descriptor, storage,
        ))
    }

    pub(crate) fn install_local_resource(
        &mut self,
        identity: &str,
        install: impl FnOnce(ResourceNodeId) -> ResourceNodeDeclaration,
    ) -> Result<ResourceNodeId, SignalError> {
        if let Some(node) = self.declarations.get(identity) {
            return Ok(*node);
        }
        let runtime = self.runtime();
        let node = ResourceNodeId::from_node(runtime.graph_mut().node().build());
        if let Err(denial) = runtime.declare_resource_node(install(node)) {
            runtime.unregister_node(node.node())?;
            return Err(denial);
        }
        self.declarations.insert(identity.to_owned(), node);
        Ok(node)
    }

    pub(crate) fn admits_local_resource(
        &self,
        declaration: &LoweredBridgeAsyncSourceDeclaration,
    ) -> bool {
        self.declarations
            .get(declaration.declaration_identity().as_str())
            == Some(&declaration.live_node())
    }

    #[cfg(test)]
    pub(crate) fn unregister_declaration(&mut self, lowering: &str) -> Result<bool, SignalError> {
        let Some(declaration) = self.declarations.get(lowering).cloned() else {
            return Ok(false);
        };
        let runtime = self.runtime();
        let node = declaration.node();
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
            worth_signal::facade::TemporalWakeOwner::ResourceNode(node),
            worth_signal::facade::runtime::TemporalWakeRetirementReason::Disposed,
        )?;
        runtime.unregister_node(node)?;
        self.declarations.remove(lowering);
        Ok(true)
    }

    #[cfg(test)]
    pub(crate) fn retained_declarations(&self) -> usize {
        self.declarations.len()
    }
}
