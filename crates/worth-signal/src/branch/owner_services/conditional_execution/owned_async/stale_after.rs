use super::*;
use crate::data::temporal::ScheduledTemporalWake;

pub(crate) struct SignalOwnedAsyncTerminalRelease {
    pub(crate) terminal: InFlightResourceRequest,
    pub(crate) predecessor: Option<InFlightResourceRequest>,
    pub(crate) stale_after: Option<ScheduledTemporalWake>,
}

/// The actual source and scheduled wake are sealed together at release.
pub(super) struct SignalOwnedAsyncStaleAfter {
    pub(super) origin: SignalOwnedAsyncSourceBinding,
    pub(super) wake: ScheduledTemporalWake,
}

impl<D, I, T> SignalConditionalExecutionPort<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord,
{
    pub fn advance_released_owned_async_stale_after(
        &self,
        target: &SignalOwnedAsyncSourceBinding,
        released: &mut SignalOwnedAsyncReleasedResource,
        coordinate: u64,
        capacity: u64,
    ) -> Result<Option<SignalOwnedAsyncManagedAdmission>, SignalOwnedAsyncQueueDenial> {
        use SignalOwnedAsyncQueueDenial as Denial;
        let Some(stale_after) = released.stale_after.as_ref() else {
            return Ok(None);
        };
        self.require_owned_async_binding(target)
            .map_err(Denial::Service)?;
        self.require_compatible_owned_async_source(target, &stale_after.origin)
            .map_err(Denial::Service)?;
        let handoff = self
            .with_owned_async_cell(&target.basis, |cell, admission| {
                cell.advance_conditional_owned_async_stale_after(
                    admission,
                    &target.basis,
                    &self.definition,
                    target.node(),
                    &stale_after.wake,
                    coordinate,
                    capacity,
                )
            })
            .map_err(Denial::Service)??;
        Ok(handoff.map(|handoff| {
            released.stale_after = None;
            SignalOwnedAsyncManagedAdmission::from_stale_after(target.clone(), handoff)
        }))
    }

    pub fn dispose_released_owned_async_stale_after(
        &self,
        released: &mut SignalOwnedAsyncReleasedResource,
    ) -> Result<(), SignalConditionalServiceExecutionDenial> {
        let Some(stale_after) = released.stale_after.as_ref() else {
            return Ok(());
        };
        let binding = &stale_after.origin;
        self.require_owned_async_binding(binding)?;
        self.with_owned_async_cell(&binding.basis, |cell, admission| {
            cell.dispose_conditional_owned_async_stale_after(
                admission,
                &binding.basis,
                &self.definition,
                binding.node(),
                &stale_after.wake,
            )
        })?;
        released.stale_after = None;
        Ok(())
    }
}
