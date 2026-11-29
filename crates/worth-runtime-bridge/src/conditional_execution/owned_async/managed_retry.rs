use super::super::{
    BridgeConditionalExecutionView, BridgeOwnedAsyncRetrySchedule, BridgeOwnedAsyncTimeoutAdmission,
};
use super::{
    BridgeOwnedAsyncManagedDenial as Denial, BridgeOwnedAsyncManagedRequestAdmission as Custodian,
};
use worth_signal::facade::branch::{
    SignalOwnedAsyncManagedProgress, SignalOwnedAsyncManagedReport,
};

impl BridgeConditionalExecutionView<'_> {
    pub fn advance_managed_owned_async_request_to_timeout(
        &self,
        owner: &mut Custodian,
        coordinate: u64,
    ) -> Result<BridgeOwnedAsyncTimeoutAdmission, Denial> {
        owner.require_owner(self.async_observation_authority)?;
        let port = owner.port.clone();
        port.advance_managed_owned_async_request_to_timeout(&mut owner.native, coordinate)
            .map_err(Denial::Signal)?;
        owner.retain_native_progress(port, None)?;
        let SignalOwnedAsyncManagedReport::Timeout(report) = owner.native.report() else {
            return Err(Denial::ProgressDenied);
        };
        if report.timed_out_request().is_none() {
            return Err(Denial::ProgressDenied);
        }
        Ok(BridgeOwnedAsyncTimeoutAdmission::new(
            self.async_observation_authority,
            owner.request_handle(),
            report.clone(),
        ))
    }

    pub fn schedule_managed_owned_async_retry(
        &self,
        owner: &mut Custodian,
        timeout: &BridgeOwnedAsyncTimeoutAdmission,
    ) -> Result<BridgeOwnedAsyncRetrySchedule, Denial> {
        owner.require_owner(self.async_observation_authority)?;
        owner.schedule_retry(timeout)
    }

    pub fn advance_managed_owned_async_retry(
        &self,
        owner: &mut Custodian,
        schedule: &BridgeOwnedAsyncRetrySchedule,
        coordinate: u64,
    ) -> Result<crate::facade::BridgeAsyncRetryLineage, Denial> {
        owner.require_owner(self.async_observation_authority)?;
        owner.advance_retry(schedule, coordinate).1
    }
}

impl Custodian {
    pub(super) fn schedule_retry(
        &mut self,
        timeout: &BridgeOwnedAsyncTimeoutAdmission,
    ) -> Result<BridgeOwnedAsyncRetrySchedule, Denial> {
        if !timeout.matches(&self.authority, self.request_handle()) {
            return Err(Denial::ForeignOwner);
        }
        let port = self.port.clone();
        let native = port
            .schedule_managed_owned_async_retry(&mut self.native)
            .map_err(Denial::Signal)?;
        self.retain_native_progress(port, None)?;
        if native.report().scheduled_retry().is_none() {
            return Err(Denial::ProgressDenied);
        }
        Ok(BridgeOwnedAsyncRetrySchedule::new(
            &self.authority,
            self.request_handle(),
            timeout.report().clone(),
            native,
        ))
    }

    pub(super) fn advance_retry(
        &mut self,
        schedule: &BridgeOwnedAsyncRetrySchedule,
        coordinate: u64,
    ) -> (bool, Result<crate::facade::BridgeAsyncRetryLineage, Denial>) {
        if !schedule.matches(&self.authority, self.request_handle()) {
            return (false, Err(Denial::ForeignOwner));
        }
        let prior = self
            .request
            .as_ref()
            .map(|request| request.request().clone());
        let port = self.port.clone();
        let source = self.native.source_binding().clone();
        let progress = match port.advance_managed_owned_async_retry(
            &source,
            &mut self.native,
            schedule.signal(),
            coordinate,
        ) {
            Ok(progress) => progress,
            Err(cause) => return (false, Err(Denial::Signal(cause))),
        };
        let replaced = progress == SignalOwnedAsyncManagedProgress::Replaced;
        let result = self
            .retain_native_progress(port, None)
            .and_then(|()| self.retry_lineage(prior, schedule, replaced));
        (replaced, result)
    }

    fn retry_lineage(
        &mut self,
        prior: Option<crate::facade::AdmittedBridgeAsyncRequestIdentity>,
        schedule: &BridgeOwnedAsyncRetrySchedule,
        replaced: bool,
    ) -> Result<crate::facade::BridgeAsyncRetryLineage, Denial> {
        if !replaced {
            return Err(Denial::ProgressDenied);
        }
        let prior = prior.ok_or(Denial::RequestUnavailable)?;
        let current = self.request.as_ref().ok_or(Denial::RequestUnavailable)?;
        let SignalOwnedAsyncManagedReport::Retry(report) = self.native.report() else {
            unreachable!("native retry replacement retains its report")
        };
        crate::source::admit_owned_retry_lineage(
            prior,
            current.request().clone(),
            schedule.timeout(),
            schedule.report(),
            report,
        )
        .map_err(|cause| {
            self.refusal = Some(Denial::Lineage(cause.clone()));
            Denial::Lineage(cause)
        })
    }
}
