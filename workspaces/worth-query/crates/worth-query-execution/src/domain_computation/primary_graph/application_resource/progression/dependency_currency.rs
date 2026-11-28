//! Join Bridge resource currency to the retained endpoint result.
use super::*;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_runtime_bridge::facade::{
    BridgeAsyncBasisCurrencyOutcome, LoweredBridgeAsyncSourceDeclaration,
};

pub(in crate::domain_computation::primary_graph::application_resource) fn ingest<Schema, Binding>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    installed: &InstalledResourceBinding<Schema, Binding>,
    row: &mut ResourceRowLease,
) -> Result<(), ResourceCause>
where
    Schema: ApplicationSchema,
    Binding: ApplicationResourceBinding<Schema>,
{
    let occurrence = row.occurrence();
    if occurrence.result.is_none() || occurrence.relational_supersession.is_some() {
        return Ok(());
    }
    let basis = match &occurrence.lifecycle {
        ResourceLifecycle::Live { owner, .. } => owner
            .request()
            .map(|witness| witness.request().basis_binding().truth_view_basis()),
        ResourceLifecycle::Released(released) => released.truth_basis(),
        ResourceLifecycle::Reserved { .. } => None,
    };
    let Some(basis) = basis else {
        return Ok(());
    };
    let source = installed.storage.source(row.key());
    let changed = runtime
        .inner
        .runtime
        .bridge_ref()
        .ordinary()
        .observe_resource_dependency_change(execution, &source.declaration, basis)
        .map_err(ResourceCause::Completion)?;
    if let Some(currency) = changed {
        record(row.occurrence_mut(), &source.declaration, currency);
    }
    Ok(())
}

pub(super) fn record(
    occurrence: &mut super::super::occurrence::ResourceOccurrence,
    declaration: &LoweredBridgeAsyncSourceDeclaration,
    currency: BridgeAsyncBasisCurrencyOutcome,
) {
    occurrence.relational_supersession = Some(currency);
    if declaration.resource_descriptor().is_some_and(|descriptor| {
        !descriptor
            .output_continuity_decision_plan()
            .preserves_previous_output_after_supersession()
    }) {
        occurrence.result = None;
    } else if let Some(result) = &mut occurrence.result {
        result.writeback_source = None;
    }
}
