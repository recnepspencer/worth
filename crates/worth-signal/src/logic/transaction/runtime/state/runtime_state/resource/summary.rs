use crate::data::resource::{
    DeniedResourcePolicyRestoreCompatibility, LoweredResourceDescriptor,
    ResourceBranchRestoreReport, ResourceLifecycleClass, ResourceNodeDeclaration, ResourceNodeId,
    ResourcePolicyCompatibilityReport, ResourcePolicyRestoreCompatibilityProof,
    ResourceRequestHandle, ResourceRuntimeSummary, ResourceRuntimeSummaryReadReport,
};

use super::super::SignalRuntime;

impl<D, I, E, Ctx, T> SignalRuntime<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord,
{
    pub fn resource_runtime_summary(&self) -> ResourceRuntimeSummary {
        self.assert_construction_state_access();
        self.resource.summary()
    }

    pub fn resource_runtime_summary_read_report(&mut self) -> ResourceRuntimeSummaryReadReport {
        self.assert_construction_state_access();
        let capture_telemetry = self.graph.captures_observation_surface(
            crate::logic::transaction::SignalObservationSurface::OptionalTelemetry,
        );
        self.resource
            .summary_read_report_optional(capture_telemetry.then_some(&mut self.telemetry.resource))
    }

    /// The lifecycle class of the latest request on a resource node;
    /// `Unrequested` before its first request.
    pub fn resource_node_lifecycle_class(&self, node: ResourceNodeId) -> ResourceLifecycleClass {
        self.assert_construction_state_access();
        self.resource
            .lifecycle_summary_for_node(node)
            .map_or(ResourceLifecycleClass::Unrequested, |summary| {
                summary.lifecycle()
            })
    }

    /// The request live on a resource node, if any.
    pub fn active_resource_request_for_node(
        &self,
        node: ResourceNodeId,
    ) -> Option<ResourceRequestHandle> {
        self.assert_construction_state_access();
        self.resource.active_request_handle_for_node(node)
    }

    pub fn resource_descriptor_for_node(
        &self,
        node: ResourceNodeId,
    ) -> Option<&LoweredResourceDescriptor> {
        self.assert_construction_state_access();
        self.resource.descriptor_for_node(node)
    }

    pub fn classify_resource_policy_compatibility(
        &mut self,
        declaration: &ResourceNodeDeclaration,
    ) -> Result<ResourcePolicyCompatibilityReport, crate::data::error::SignalError> {
        self.assert_construction_state_access();
        let capture_telemetry = self.graph.captures_observation_surface(
            crate::logic::transaction::SignalObservationSurface::OptionalTelemetry,
        );
        self.resource.classify_policy_compatibility_optional(
            declaration,
            capture_telemetry.then_some(&mut self.telemetry.resource),
        )
    }

    pub fn admit_resource_policy_restore_compatibility(
        &mut self,
        declaration: &ResourceNodeDeclaration,
    ) -> Result<
        Result<ResourcePolicyRestoreCompatibilityProof, DeniedResourcePolicyRestoreCompatibility>,
        crate::data::error::SignalError,
    > {
        self.assert_construction_state_access();
        let capture_telemetry = self.graph.captures_observation_surface(
            crate::logic::transaction::SignalObservationSurface::OptionalTelemetry,
        );
        self.resource.admit_policy_restore_compatibility_optional(
            declaration,
            capture_telemetry.then_some(&mut self.telemetry.resource),
        )
    }

    pub fn latest_resource_branch_restore_report(&self) -> Option<ResourceBranchRestoreReport> {
        self.assert_construction_state_access();
        self.resource.latest_branch_restore_report()
    }
}
