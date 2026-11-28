use super::super::{occurrence::ResourceLifecycle, value_capture};
use super::*;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;
use worth_signal::facade::branch::SignalOwnedAsyncManagedReport;

fn finish_previous_provider<Schema, Binding>(
    execution: &ExecutionRequest<'_, '_>,
    installed: &InstalledResourceBinding<Schema, Binding>,
    row: &mut ResourceRowLease,
) -> Result<(), ResourceCause>
where
    Schema: ApplicationSchema,
    Binding: ApplicationResourceBinding<Schema>,
{
    let ResourceLifecycle::Live { owner, .. } = &row.occurrence().lifecycle else {
        return Ok(());
    };
    if row
        .occurrence()
        .attempt
        .as_ref()
        .is_some_and(|attempt| !attempt.matches_native(owner))
    {
        // Native replacement may already have succeeded when provider cleanup
        // or the original request handoff refuses. Keep the old issued attempt
        // until that exact provider has actually completed its cleanup.
        close::close_provider(execution, installed, row)?;
        row.occurrence_mut().attempt = None;
    }
    Ok(())
}

pub(super) fn ensure_provider<Schema, Binding>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    installed: &InstalledResourceBinding<Schema, Binding>,
    row: &mut ResourceRowLease,
    effect_authority: Option<
        &crate::domain_computation::application_aftermath::WorthQueryRecoveryInspectAuthority,
    >,
) -> Result<(), ResourceCause>
where
    Schema: ApplicationSchema,
    Binding: ApplicationResourceBinding<Schema>,
{
    finish_previous_provider(execution, installed, row)?;
    let ResourceLifecycle::Live { owner, completion } = &row.occurrence().lifecycle else {
        return Ok(());
    };
    if completion.is_some() {
        return Ok(());
    }
    if row
        .occurrence()
        .attempt
        .as_ref()
        .is_some_and(|attempt| attempt.matches_native(owner))
    {
        return if row.occurrence().provider_closed {
            Err(ResourceCause::Storage(
                super::super::storage::ResourceStorageDenial::CleanupPending,
            ))
        } else {
            Ok(())
        };
    }
    if !row.occurrence().provider_closed {
        return Err(ResourceCause::Storage(
            super::super::storage::ResourceStorageDenial::CleanupPending,
        ));
    }
    if let Some(handle) = row.occurrence().recovery.as_ref() {
        super::super::recovery::require_unresolved(
            runtime,
            execution,
            handle,
            effect_authority.ok_or(ResourceCause::RecoveryHandoffRequired)?,
            &row.occurrence().access,
            &row.occurrence().business_product,
        )?;
    }
    if let Some(cause) = owner.refusal() {
        return Err(ResourceCause::Managed(cause));
    }
    if let SignalOwnedAsyncManagedReport::Revalidation(report) = owner.native_report()
        && report
            .admitted_revalidation()
            .is_some_and(|admitted| admitted.stale_after_ready_wake().is_some())
    {
        super::super::custody::record_request(runtime, execution, row)?;
    }
    let occurrence = row.occurrence_mut();
    let ResourceLifecycle::Live { owner, .. } = &occurrence.lifecycle else {
        unreachable!()
    };
    // Borrow disjoint row fields through the callback. The original input and
    // all provider custody remain in the row even if the provider unwinds.
    value_capture::with_scalar::<Binding::InputBinding, _>(
        execution,
        &occurrence.input.value,
        |input| {
            start_provider_parts(
                execution,
                installed,
                owner,
                occurrence.ingress_lane.ok_or(ResourceCause::Unavailable)?,
                &mut occurrence.attempt,
                &mut occurrence.provider_closed,
                input,
            )
        },
    )
    .map_err(ResourceCause::Value)?
}

pub(in crate::domain_computation::primary_graph::application_resource) fn advance<Schema, Binding>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    installed: &InstalledResourceBinding<Schema, Binding>,
    row: &mut ResourceRowLease,
    selected: &crate::basis::WorthQueryProductBranchLease,
    effect_authority: Option<
        &crate::domain_computation::application_aftermath::WorthQueryRecoveryInspectAuthority,
    >,
) -> Result<(), ResourceCause>
where
    Schema: ApplicationSchema,
    Binding: ApplicationResourceBinding<Schema>,
{
    if row.occurrence().ingress_frozen {
        return Err(ResourceCause::Storage(
            super::super::storage::ResourceStorageDenial::CleanupPending,
        ));
    }
    if let Some(handle) = row.occurrence().recovery.as_ref() {
        super::super::recovery::require_unresolved(
            runtime,
            execution,
            handle,
            effect_authority.ok_or(ResourceCause::RecoveryHandoffRequired)?,
            &row.occurrence().access,
            &row.occurrence().business_product,
        )?;
    }
    match &row.occurrence().lifecycle {
        ResourceLifecycle::Live {
            completion: Some(_),
            ..
        } => {
            return completion::settle_result(runtime, execution, installed, row);
        }
        ResourceLifecycle::Released(_) => {
            row.finish_ingress_lane().map_err(ResourceCause::Storage)?;
            return super::stale_after::advance(runtime, execution, installed, row, selected);
        }
        _ => {}
    }
    row.occurrence()
        .ingress_lane
        .ok_or(ResourceCause::Unavailable)?;
    let source = installed.storage.source(row.key());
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
                        selected,
                        reading.nanoseconds,
                    )
            },
        )
        .map_err(ResourceCause::Bridge)?
        .map_err(ResourceCause::Native)?;
    row.occurrence_mut().last_clock = Some(clock);
    execution.consult().map_err(ResourceCause::Request)?;
    let due = match &row.occurrence().lifecycle {
        ResourceLifecycle::Live { owner, .. } => owner
            .request()
            .and_then(|request| {
                request
                    .request()
                    .in_flight_identity()
                    .in_flight()
                    .timeout_due_tick()
            })
            .is_some_and(|due| reading.nanoseconds >= due.get()),
        _ => return Err(ResourceCause::Unavailable),
    };
    if !due && row.occurrence().timeout.is_none() && row.occurrence().retry.is_none() {
        ensure_provider(runtime, execution, installed, row, effect_authority)?;
        match completion::receive(runtime, execution, installed, row, effect_authority)? {
            completion::Received::Committed => {
                completion::settle_result(runtime, execution, installed, row)?;
            }
            completion::Received::None | completion::Received::EffectsIndeterminate => {}
        }
        return Ok(());
    }
    // An owned external effect remains with9.17.7's recovery owner. It cannot
    // be redispatched by the ordinary request-response retry family.
    let occurrence = row.occurrence_mut();
    let ResourceLifecycle::Live { owner, .. } = &mut occurrence.lifecycle else {
        return Err(ResourceCause::Unavailable);
    };
    if owner.wake_cleanup_pending() {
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
                |bridge| bridge.finish_managed_owned_async_wake_cleanup(owner),
            )
            .map_err(ResourceCause::Bridge)?
            .map_err(ResourceCause::Managed)?;
    }
    if occurrence.timeout.is_none() && occurrence.retry.is_none() {
        let timeout = runtime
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
                |bridge| {
                    bridge
                        .advance_managed_owned_async_request_to_timeout(owner, reading.nanoseconds)
                },
            )
            .map_err(ResourceCause::Bridge)?;
        if let SignalOwnedAsyncManagedReport::Timeout(report) = owner.native_report()
            && report.timed_out_request().is_some()
            && source
                .declaration
                .resource_descriptor()
                .is_some_and(|descriptor| {
                    !descriptor
                        .output_continuity_decision_plan()
                        .preserves_previous_output_after_timeout()
                })
        {
            occurrence.result = None;
        }
        occurrence.timeout = Some(timeout.map_err(ResourceCause::Managed)?);
    }
    if occurrence.recovery.is_some() {
        return Err(ResourceCause::RecoveryHandoffRequired);
    }
    close::drain_candidate(runtime, row)?;
    close::close_provider(execution, installed, row)?;
    let occurrence = row.occurrence_mut();
    let ResourceLifecycle::Live { owner, .. } = &mut occurrence.lifecycle else {
        unreachable!()
    };
    if occurrence.retry.is_none() {
        let timeout = occurrence
            .timeout
            .as_ref()
            .ok_or(ResourceCause::Unavailable)?;
        let scheduled = runtime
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
                |bridge| bridge.schedule_managed_owned_async_retry(owner, timeout),
            )
            .map_err(ResourceCause::Bridge)?
            .map_err(ResourceCause::Managed)?;
        occurrence.retry = Some(scheduled);
    }
    let before = owner.request_handle();
    let result = runtime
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
            |bridge| {
                bridge.advance_managed_owned_async_retry(
                    owner,
                    occurrence.retry.as_ref().expect("actual issued schedule"),
                    reading.nanoseconds,
                )
            },
        )
        .map_err(ResourceCause::Bridge)?;
    // A post-admission Bridge refusal can already own the successor. Keep that
    // true new occurrence, never an apparently live old provider attempt.
    if owner.request_handle() != before {
        occurrence.retry = None;
        occurrence.timeout = None;
        occurrence.attempt = None;
    }
    result.map_err(ResourceCause::Managed)?;
    ensure_provider(runtime, execution, installed, row, None)
}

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
    close::drain_candidate(runtime, row)?;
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
        occurrence.retry = None;
        occurrence.timeout = None;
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
    use super::super::WorthQueryResourceRevalidation as Outcome;
    use worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRevalidation as Native;
    let outcome = match result.map_err(ResourceCause::Revalidation)? {
        Native::Coalesced => Outcome::Coalesced,
        Native::Denied => Outcome::Denied,
        Native::Replaced(_) => Outcome::Replaced,
    };
    ensure_provider(runtime, execution, installed, row, None)?;
    Ok(outcome)
}
