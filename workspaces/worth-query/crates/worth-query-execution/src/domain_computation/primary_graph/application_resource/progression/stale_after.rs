//! A released result keeps its exact Signal wake and borrows ingress only at refresh.
use super::super::occurrence::ResourceLifecycle;
use super::*;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::{
    ProductBranchLeaseInternalPort as _, ProductRuntimeBranchLifecycleInternalPort as _,
};

pub(super) fn advance<Schema, Binding>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    installed: &InstalledResourceBinding<Schema, Binding>,
    row: &mut ResourceRowLease,
    selected: &crate::basis::WorthQueryProductBranchLease,
) -> Result<(), ResourceCause>
where
    Schema: ApplicationSchema,
    Binding: ApplicationResourceBinding<Schema>,
{
    let ResourceLifecycle::Released(released) = &row.occurrence().lifecycle else {
        return Ok(());
    };
    let Some(due) = released.stale_after_due_tick() else {
        return Ok(());
    };
    let coordinate = installed
        .clock
        .observe()
        .map_err(ResourceCause::Clock)?
        .nanoseconds;
    execution.consult().map_err(ResourceCause::Request)?;
    if coordinate < due.get() {
        return Ok(());
    }

    let source = installed.storage.source(row.key());
    let ingress = installed
        .storage
        .acquire_ingress_lane()
        .map_err(ResourceCause::Storage)?;
    let occurrence = row.occurrence_mut();
    occurrence.ingress_lane = Some(ingress);
    let ResourceLifecycle::Released(released) = &mut occurrence.lifecycle else {
        unreachable!("refresh starts from the released result");
    };
    let next = runtime
        .inner
        .runtime
        .bridge_ref()
        .conditional()
        .with_view(selected.observation().basis().signal_basis(), |bridge| {
            runtime
                .inner
                .runtime
                .product_runtime_ref()
                .advance_released_owned_async_stale_after(
                    &bridge,
                    &source.declaration,
                    selected,
                    released,
                    coordinate,
                )
        })
        .map_err(ResourceCause::Bridge)
        .and_then(|result| result.map_err(ResourceCause::Revalidation));

    let owner = match next {
        Ok(Some(owner)) => owner,
        outcome => {
            row.finish_ingress_lane().map_err(ResourceCause::Storage)?;
            return outcome.map(drop);
        }
    };
    occurrence.lifecycle = ResourceLifecycle::Live {
        owner,
        completion: None,
    };
    occurrence.business_product = selected.retained_clone();
    occurrence.relational_supersession = None;
    occurrence.attempt = None;
    occurrence.retry = None;
    occurrence.timeout = None;
    occurrence.cancellation = None;
    if source
        .declaration
        .resource_descriptor()
        .is_some_and(|descriptor| {
            !descriptor
                .output_continuity_decision_plan()
                .preserves_previous_output_while_pending()
        })
    {
        occurrence.result = None;
    }
    super::advance::ensure_provider(runtime, execution, installed, row, None)
}

pub(super) fn dispose<Schema: ApplicationSchema>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    row: &mut ResourceRowLease,
) -> Result<(), ResourceCause> {
    let occurrence = row.occurrence_mut();
    let ResourceLifecycle::Released(released) = &mut occurrence.lifecycle else {
        return Ok(());
    };
    if released.stale_after_due_tick().is_none() {
        return Ok(());
    }
    runtime
        .inner
        .runtime
        .bridge_ref()
        .conditional()
        .with_view(
            occurrence
                .business_product
                .observation()
                .basis()
                .signal_basis(),
            |bridge| bridge.dispose_released_owned_async_stale_after(released),
        )
        .map_err(ResourceCause::Bridge)?
        .map_err(ResourceCause::Managed)
}
