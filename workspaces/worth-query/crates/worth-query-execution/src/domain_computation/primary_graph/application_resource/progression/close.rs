//! Queue, producer and Native release are separate real cleanup handoffs.
use super::super::{
    occurrence::ResourceCandidateQueue, storage::ResourceStorageDenial,
    WorthQueryResourceCleanupPosture,
};
use super::*;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

pub(in crate::domain_computation::primary_graph::application_resource) fn drain_candidate<Schema>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    row: &mut ResourceRowLease,
) -> Result<(), ResourceCause>
where
    Schema: ApplicationSchema,
{
    let occurrence = row.occurrence_mut();
    let Some(candidate) = occurrence.candidate.as_mut() else {
        return Ok(());
    };
    if let Some(admission) = candidate.admission.as_ref()
        && admission.report().denied_completion().is_some()
    {
        let ResourceLifecycle::Live { owner, .. } = &occurrence.lifecycle else {
            return Err(ResourceCause::Unavailable);
        };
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
                |bridge| bridge.release_process_local_completion_denial(owner, admission),
            )
            .map_err(ResourceCause::Bridge)?
            .map_err(ResourceCause::Managed)?;
    }
    if matches!(candidate.queue, ResourceCandidateQueue::Admitted(_)) {
        let ResourceLifecycle::Live { owner, .. } = &occurrence.lifecycle else {
            return Err(ResourceCause::Unavailable);
        };
        let drained = runtime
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
                |bridge| bridge.dequeue_managed_owned_async_queue(owner, 1),
            )
            .map_err(ResourceCause::Bridge)?
            .map_err(ResourceCause::Managed)?;
        candidate.queue = ResourceCandidateQueue::Drained(drained);
    }
    // Drop releases only the buffered frame/scalar. Every successful Native
    // enqueue has already reached its one actual dequeue above.
    occurrence.candidate = None;
    Ok(())
}

pub(in crate::domain_computation::primary_graph::application_resource) fn close_provider<
    Schema,
    Binding,
>(
    execution: &ExecutionRequest<'_, '_>,
    installed: &InstalledResourceBinding<Schema, Binding>,
    row: &mut ResourceRowLease,
) -> Result<(), ResourceCause>
where
    Schema: ApplicationSchema,
    Binding: ApplicationResourceBinding<Schema>,
{
    let occurrence = row.occurrence_mut();
    if occurrence.provider_closed {
        return Ok(());
    }
    let index = occurrence.ingress_lane.ok_or(ResourceCause::Unavailable)?;
    let attempt = occurrence
        .attempt
        .as_ref()
        .ok_or(ResourceCause::Unavailable)?;
    installed
        .storage
        .ingress(index)
        .close(attempt)
        .map_err(ResourceCause::Ingress)?;
    execution.consult().map_err(ResourceCause::Request)?;
    let closed = installed.provider.close(attempt);
    // Store the real callback outcome before an original control refusal.
    occurrence.provider_closed = closed == WorthQueryResourceCleanupPosture::Closed;
    execution.consult().map_err(ResourceCause::Request)?;
    if !occurrence.provider_closed {
        return Err(ResourceCause::Storage(
            ResourceStorageDenial::CleanupPending,
        ));
    }
    Ok(())
}

pub(in crate::domain_computation::primary_graph::application_resource) fn finish_native<Schema>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    row: &mut ResourceRowLease,
    retain_stale_after: bool,
) -> Result<(), ResourceCause>
where
    Schema: ApplicationSchema,
{
    let occurrence = row.occurrence_mut();
    let ResourceLifecycle::Live { owner, completion } = &mut occurrence.lifecycle else {
        return Ok(());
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
    if let Some(completion) = completion.as_mut()
        && !completion.timeout_cleanup_complete()
    {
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
                |bridge| bridge.finish_owned_async_completion_timeout_cleanup(completion),
            )
            .map_err(ResourceCause::Bridge)?
            .map_err(ResourceCause::Completion)?;
    }
    if owner.has_pending_retry() {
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
                |bridge| bridge.abort_process_local_owned_async_retry(owner),
            )
            .map_err(ResourceCause::Bridge)?
            .map_err(ResourceCause::Managed)?;
    }
    occurrence.retry = None;
    if completion.is_none() && occurrence.cancellation.is_none() {
        let report = runtime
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
                |bridge| bridge.cancel_managed_owned_async_request(owner),
            )
            .map_err(ResourceCause::Bridge)?
            .map_err(ResourceCause::Managed)?;
        occurrence.cancellation = report.cancelled_request().map(|cancelled| {
            super::super::closed::WorthQueryResourceCancellation {
                grace_period: cancelled
                    .grace_window()
                    .map(|window| std::time::Duration::from_nanos(window.duration().get())),
            }
        });
    }
    // Resolve the actual receiver before taking the original Native owner.
    // A refused branch lookup leaves the row's live custody untouched.
    let basis = occurrence
        .business_product
        .observation()
        .basis()
        .signal_basis();
    let lifecycle = &mut occurrence.lifecycle;
    runtime
        .inner
        .runtime
        .bridge_ref()
        .conditional()
        .with_view(basis, |bridge| {
            let prior = std::mem::replace(lifecycle, ResourceLifecycle::Reserved { clock: None });
            let ResourceLifecycle::Live { owner, completion } = prior else {
                unreachable!()
            };
            let release = match completion {
                Some(completion) if retain_stale_after => {
                    bridge.release_process_local_managed_request_with_stale_after(owner, completion)
                }
                completion => bridge.release_process_local_managed_request(owner, completion),
            };
            match release {
                Ok(released) => {
                    *lifecycle = ResourceLifecycle::Released(released);
                    Ok(())
                }
                Err(refused) => {
                    let (owner, completion, cause) = refused.into_parts();
                    *lifecycle = ResourceLifecycle::Live { owner, completion };
                    Err(ResourceCause::Managed(cause))
                }
            }
        })
        .map_err(ResourceCause::Bridge)??;
    occurrence.timeout = None;
    Ok(())
}

pub(in crate::domain_computation::primary_graph::application_resource) fn close<Schema, Binding>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    installed: &InstalledResourceBinding<Schema, Binding>,
    row: &mut ResourceRowLease,
    recovery_handoff: bool,
) -> Result<(), ResourceCause>
where
    Schema: ApplicationSchema,
    Binding: ApplicationResourceBinding<Schema>,
{
    if row.occurrence().recovery.is_some() && !recovery_handoff {
        return Err(ResourceCause::RecoveryHandoffRequired);
    }
    drain_candidate(runtime, row)?;
    close_provider(execution, installed, row)?;
    finish_native(runtime, row, false)?;
    super::stale_after::dispose(runtime, row)?;
    row.finish_ingress_lane().map_err(ResourceCause::Storage)
}
