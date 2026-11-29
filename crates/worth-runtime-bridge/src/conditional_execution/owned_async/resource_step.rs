//! The installed resource lane across real provider callbacks.
use super::super::{
    BridgeAsyncEffectsIndeterminateObservation, BridgeConditionalExecutionView,
    BridgeOwnedAsyncCompletionAdmission, BridgeOwnedAsyncRequestAdmission,
};
use super::{
    BridgeOwnedAsyncCommittedCompletion, BridgeOwnedAsyncManagedDenial as Denial,
    BridgeOwnedAsyncManagedRequestAdmission as Custodian, BridgeOwnedAsyncReleasedResource,
    BridgeOwnedAsyncResourceReleaseRefusal,
};
use crate::facade::{BridgeAsyncCompletionRejection, RuntimeBridge};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_signal::facade::{
    RawCompletionEnvelope, ResourceCancellationReport, ResourceManagedQueueMutationReport,
};

/// Original Bridge authority for an installed resource advancement. It keeps
/// the real currency and Signal owners available while the assembly borrow
/// is released for provider verification or cleanup.
pub struct BridgeOwnedAsyncResourceStep {
    bridge: RuntimeBridge,
    authority: Arc<()>,
}

pub(super) struct OwnedAsyncOps<'a> {
    pub(super) bridge: &'a RuntimeBridge,
    pub(super) async_observation_authority: &'a Arc<()>,
}

impl BridgeConditionalExecutionView<'_> {
    pub fn owned_async_resource_step(&self) -> BridgeOwnedAsyncResourceStep {
        BridgeOwnedAsyncResourceStep {
            bridge: self.bridge.clone(),
            authority: Arc::clone(self.async_observation_authority),
        }
    }

    pub(super) fn owned_async_ops(&self) -> OwnedAsyncOps<'_> {
        OwnedAsyncOps {
            bridge: self.bridge,
            async_observation_authority: self.async_observation_authority,
        }
    }
}

impl BridgeOwnedAsyncResourceStep {
    fn ops(&self) -> OwnedAsyncOps<'_> {
        OwnedAsyncOps {
            bridge: &self.bridge,
            async_observation_authority: &self.authority,
        }
    }

    pub fn enqueue(
        &self,
        request: &Custodian,
    ) -> Result<ResourceManagedQueueMutationReport, Denial> {
        self.ops().enqueue_managed_owned_async_queue(request, 1)
    }

    pub fn dequeue(
        &self,
        request: &Custodian,
    ) -> Result<ResourceManagedQueueMutationReport, Denial> {
        self.ops().dequeue_managed_owned_async_queue(request, 1)
    }

    pub fn admit_completion(
        &self,
        request: &BridgeOwnedAsyncRequestAdmission,
        raw: RawCompletionEnvelope,
    ) -> Result<BridgeOwnedAsyncCompletionAdmission, BridgeAsyncCompletionRejection> {
        let ops = self.ops();
        let validated = ops.validate_owned_async_completion_envelope(request, raw)?;
        ops.admit_owned_async_completion(request, &validated)
    }

    pub fn admit_indeterminate(
        &self,
        observation: BridgeAsyncEffectsIndeterminateObservation,
    ) -> Result<BridgeOwnedAsyncCompletionAdmission, BridgeAsyncCompletionRejection> {
        self.ops()
            .admit_owned_async_effects_indeterminate(observation)
    }

    pub fn release_completion_denial(
        &self,
        request: &Custodian,
        admission: &BridgeOwnedAsyncCompletionAdmission,
    ) -> Result<(), Denial> {
        self.ops()
            .release_process_local_completion_denial(request, admission)
    }

    pub fn commit_completion(
        &self,
        request: &BridgeOwnedAsyncRequestAdmission,
        admission: &BridgeOwnedAsyncCompletionAdmission,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<BridgeOwnedAsyncCommittedCompletion, BridgeAsyncCompletionRejection> {
        self.ops()
            .commit_owned_async_completion(request, admission, execution)
    }

    pub fn finish_wake_cleanup(&self, request: &mut Custodian) -> Result<(), Denial> {
        self.ops().finish_managed_owned_async_wake_cleanup(request)
    }

    pub fn finish_completion_cleanup(
        &self,
        completion: &mut BridgeOwnedAsyncCommittedCompletion,
    ) -> Result<(), BridgeAsyncCompletionRejection> {
        self.ops()
            .finish_owned_async_completion_timeout_cleanup(completion)
    }

    pub fn abort_retry(&self, request: &mut Custodian) -> Result<(), Denial> {
        self.ops().abort_process_local_owned_async_retry(request)
    }

    pub fn cancel(&self, request: &Custodian) -> Result<ResourceCancellationReport, Denial> {
        self.ops().cancel_managed_owned_async_request(request)
    }

    pub fn release(
        &self,
        request: Custodian,
        completion: Option<BridgeOwnedAsyncCommittedCompletion>,
        retain_stale_after: bool,
    ) -> Result<BridgeOwnedAsyncReleasedResource, BridgeOwnedAsyncResourceReleaseRefusal> {
        let ops = self.ops();
        match completion {
            Some(completion) if retain_stale_after => {
                ops.release_process_local_managed_request_with_stale_after(request, completion)
            }
            completion => ops.release_process_local_managed_request(request, completion),
        }
    }
}
