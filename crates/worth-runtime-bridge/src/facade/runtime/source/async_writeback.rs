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
    ) -> Result<PreparedBridgeAsyncWriteback, BridgeAsyncWritebackRejection> {
        let admitted = self.admit_async_writeback(request)?;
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

    /// Admits one async completion into the authoritative writeback family
    /// boundary without yet staging or executing relational mutation.
    fn admit_async_writeback(
        &self,
        request: BridgeAsyncWritebackAdmissionRequest,
    ) -> Result<AdmittedBridgeAsyncWriteback, BridgeAsyncWritebackRejection> {
        self.require_writeback_completion_owner(request.completion().request_identity())?;
        AdmittedBridgeAsyncWriteback::admit(request)
    }
}
