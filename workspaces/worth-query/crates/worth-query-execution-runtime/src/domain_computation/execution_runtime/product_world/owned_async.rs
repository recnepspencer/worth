use super::WorthQueryProductRuntime;

impl WorthQueryProductRuntime {
    pub(crate) fn admit_managed_owned_async_request(
        &self,
        bridge: &worth_runtime_bridge::facade::BridgeConditionalExecutionView<'_>,
        declaration: &worth_runtime_bridge::facade::LoweredBridgeAsyncSourceDeclaration,
        selected: &crate::basis::WorthQueryProductBranchLease,
        dependencies: &[worth_relational::facade::identity::EntityId],
    ) -> Result<
        worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRequestAdmission,
        worth_runtime_world::facade::RuntimeWorldOwnedAsyncRequestAdmissionDenial,
    > {
        self.fields()
            .owner
            .publication_port()
            .admit_managed_owned_async_request(
                bridge,
                declaration,
                selected.observation(),
                selected.bridge_source_observation(),
                dependencies,
            )
    }

    pub(crate) fn advance_owned_async_source_clock(
        &self,
        bridge: &worth_runtime_bridge::facade::BridgeConditionalExecutionView<'_>,
        declaration: &worth_runtime_bridge::facade::LoweredBridgeAsyncSourceDeclaration,
        selected: &crate::basis::WorthQueryProductBranchLease,
        coordinate: u64,
    ) -> Result<
        worth_signal::facade::TemporalClockAdvanceSummary,
        worth_runtime_world::facade::RuntimeWorldOwnedAsyncRequestAdmissionDenial,
    > {
        self.fields()
            .owner
            .publication_port()
            .advance_owned_async_source_clock(
                bridge,
                declaration,
                selected.observation(),
                selected.bridge_source_observation(),
                coordinate,
            )
    }

    pub fn admit_unqueued_owned_async_request(
        &self,
        bridge: &worth_runtime_bridge::facade::BridgeConditionalExecutionView<'_>,
        declaration: &worth_runtime_bridge::facade::LoweredBridgeAsyncSourceDeclaration,
        selected: &crate::basis::WorthQueryProductBranchLease,
    ) -> Result<
        worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRequestAdmission,
        worth_runtime_world::facade::RuntimeWorldOwnedAsyncRequestAdmissionDenial,
    > {
        self.fields()
            .owner
            .publication_port()
            .admit_unqueued_owned_async_request(
                bridge,
                declaration,
                selected.observation(),
                selected.bridge_source_observation(),
            )
    }

    pub fn admit_unqueued_owned_async_request_at_branch_head(
        &self,
        bridge: &worth_runtime_bridge::facade::BridgeConditionalExecutionView<'_>,
        declaration: &worth_runtime_bridge::facade::LoweredBridgeAsyncSourceDeclaration,
        selected: &crate::basis::WorthQueryProductBranchLease,
    ) -> Result<
        worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRequestAdmission,
        worth_runtime_world::facade::RuntimeWorldOwnedAsyncRequestAdmissionDenial,
    > {
        self.fields()
            .owner
            .publication_port()
            .admit_unqueued_owned_async_request_at_branch_head(
                bridge,
                declaration,
                selected.observation(),
                selected.bridge_source_observation(),
            )
    }

    pub fn advance_released_owned_async_stale_after(
        &self,
        bridge: &worth_runtime_bridge::facade::BridgeConditionalExecutionView<'_>,
        declaration: &worth_runtime_bridge::facade::LoweredBridgeAsyncSourceDeclaration,
        selected: &crate::basis::WorthQueryProductBranchLease,
        released: &mut worth_runtime_bridge::facade::BridgeOwnedAsyncReleasedResource,
        coordinate: u64,
    ) -> Result<
        Option<worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRequestAdmission>,
        worth_runtime_world::facade::RuntimeWorldOwnedAsyncManagedRevalidationDenial,
    > {
        self.fields()
            .owner
            .publication_port()
            .advance_released_owned_async_stale_after(
                bridge,
                declaration,
                selected.observation(),
                selected.bridge_source_observation(),
                released,
                coordinate,
            )
    }

    pub fn revalidate_custodied_owned_async_request(
        &self,
        bridge: &worth_runtime_bridge::facade::BridgeConditionalExecutionView<'_>,
        request: &mut worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRequestAdmission,
        selected: &crate::basis::WorthQueryProductBranchLease,
    ) -> Result<
        worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRevalidation,
        worth_runtime_world::facade::RuntimeWorldOwnedAsyncManagedRevalidationDenial,
    > {
        self.fields()
            .owner
            .publication_port()
            .revalidate_managed_owned_async_request(
                bridge,
                request,
                selected.observation(),
                selected.bridge_source_observation(),
            )
    }
}
