use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use worth_signal::facade::{
    ResourceLifecycleClass, ResourceNodeDeclaration, ResourceNodeId, SignalError,
};

use crate::source::{LoweredBridgeAsyncSourceDeclaration, OriginalLoweringStorage};

use super::idle_lanes::LaneIdleFacts;
use super::{new_signal_runtime, BridgeSignalRuntime};

/// The lane-level identity of atomic domain execution. A lane serves its
/// atomic requests one at a time, so they share one declared Signal node;
/// per-attempt correlation stays in the request's managed intent.
pub(crate) const ATOMIC_EXECUTION_IDENTITY: &str = "bridge-domain-execution:atomic:None";

pub(crate) fn atomic_execution_identity() -> Arc<str> {
    static IDENTITY: LazyLock<Arc<str>> = LazyLock::new(|| Arc::from(ATOMIC_EXECUTION_IDENTITY));
    Arc::clone(&IDENTITY)
}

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

    /// Whether `identity` is undeclared or its node carries no live request.
    pub(crate) fn declared_resource_is_idle(&mut self, identity: &str) -> bool {
        let Some(node) = self.declarations.get(identity).copied() else {
            return true;
        };
        self.runtime()
            .active_resource_request_for_node(node)
            .is_none()
    }

    /// What this lane state holds once its custody has ended.
    pub(crate) fn idle_facts(&self, poisoned: bool, pending_observations: bool) -> LaneIdleFacts {
        let mut facts = LaneIdleFacts {
            poisoned,
            runtime_present: self.runtime.is_some(),
            owner_services_sealed: false,
            pending_observations,
            in_flight_requests: 0,
            unsettled_request: false,
            foreign_state: false,
            retained_history: 0,
        };
        let Some(runtime) = self.runtime.as_deref() else {
            return facts;
        };
        facts.owner_services_sealed = runtime.owner_services_sealed();
        if facts.owner_services_sealed {
            return facts;
        }
        let summary = runtime.resource_runtime_summary();
        facts.in_flight_requests = summary.active_in_flight_node_count();
        // The shared node serves one request at a time, so its latest
        // lifecycle is how the lease's last request ended.
        facts.unsettled_request = self
            .declarations
            .get(ATOMIC_EXECUTION_IDENTITY)
            .is_some_and(|node| {
                !matches!(
                    runtime.resource_node_lifecycle_class(*node),
                    ResourceLifecycleClass::Unrequested | ResourceLifecycleClass::Fulfilled
                )
            });
        facts.retained_history = summary
            .in_flight_request_count()
            .saturating_add(summary.retained_lifecycle_history_count())
            .saturating_add(summary.denied_completion_count())
            .saturating_add(summary.retained_retry_lineage_count());
        facts.foreign_state = self
            .declarations
            .keys()
            .any(|identity| identity.as_str() != ATOMIC_EXECUTION_IDENTITY)
            || runtime.graph().active_node_count() != self.declarations.len()
            || !runtime.observations().is_empty();
        facts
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
