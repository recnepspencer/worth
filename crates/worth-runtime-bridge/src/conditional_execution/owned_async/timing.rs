//! Progress a managed request using its native clock and original retry authority.
use super::super::{
    BridgeConditionalExecutionView, BridgeOwnedAsyncRetrySchedule, BridgeOwnedAsyncTimeoutAdmission,
};
use super::{
    BridgeOwnedAsyncManagedDenial as Denial, BridgeOwnedAsyncManagedRequestAdmission as Custodian,
};
use std::sync::Arc;
use worth_signal::facade::branch::SignalOwnedAsyncManagedReport;

pub(super) enum ManagedTiming {
    TimedOut(BridgeOwnedAsyncTimeoutAdmission),
    Retry(BridgeOwnedAsyncRetrySchedule),
}

/// Exact retry authority issued after native timeout processing. It carries
/// no Bridge assembly borrow while the external provider is closing.
pub struct BridgeOwnedAsyncRetryProgress {
    authority: Arc<()>,
    request: worth_signal::facade::ResourceRequestHandle,
    coordinate: u64,
}

impl Custodian {
    pub fn has_managed_timeout(&self) -> bool {
        matches!(self.timing.as_ref(), Some(ManagedTiming::TimedOut(_)))
    }
}

impl BridgeConditionalExecutionView<'_> {
    /// Accept timeout only for the current in-flight request. Retry and timeout
    /// evidence stays with the Bridge owner across external provider cleanup.
    pub fn advance_managed_timing(
        &self,
        owner: &mut Custodian,
        coordinate: u64,
    ) -> Result<Option<BridgeOwnedAsyncRetryProgress>, Denial> {
        owner.require_owner(self.async_observation_authority)?;
        let due = owner
            .request()
            .and_then(|request| {
                request
                    .request()
                    .in_flight_identity()
                    .in_flight()
                    .timeout_due_tick()
            })
            .is_some_and(|due| coordinate >= due.get());
        let native_timeout = match owner.native_report() {
            SignalOwnedAsyncManagedReport::Timeout(report)
                if report.timed_out_request().is_some() =>
            {
                Some(report.clone())
            }
            _ => None,
        };
        if !due && owner.timing.is_none() && native_timeout.is_none() {
            return Ok(None);
        }
        if owner.wake_cleanup_pending() {
            self.finish_managed_owned_async_wake_cleanup(owner)?;
        }
        if owner.timing.is_none() {
            let timeout = match native_timeout {
                Some(report) => BridgeOwnedAsyncTimeoutAdmission::new(
                    self.async_observation_authority,
                    owner.request_handle(),
                    report,
                ),
                None => self.advance_managed_owned_async_request_to_timeout(owner, coordinate)?,
            };
            owner.timing = Some(ManagedTiming::TimedOut(timeout));
        }
        Ok(Some(BridgeOwnedAsyncRetryProgress {
            authority: Arc::clone(self.async_observation_authority),
            request: owner.request_handle(),
            coordinate,
        }))
    }
}

impl BridgeOwnedAsyncRetryProgress {
    /// Schedule and attempt the actual retry while retaining it across a
    /// denied or not-yet-due advance. The successor flag survives a refusal
    /// that occurs after Signal has already accepted a successor.
    pub fn advance(
        self,
        owner: &mut Custodian,
    ) -> (bool, Result<crate::facade::BridgeAsyncRetryLineage, Denial>) {
        if owner.require_owner(&self.authority).is_err() || owner.request_handle() != self.request {
            return (false, Err(Denial::ForeignOwner));
        }
        let Some(timing) = owner.timing.take() else {
            return (false, Err(Denial::ProgressDenied));
        };
        let timing = match timing {
            ManagedTiming::TimedOut(timeout) => match owner.schedule_retry(&timeout) {
                Ok(schedule) => ManagedTiming::Retry(schedule),
                Err(cause) => {
                    owner.timing = Some(ManagedTiming::TimedOut(timeout));
                    return (false, Err(cause));
                }
            },
            ManagedTiming::Retry(schedule) => ManagedTiming::Retry(schedule),
        };
        let ManagedTiming::Retry(schedule) = timing else {
            unreachable!()
        };
        let (replaced, result) = owner.advance_retry(&schedule, self.coordinate);
        if !replaced {
            owner.timing = Some(ManagedTiming::Retry(schedule));
        }
        (replaced, result)
    }
}
