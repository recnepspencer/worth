//! Actual Native/provider progression writes custody before each fallible handoff.
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;
mod advance;
pub(super) mod close;
mod completion;
pub(super) mod dependency_currency;
mod revalidation;
mod stale_after;
use super::{
    installation::InstalledResourceBinding, occurrence::ResourceLifecycle, stop::ResourceCause,
    storage::ResourceRowLease,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
pub(super) use advance::advance;
pub(super) use revalidation::revalidate;
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::{
    application_resource::{ApplicationResourceBinding, ApplicationResourceInput},
    application_schema::ApplicationSchema,
};
use worth_runtime_bridge::facade::BridgeOwnedAsyncResourceStep;

pub(super) fn start<Schema, Binding>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    installed: &InstalledResourceBinding<Schema, Binding>,
    row: &mut ResourceRowLease,
    input: &ApplicationResourceInput<Schema, Binding>,
    recovery_authority: Option<
        &crate::domain_computation::application_aftermath::WorthQueryRecoveryInspectAuthority,
    >,
) -> Result<(), ResourceCause>
where
    Schema: ApplicationSchema,
    Binding: ApplicationResourceBinding<Schema>,
{
    let slot = installed.storage.acquire_ingress_lane();
    if let Ok(index) = slot {
        row.occurrence_mut().ingress_lane = Some(index);
    }
    super::custody::retain(runtime, execution, installed, row)?;
    slot.map_err(ResourceCause::Storage)?;
    let source = installed.storage.source(row.key());
    execution.consult().map_err(ResourceCause::Request)?;
    let reading = installed.clock.observe().map_err(ResourceCause::Clock)?;
    execution.consult().map_err(ResourceCause::Request)?;
    let clock = runtime
        .inner
        .runtime
        .bridge_ref()
        .conditional()
        .with_view(
            row.occurrence()
                .business_product
                .observation()
                .basis()
                .signal_basis(),
            |bridge| {
                runtime
                    .inner
                    .runtime
                    .product_runtime_ref()
                    .advance_owned_async_source_clock(
                        &bridge,
                        &source.declaration,
                        &row.occurrence().business_product,
                        reading.nanoseconds,
                    )
            },
        )
        .map_err(ResourceCause::Bridge)?
        .map_err(ResourceCause::Native)?;
    row.occurrence_mut().lifecycle = ResourceLifecycle::Reserved { clock: Some(clock) };
    execution.consult().map_err(ResourceCause::Request)?;
    let owner = runtime
        .inner
        .runtime
        .bridge_ref()
        .conditional()
        .with_view(
            row.occurrence()
                .business_product
                .observation()
                .basis()
                .signal_basis(),
            |bridge| {
                runtime
                    .inner
                    .runtime
                    .product_runtime_ref()
                    .admit_managed_owned_async_request(
                        &bridge,
                        &source.declaration,
                        &row.occurrence().business_product,
                        &row.occurrence().dependency_entities(),
                    )
            },
        )
        .map_err(ResourceCause::Bridge)?
        .map_err(ResourceCause::Native)?;
    let refused = owner.refusal();
    row.occurrence_mut().lifecycle = ResourceLifecycle::Live {
        owner,
        completion: None,
    };
    if let Some(cause) = refused {
        return Err(ResourceCause::Managed(cause));
    }
    if let Some(handle) = row.occurrence().recovery.as_ref() {
        super::recovery::require_unresolved(
            runtime,
            execution,
            handle,
            recovery_authority.ok_or(ResourceCause::RecoveryHandoffRequired)?,
            &row.occurrence().access,
            &row.occurrence().business_product,
        )?;
    }
    super::custody::record_request(runtime, execution, row)?;
    start_provider(execution, installed, row, input)
}

fn start_provider<Schema, Binding>(
    execution: &ExecutionRequest<'_, '_>,
    installed: &InstalledResourceBinding<Schema, Binding>,
    row: &mut ResourceRowLease,
    input: &ApplicationResourceInput<Schema, Binding>,
) -> Result<(), ResourceCause>
where
    Schema: ApplicationSchema,
    Binding: ApplicationResourceBinding<Schema>,
{
    let occurrence = row.occurrence_mut();
    let ResourceLifecycle::Live { owner, .. } = &occurrence.lifecycle else {
        return Err(ResourceCause::Unavailable);
    };
    start_provider_parts(
        execution,
        installed,
        owner,
        occurrence.ingress_lane.ok_or(ResourceCause::Unavailable)?,
        &mut occurrence.attempt,
        &mut occurrence.provider_closed,
        input,
    )
}

fn start_provider_parts<Schema, Binding>(
    execution: &ExecutionRequest<'_, '_>,
    installed: &InstalledResourceBinding<Schema, Binding>,
    owner: &worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRequestAdmission,
    index: super::storage::ResourceIngressIndex,
    retained_attempt: &mut Option<super::provider::WorthQueryResourceProviderAttempt>,
    provider_closed: &mut bool,
    input: &ApplicationResourceInput<Schema, Binding>,
) -> Result<(), ResourceCause>
where
    Schema: ApplicationSchema,
    Binding: ApplicationResourceBinding<Schema>,
{
    let attempt = super::provider::WorthQueryResourceProviderAttempt::issue(execution, owner)
        .map_err(ResourceCause::Attempt)?;
    let writer = installed
        .storage
        .ingress(index)
        .open(&attempt)
        .map_err(ResourceCause::Ingress)?;
    // Before the provider is contacted, the installed row already owns the
    // exact attempt and its cleanup path, including a refused provider start.
    *retained_attempt = Some(attempt.clone());
    *provider_closed = false;
    execution.consult().map_err(ResourceCause::Request)?;
    installed
        .provider
        .start(&attempt, input, writer)
        .map_err(ResourceCause::Provider)?;
    execution.consult().map_err(ResourceCause::Request)
}

fn resource_step<Schema: ApplicationSchema>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    row: &ResourceRowLease,
) -> Result<BridgeOwnedAsyncResourceStep, ResourceCause> {
    runtime
        .inner
        .runtime
        .bridge_ref()
        .conditional()
        .with_view(
            row.occurrence()
                .business_product
                .observation()
                .basis()
                .signal_basis(),
            |bridge| bridge.owned_async_resource_step(),
        )
        .map_err(ResourceCause::Bridge)
}
