use super::super::BridgeConditionalExecutionView;
use super::admission::{request_denial, BridgeBoundOwnedAsyncBasis};
use super::{
    BridgeOwnedAsyncManagedDenial as Denial, BridgeOwnedAsyncManagedRequestAdmission as Custodian,
};
use crate::facade::{BridgeAsyncRequestTruthViewBasis, LoweredBridgeAsyncSourceDeclaration};
use std::sync::Arc;

impl BridgeConditionalExecutionView<'_> {
    pub fn observe_managed_owned_async_safe_point(
        &self,
        request: &Custodian,
    ) -> Result<worth_signal::facade::ResourceSafePointObservationReport, Denial> {
        request.require_owner(self.async_observation_authority)?;
        let queue = request.native.queue().ok_or(Denial::QueueUnavailable)?;
        request
            .port
            .observe_owned_async_safe_point(queue)
            .map_err(Denial::Signal)
    }

    pub fn admit_managed_owned_async_request_identity(
        &self,
        lowered: &LoweredBridgeAsyncSourceDeclaration,
        signal_basis: &worth_signal::facade::branch::AdmittedSignalBranchBasis,
        truth_basis: BridgeAsyncRequestTruthViewBasis,
    ) -> Result<Custodian, crate::facade::BridgeAsyncRequestIdentityRejection> {
        let capacity = self
            .owned_async_queue_capacity(lowered)
            .ok_or_else(|| request_denial("declaration has no installed managed queue capacity"))?;
        let bound = self.bind_owned_async_basis(lowered, signal_basis, truth_basis)?;
        let admitted = if self.owned_async_uses_process_local_retention(lowered) {
            bound
                .port
                .admit_process_local_managed_owned_async_request(&bound.source, capacity.get())
        } else {
            bound
                .port
                .admit_managed_owned_async_request(&bound.source, capacity.get())
        }
        .map_err(|denial| request_denial(format!("Signal managed request denied: {denial:?}")))?;
        Ok(self.assemble_managed_owned_async_request(bound, admitted))
    }

    pub(super) fn assemble_managed_owned_async_request(
        &self,
        bound: BridgeBoundOwnedAsyncBasis,
        native: worth_signal::facade::branch::SignalOwnedAsyncManagedAdmission,
    ) -> Custodian {
        let mut custodian = Custodian {
            authority: Arc::clone(self.async_observation_authority),
            bridge_runtime_key: self.bridge.signal_runtime_key,
            port: bound.port,
            native,
            business: Some(bound.request),
            request: None,
            refusal: None,
            timing: None,
        };
        custodian.refresh_receipt();
        custodian
    }

    pub fn enqueue_managed_owned_async_queue(
        &self,
        request: &Custodian,
        width: u64,
    ) -> Result<worth_signal::facade::ResourceManagedQueueMutationReport, Denial> {
        self.owned_async_ops()
            .enqueue_managed_owned_async_queue(request, width)
    }

    pub fn dequeue_managed_owned_async_queue(
        &self,
        request: &Custodian,
        width: u64,
    ) -> Result<worth_signal::facade::ResourceManagedQueueMutationReport, Denial> {
        self.owned_async_ops()
            .dequeue_managed_owned_async_queue(request, width)
    }

    /// Cancels only the real native request; it does not attest to queue/provider cleanup.
    pub fn cancel_managed_owned_async_request(
        &self,
        request: &Custodian,
    ) -> Result<worth_signal::facade::ResourceCancellationReport, Denial> {
        self.owned_async_ops()
            .cancel_managed_owned_async_request(request)
    }
}

impl Custodian {
    pub(super) fn refresh_receipt(&mut self) {
        self.request = None;
        self.refusal = None;
        let Some(business) = &self.business else {
            self.refusal = Some(Denial::ProvenanceUnavailable);
            return;
        };
        if let Some(in_flight) = self.native.in_flight().cloned() {
            match crate::source::admit_from_owned_signal_request(
                self.bridge_runtime_key,
                business.clone(),
                self.native.admitted_request(),
                in_flight,
            ) {
                Ok(request) => {
                    self.request = Some(Arc::new(
                        super::super::BridgeOwnedAsyncRequestAdmission::new(
                            &self.authority,
                            request,
                            self.port.clone(),
                            self.native.source_binding().clone(),
                        ),
                    ))
                }
                Err(cause) => self.refusal = Some(Denial::Request(cause)),
            }
        } else {
            self.refusal = Some(Denial::RequestUnavailable);
        }
    }
}

impl super::resource_step::OwnedAsyncOps<'_> {
    pub(super) fn enqueue_managed_owned_async_queue(
        &self,
        request: &Custodian,
        width: u64,
    ) -> Result<worth_signal::facade::ResourceManagedQueueMutationReport, Denial> {
        request.require_owner(self.async_observation_authority)?;
        let queue = request.native.queue().ok_or(Denial::QueueUnavailable)?;
        request
            .port
            .enqueue_owned_async_queue(queue, width)
            .map_err(Denial::Signal)
    }

    pub(super) fn dequeue_managed_owned_async_queue(
        &self,
        request: &Custodian,
        width: u64,
    ) -> Result<worth_signal::facade::ResourceManagedQueueMutationReport, Denial> {
        request.require_owner(self.async_observation_authority)?;
        let queue = request.native.queue().ok_or(Denial::QueueUnavailable)?;
        request
            .port
            .dequeue_owned_async_queue(queue, width)
            .map_err(Denial::Signal)
    }

    pub(super) fn cancel_managed_owned_async_request(
        &self,
        request: &Custodian,
    ) -> Result<worth_signal::facade::ResourceCancellationReport, Denial> {
        request.require_owner(self.async_observation_authority)?;
        request
            .port
            .cancel_owned_async_request(request.native.source_binding(), request.request_handle())
            .map_err(Denial::Service)
    }
}
