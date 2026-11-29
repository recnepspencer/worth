use super::super::{occurrence::ResourceLifecycle, value_capture};
use super::*;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;
use worth_signal::facade::branch::SignalOwnedAsyncManagedReport;

pub(super) fn finish_previous_provider<Schema, Binding>(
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
    if row.occurrence().relational_supersession.is_some()
        && matches!(
            row.occurrence().lifecycle,
            ResourceLifecycle::Live {
                completion: None,
                ..
            }
        )
    {
        let bridge = resource_step(runtime, row)?;
        return completion::settle_result(&bridge, execution, installed, row);
    }
    match &row.occurrence().lifecycle {
        ResourceLifecycle::Live {
            completion: Some(_),
            ..
        } => {
            let bridge = resource_step(runtime, row)?;
            return completion::settle_result(&bridge, execution, installed, row);
        }
        ResourceLifecycle::Released(_) => {
            super::dependency_currency::ingest(runtime, execution, installed, row)?;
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
    let occurrence = row.occurrence_mut();
    let (bridge, retry_progress) = runtime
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
                    .map_err(ResourceCause::Native)?;
                execution.consult().map_err(ResourceCause::Request)?;
                let ResourceLifecycle::Live { owner, .. } = &mut occurrence.lifecycle else {
                    return Err(ResourceCause::Unavailable);
                };
                let timing = bridge.advance_managed_timing(owner, reading.nanoseconds);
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
                Ok((
                    bridge.owned_async_resource_step(),
                    timing.map_err(ResourceCause::Managed)?,
                ))
            },
        )
        .map_err(ResourceCause::Bridge)??;
    let Some(retry_progress) = retry_progress else {
        ensure_provider(runtime, execution, installed, row, effect_authority)?;
        match completion::receive(
            &bridge,
            runtime,
            execution,
            installed,
            row,
            effect_authority,
        )? {
            completion::Received::Committed => {
                completion::settle_result(&bridge, execution, installed, row)?;
            }
            completion::Received::None | completion::Received::EffectsIndeterminate => {}
        }
        return Ok(());
    };
    // The owned external effect stays with its recovery owner.
    let occurrence = row.occurrence_mut();
    if occurrence.recovery.is_some() {
        return Err(ResourceCause::RecoveryHandoffRequired);
    }
    close::drain_candidate(&bridge, row)?;
    close::close_provider(execution, installed, row)?;
    let occurrence = row.occurrence_mut();
    let ResourceLifecycle::Live { owner, .. } = &mut occurrence.lifecycle else {
        unreachable!()
    };
    let (replaced, result) = retry_progress.advance(owner);
    // A post-admission Bridge refusal can already own the successor. Keep that
    // true new occurrence, never an apparently live old provider attempt.
    if replaced {
        occurrence.relational_supersession = None;
        occurrence.business_product = selected.retained_clone();
        occurrence.attempt = None;
    }
    result.map_err(ResourceCause::Managed)?;
    ensure_provider(runtime, execution, installed, row, None)
}
