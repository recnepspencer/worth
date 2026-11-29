use super::super::BridgeConditionalExecutionView;
use super::{
    BridgeOwnedAsyncCommittedCompletion, BridgeOwnedAsyncManagedDenial as Denial,
    BridgeOwnedAsyncManagedRequestAdmission as Custodian,
};
use std::sync::Arc;

/// Exact Native release evidence, without a live request cleanup capability.
pub struct BridgeOwnedAsyncReleasedResource {
    pub(super) truth_basis: Option<crate::facade::BridgeAsyncRequestTruthViewBasis>,
    pub(super) native: worth_signal::facade::branch::SignalOwnedAsyncReleasedResource,
    pub(super) stale_after_origin: Option<(
        Arc<()>,
        super::super::signal_port::BridgeConditionalSignalPort,
    )>,
}

pub struct BridgeOwnedAsyncResourceReleaseRefusal {
    owner: Custodian,
    completion: Option<BridgeOwnedAsyncCommittedCompletion>,
    cause: Denial,
}

impl BridgeOwnedAsyncReleasedResource {
    pub fn truth_basis(&self) -> Option<&crate::facade::BridgeAsyncRequestTruthViewBasis> {
        self.truth_basis.as_ref()
    }

    pub fn stale_after_due_tick(&self) -> Option<worth_signal::facade::ClockTick> {
        self.native.stale_after_due_tick()
    }

    pub fn native(&self) -> &worth_signal::facade::branch::SignalOwnedAsyncReleasedResource {
        &self.native
    }
}

impl BridgeOwnedAsyncResourceReleaseRefusal {
    pub fn cause(&self) -> &Denial {
        &self.cause
    }

    pub fn into_parts(
        self,
    ) -> (
        Custodian,
        Option<BridgeOwnedAsyncCommittedCompletion>,
        Denial,
    ) {
        (self.owner, self.completion, self.cause)
    }
}

impl BridgeConditionalExecutionView<'_> {
    pub fn abort_process_local_owned_async_retry(
        &self,
        owner: &mut Custodian,
    ) -> Result<(), Denial> {
        self.owned_async_ops()
            .abort_process_local_owned_async_retry(owner)
    }

    pub fn release_process_local_managed_request(
        &self,
        owner: Custodian,
        completion: Option<BridgeOwnedAsyncCommittedCompletion>,
    ) -> Result<BridgeOwnedAsyncReleasedResource, BridgeOwnedAsyncResourceReleaseRefusal> {
        self.owned_async_ops()
            .release_process_local_managed_request(owner, completion)
    }

    pub fn release_process_local_managed_request_with_stale_after(
        &self,
        owner: Custodian,
        completion: BridgeOwnedAsyncCommittedCompletion,
    ) -> Result<BridgeOwnedAsyncReleasedResource, BridgeOwnedAsyncResourceReleaseRefusal> {
        self.owned_async_ops()
            .release_process_local_managed_request_with_stale_after(owner, completion)
    }

    pub fn release_process_local_completion_denial(
        &self,
        owner: &Custodian,
        completion: &super::super::BridgeOwnedAsyncCompletionAdmission,
    ) -> Result<(), Denial> {
        self.owned_async_ops()
            .release_process_local_completion_denial(owner, completion)
    }
}

impl super::resource_step::OwnedAsyncOps<'_> {
    pub(super) fn abort_process_local_owned_async_retry(
        &self,
        owner: &mut Custodian,
    ) -> Result<(), Denial> {
        owner.require_owner(self.async_observation_authority)?;
        owner
            .port
            .abort_process_local_owned_async_retry(&mut owner.native)
            .map_err(Denial::Signal)
    }

    pub(super) fn release_process_local_managed_request(
        &self,
        owner: Custodian,
        completion: Option<BridgeOwnedAsyncCommittedCompletion>,
    ) -> Result<BridgeOwnedAsyncReleasedResource, BridgeOwnedAsyncResourceReleaseRefusal> {
        self.release_managed_request(owner, completion, false)
    }

    pub(super) fn release_process_local_managed_request_with_stale_after(
        &self,
        owner: Custodian,
        completion: BridgeOwnedAsyncCommittedCompletion,
    ) -> Result<BridgeOwnedAsyncReleasedResource, BridgeOwnedAsyncResourceReleaseRefusal> {
        self.release_managed_request(owner, Some(completion), true)
    }

    pub(super) fn release_process_local_completion_denial(
        &self,
        owner: &Custodian,
        completion: &super::super::BridgeOwnedAsyncCompletionAdmission,
    ) -> Result<(), Denial> {
        owner.require_owner(self.async_observation_authority)?;
        if !completion.is_owned_by(self.async_observation_authority) {
            return Err(Denial::ForeignOwner);
        }
        // The opaque Native admission retains the originating service itself.
        let native = completion.native_admission();
        owner
            .port
            .release_process_local_completion_denial(native)
            .map_err(Denial::Service)
    }

    fn release_managed_request(
        &self,
        mut owner: Custodian,
        completion: Option<BridgeOwnedAsyncCommittedCompletion>,
        retain_stale_after: bool,
    ) -> Result<BridgeOwnedAsyncReleasedResource, BridgeOwnedAsyncResourceReleaseRefusal> {
        let affinity = owner
            .require_owner(self.async_observation_authority)
            .and_then(|()| {
                if completion.as_ref().is_some_and(|value| {
                    !Arc::ptr_eq(&value.authority, self.async_observation_authority)
                }) {
                    Err(Denial::ForeignOwner)
                } else {
                    Ok(())
                }
            });
        if let Err(cause) = affinity {
            return Err(BridgeOwnedAsyncResourceReleaseRefusal {
                owner,
                completion,
                cause,
            });
        }
        let completion_context = completion
            .as_ref()
            .map(|value| (Arc::clone(&value.authority), value.port.clone()));
        let truth_basis = owner
            .business
            .as_ref()
            .map(|business| business.basis_binding().truth_view_basis().clone());
        let native_completion = completion.map(|value| value.native);
        let result = match native_completion {
            Some(completion) if retain_stale_after => owner
                .port
                .release_process_local_managed_request_with_stale_after(owner.native, completion),
            completion => owner
                .port
                .release_process_local_managed_request(owner.native, completion),
        };
        match result {
            Ok(native) => {
                let stale_after_origin = native
                    .stale_after_due_tick()
                    .map(|_| (owner.authority, owner.port));
                Ok(BridgeOwnedAsyncReleasedResource {
                    truth_basis,
                    native,
                    stale_after_origin,
                })
            }
            Err(refusal) => {
                let (native, completion, cause) = refusal.into_parts();
                owner.native = native;
                let completion = completion.map(|native| {
                    let (authority, port) =
                        completion_context.expect("actual completion keeps its owner");
                    BridgeOwnedAsyncCommittedCompletion {
                        authority,
                        port,
                        native,
                    }
                });
                Err(BridgeOwnedAsyncResourceReleaseRefusal {
                    owner,
                    completion,
                    cause: Denial::Signal(cause),
                })
            }
        }
    }
}
