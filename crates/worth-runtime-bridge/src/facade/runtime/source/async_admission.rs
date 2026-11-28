use super::*;

impl RuntimeBridge {
    pub(crate) fn lower_local_async_resource(
        &self,
        identity: Arc<str>,
        declaration: impl FnOnce(
            worth_signal::facade::ResourceNodeId,
        ) -> worth_signal::facade::ResourceNodeDeclaration,
        storage: Option<crate::source::OriginalLoweringStorage>,
    ) -> Result<LoweredBridgeAsyncSourceDeclaration, BridgeAsyncSourceDeclarationRejection> {
        self.signal_runtime_custody
            .with_state(|state| state.lower_local_resource(identity, declaration, storage))
            .map_err(|error| {
                BridgeAsyncSourceDeclarationRejection::new(
                    BridgeAsyncSourceDeclarationRejectionKind::SignalDeclarationRejected,
                    format!("Bridge Signal owner is unavailable: {error:?}"),
                )
            })?
            .map_err(BridgeAsyncSourceDeclarationRejection::from_signal)
    }

    #[cfg(test)]
    /// Unregisters the live Signal node for this lowering after its request
    /// settles. A later admission installs a new node for the declaration.
    pub fn unregister_async_source_declaration(
        &self,
        declaration: &LoweredBridgeAsyncSourceDeclaration,
    ) -> Result<bool, worth_signal::facade::SignalError> {
        self.signal_runtime_custody
            .with_state(|state| {
                state.unregister_declaration(declaration.declaration_identity().as_str())
            })
            .map_err(|error| {
                worth_signal::facade::SignalError::invalid_input(format!(
                    "Bridge Signal owner is unavailable: {error:?}"
                ))
            })?
    }
}
