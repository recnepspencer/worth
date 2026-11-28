use super::*;
/// A staged completion must return to its actual Bridge owner.
pub struct PreparedBridgeAsyncWriteback {
    bridge: RuntimeBridge,
    staged: StagedBridgeAsyncWritebackEffect,
}

impl PreparedBridgeAsyncWriteback {
    pub fn commit(
        &self,
        authority: &dyn TruthWritebackAuthority,
    ) -> BridgeAsyncWritebackCommitReport {
        BridgeAsyncWritebackCommitReport::commit(&self.bridge, &self.staged, authority)
    }
}

impl RuntimeBridge {
    pub(crate) fn prepare_scoped_async_writeback(
        &self,
        request: BridgeAsyncWritebackAdmissionRequest,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<PreparedBridgeAsyncWriteback, BridgeAsyncWritebackRejection> {
        let completion = request.completion();
        self.require_writeback_completion_owner(completion.request_identity())?;
        let basis = completion
            .request_identity()
            .basis_binding()
            .truth_view_basis();
        let admitted = if completion.writeback_receipt().signal_committed()
            && self
                .observe_async_basis_currency(execution, basis)
                .is_ok_and(|currency| currency == BridgeAsyncBasisCurrencyOutcome::Current)
        {
            AdmittedBridgeAsyncWriteback::admit(request)?
        } else {
            return Err(BridgeAsyncWritebackRejection::new(
                BridgeAsyncWritebackRejectionKind::CurrentAuthorityDrifted,
                "async writeback requires a committed Signal result with current dependencies",
            ));
        };
        let staged = StagedBridgeAsyncWritebackEffect::stage(self, &admitted)?;
        Ok(PreparedBridgeAsyncWriteback {
            bridge: self.clone(),
            staged,
        })
    }

    fn require_writeback_completion_owner(
        &self,
        request: &AdmittedBridgeAsyncRequestIdentity,
    ) -> Result<(), BridgeAsyncWritebackRejection> {
        if request.bridge_runtime_key() != self.signal_runtime_key {
            return Err(BridgeAsyncWritebackRejection::new(
                BridgeAsyncWritebackRejectionKind::CurrentAuthorityDrifted,
                "async completion belongs to a different Bridge runtime",
            ));
        }
        Ok(())
    }
}
