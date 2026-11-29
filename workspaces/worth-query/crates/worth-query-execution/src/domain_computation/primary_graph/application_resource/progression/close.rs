//! Queue, producer and Native release are separate real cleanup handoffs.
use super::super::{
    occurrence::ResourceCandidateQueue, storage::ResourceStorageDenial,
    WorthQueryResourceCleanupPosture,
};
use super::*;

pub(super) fn drain_candidate(
    bridge: &BridgeOwnedAsyncResourceStep,
    row: &mut ResourceRowLease,
) -> Result<(), ResourceCause> {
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
        bridge
            .release_completion_denial(owner, admission)
            .map_err(ResourceCause::Managed)?;
    }
    if matches!(candidate.queue, ResourceCandidateQueue::Admitted(_)) {
        let ResourceLifecycle::Live { owner, .. } = &occurrence.lifecycle else {
            return Err(ResourceCause::Unavailable);
        };
        let drained = bridge.dequeue(owner).map_err(ResourceCause::Managed)?;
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

pub(super) fn finish_native(
    bridge: &BridgeOwnedAsyncResourceStep,
    row: &mut ResourceRowLease,
    retain_stale_after: bool,
) -> Result<(), ResourceCause> {
    let occurrence = row.occurrence_mut();
    let ResourceLifecycle::Live { owner, completion } = &mut occurrence.lifecycle else {
        return Ok(());
    };
    if owner.wake_cleanup_pending() {
        bridge
            .finish_wake_cleanup(owner)
            .map_err(ResourceCause::Managed)?;
    }
    if let Some(completion) = completion.as_mut()
        && !completion.timeout_cleanup_complete()
    {
        bridge
            .finish_completion_cleanup(completion)
            .map_err(ResourceCause::Completion)?;
    }
    if owner.has_pending_retry() {
        bridge.abort_retry(owner).map_err(ResourceCause::Managed)?;
    }
    if completion.is_none() && occurrence.cancellation.is_none() {
        let report = bridge.cancel(owner).map_err(ResourceCause::Managed)?;
        occurrence.cancellation = report.cancelled_request().map(|cancelled| {
            super::super::closed::WorthQueryResourceCancellation {
                grace_period: cancelled
                    .grace_window()
                    .map(|window| std::time::Duration::from_nanos(window.duration().get())),
            }
        });
    }
    let prior = std::mem::replace(
        &mut occurrence.lifecycle,
        ResourceLifecycle::Reserved { clock: None },
    );
    let ResourceLifecycle::Live { owner, completion } = prior else {
        unreachable!()
    };
    match bridge.release(owner, completion, retain_stale_after) {
        Ok(released) => {
            occurrence.lifecycle = ResourceLifecycle::Released(released);
            Ok(())
        }
        Err(refused) => {
            let (owner, completion, cause) = refused.into_parts();
            occurrence.lifecycle = ResourceLifecycle::Live { owner, completion };
            Err(ResourceCause::Managed(cause))
        }
    }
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
    if matches!(row.occurrence().lifecycle, ResourceLifecycle::Live { .. }) {
        let bridge = resource_step(runtime, row)?;
        drain_candidate(&bridge, row)?;
        close_provider(execution, installed, row)?;
        finish_native(&bridge, row, false)?;
    } else {
        close_provider(execution, installed, row)?;
    }
    super::stale_after::dispose(runtime, row)?;
    row.finish_ingress_lane().map_err(ResourceCause::Storage)
}
