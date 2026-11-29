use super::super::{
    BridgeConditionalExecutionView, BridgeOwnedAsyncCompletionAdmission,
    BridgeOwnedAsyncRequestAdmission,
};
use crate::facade::{BridgeAsyncCompletionRejection, BridgeAsyncCompletionRejectionKind};
use std::sync::Arc;

/// Genuine committed native completion and its still-owned timeout cleanup.
/// A completion admission report alone cannot construct this result.
pub struct BridgeOwnedAsyncCommittedCompletion {
    pub(super) authority: Arc<()>,
    pub(super) native: worth_signal::facade::branch::SignalOwnedAsyncCompletionCommit,
    pub(super) port: super::super::signal_port::BridgeConditionalSignalPort,
}

impl BridgeOwnedAsyncCommittedCompletion {
    pub fn report(&self) -> &worth_signal::facade::ResourceCompletionCommitReport {
        self.native.report()
    }

    pub fn timeout_cleanup_complete(&self) -> bool {
        self.native.timeout_cleanup_complete()
    }

    pub fn timeout_cleanup_denial(
        &self,
    ) -> Option<&worth_signal::facade::branch::SignalConditionalServiceExecutionDenial> {
        self.native.timeout_cleanup_denial()
    }
}

impl BridgeConditionalExecutionView<'_> {
    pub fn commit_owned_async_completion(
        &self,
        request: &BridgeOwnedAsyncRequestAdmission,
        completion: &BridgeOwnedAsyncCompletionAdmission,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<BridgeOwnedAsyncCommittedCompletion, BridgeAsyncCompletionRejection> {
        self.owned_async_ops()
            .commit_owned_async_completion(request, completion, execution)
    }

    /// Freeze the completion's writeback under this exact managed lane. The
    /// returned plan may be dispatched after releasing the Signal owner borrow.
    pub fn prepare_owned_async_writeback(
        &self,
        request: crate::facade::BridgeAsyncWritebackAdmissionRequest,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        crate::facade::PreparedBridgeAsyncWriteback,
        crate::facade::BridgeAsyncWritebackRejection,
    > {
        self.bridge
            .prepare_scoped_async_writeback(request, execution)
    }

    pub fn finish_owned_async_completion_timeout_cleanup(
        &self,
        committed: &mut BridgeOwnedAsyncCommittedCompletion,
    ) -> Result<(), BridgeAsyncCompletionRejection> {
        self.owned_async_ops()
            .finish_owned_async_completion_timeout_cleanup(committed)
    }
}

fn commit_denial(detail: impl Into<Arc<str>>) -> BridgeAsyncCompletionRejection {
    BridgeAsyncCompletionRejection::new(
        BridgeAsyncCompletionRejectionKind::SignalCompletionAdmissionUnavailable,
        detail,
    )
}

impl super::resource_step::OwnedAsyncOps<'_> {
    pub(super) fn commit_owned_async_completion(
        &self,
        request: &BridgeOwnedAsyncRequestAdmission,
        completion: &BridgeOwnedAsyncCompletionAdmission,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<BridgeOwnedAsyncCommittedCompletion, BridgeAsyncCompletionRejection> {
        self.require_owned_async_request(request)?;
        if !completion.is_owned_by(self.async_observation_authority) {
            return Err(super::foreign_continuation_denial());
        }
        let admitted = completion
            .report()
            .admitted_completion()
            .filter(|admitted| {
                admitted.completion_class() == crate::facade::BridgeAsyncCompletionClass::Fulfilled
                    && admitted.request_identity() == request.request()
                    && admitted.admitted_completion().handle() == request.request().request_handle()
                    && admitted.admitted_completion().attempt() == request.request().attempt()
            })
            .ok_or_else(|| {
                commit_denial("completion is not this owner's admitted ordinary completion")
            })?;
        let (port, _) = request.signal_parts();
        let basis = request.request().basis_binding().truth_view_basis();
        let native = self
            .bridge
            .with_async_basis_currency(execution, basis, |currency| {
                if currency != crate::facade::BridgeAsyncBasisCurrencyOutcome::Current {
                    return Err(BridgeAsyncCompletionRejection::superseded(currency));
                }
                port.commit_owned_async_completion(completion.native_admission())
                    .map_err(|cause| {
                        commit_denial(format!("Signal completion commit refused: {cause:?}"))
                    })
            })?;
        admitted.writeback_receipt().mark_signal_committed();
        Ok(BridgeOwnedAsyncCommittedCompletion {
            authority: Arc::clone(self.async_observation_authority),
            native,
            port: port.clone(),
        })
    }

    pub(super) fn finish_owned_async_completion_timeout_cleanup(
        &self,
        committed: &mut BridgeOwnedAsyncCommittedCompletion,
    ) -> Result<(), BridgeAsyncCompletionRejection> {
        if !Arc::ptr_eq(&committed.authority, self.async_observation_authority) {
            return Err(super::foreign_continuation_denial());
        }
        committed
            .port
            .finish_owned_async_completion_timeout_cleanup(&mut committed.native)
            .map_err(|cause| commit_denial(format!("committed timeout cleanup refused: {cause:?}")))
    }
}
