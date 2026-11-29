//! Explicit advancement of the retained resource generation.
use super::advance::{ensure_provider, finish_previous_provider};
use super::*;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

pub(in crate::domain_computation::primary_graph::application_resource) fn revalidate<
    Schema,
    Binding,
>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    installed: &InstalledResourceBinding<Schema, Binding>,
    row: &mut ResourceRowLease,
    selected: &crate::basis::WorthQueryProductBranchLease,
) -> Result<super::super::WorthQueryResourceRevalidation, ResourceCause>
where
    Schema: ApplicationSchema,
    Binding: ApplicationResourceBinding<Schema>,
{
    if row.occurrence().recovery.is_some() {
        return Err(ResourceCause::RecoveryHandoffRequired);
    }
    if row.occurrence().candidate.is_some() {
        let bridge = resource_step(runtime, row)?;
        close::drain_candidate(&bridge, row)?;
    }
    finish_previous_provider(execution, installed, row)?;
    let source = installed.storage.source(row.key());
    let occurrence = row.occurrence_mut();
    let ResourceLifecycle::Live { owner, .. } = &mut occurrence.lifecycle else {
        return Err(ResourceCause::Unavailable);
    };
    let before = owner.request_handle();
    let result = runtime
        .inner
        .runtime
        .bridge_ref()
        .conditional()
        .with_view(selected.observation().basis().signal_basis(), |bridge| {
            runtime
                .inner
                .runtime
                .product_runtime_ref()
                .revalidate_custodied_owned_async_request(&bridge, owner, selected)
        })
        .map_err(ResourceCause::Bridge)?;
    if owner.request_handle() != before {
        occurrence.relational_supersession = None;
        occurrence.business_product = selected.retained_clone();
        if source
            .declaration
            .resource_descriptor()
            .is_some_and(|descriptor| {
                !descriptor
                    .output_continuity_decision_plan()
                    .preserves_previous_output_after_supersession()
            })
        {
            occurrence.result = None;
        }
    }
    let outcome = result.map_err(ResourceCause::Revalidation)?;
    ensure_provider(runtime, execution, installed, row, None)?;
    Ok(outcome)
}
