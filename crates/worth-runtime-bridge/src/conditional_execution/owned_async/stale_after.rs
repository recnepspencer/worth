use super::super::BridgeConditionalExecutionView;
use super::{
    BridgeOwnedAsyncManagedDenial as Denial, BridgeOwnedAsyncManagedRequestAdmission as Custodian,
    BridgeOwnedAsyncReleasedResource as Released,
};
use crate::facade::{BridgeAsyncRequestTruthViewBasis, LoweredBridgeAsyncSourceDeclaration};
use std::sync::Arc;

impl BridgeConditionalExecutionView<'_> {
    pub fn advance_released_owned_async_stale_after(
        &self,
        declaration: &LoweredBridgeAsyncSourceDeclaration,
        signal_basis: &worth_signal::facade::branch::AdmittedSignalBranchBasis,
        truth_basis: BridgeAsyncRequestTruthViewBasis,
        released: &mut Released,
        coordinate: u64,
    ) -> Result<Option<Custodian>, Denial> {
        let Some((authority, _)) = &released.stale_after_origin else {
            return Ok(None);
        };
        if !Arc::ptr_eq(authority, self.async_observation_authority) {
            return Err(Denial::ForeignOwner);
        }
        self.require_process_local_owned_async_declaration(declaration)
            .map_err(Denial::Request)?;
        let capacity = self
            .owned_async_queue_capacity(declaration)
            .ok_or(Denial::QueueUnavailable)?;
        let truth_basis = truth_basis.with_dependency_entities(
            released
                .truth_basis()
                .and_then(BridgeAsyncRequestTruthViewBasis::dependency_entities)
                .into_iter()
                .flatten()
                .copied(),
        );
        let bound = self
            .bind_owned_async_basis(declaration, signal_basis, truth_basis)
            .map_err(Denial::Request)?;
        let result = bound
            .port
            .advance_released_owned_async_stale_after(
                &bound.source,
                &mut released.native,
                coordinate,
                capacity.get(),
            )
            .map_err(Denial::Signal)?;
        Ok(result.map(|native| {
            released.stale_after_origin = None;
            self.assemble_managed_owned_async_request(bound, native)
        }))
    }

    pub fn dispose_released_owned_async_stale_after(
        &self,
        released: &mut Released,
    ) -> Result<(), Denial> {
        let Some((authority, port)) = &released.stale_after_origin else {
            return Ok(());
        };
        if !Arc::ptr_eq(authority, self.async_observation_authority) {
            return Err(Denial::ForeignOwner);
        }
        port.dispose_released_owned_async_stale_after(&mut released.native)
            .map_err(Denial::Service)?;
        released.stale_after_origin = None;
        Ok(())
    }
}

impl crate::facade::RuntimeBridge {
    /// Ingest the native touches owed to a completed resource's dependency policy.
    pub fn observe_resource_dependency_change(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        declaration: &LoweredBridgeAsyncSourceDeclaration,
        basis: &BridgeAsyncRequestTruthViewBasis,
    ) -> Result<
        Option<crate::facade::BridgeAsyncBasisCurrencyOutcome>,
        crate::facade::BridgeAsyncCompletionRejection,
    > {
        use crate::facade::BridgeAsyncBasisCurrencyOutcome::Current;
        if !declaration
            .descriptor()
            .revalidation_decision_plan()
            .permits_dependency_change_revalidation()
        {
            return Ok(None);
        }
        let currency = self.observe_async_basis_currency(execution, basis)?;
        Ok((currency != Current).then_some(currency))
    }
}
