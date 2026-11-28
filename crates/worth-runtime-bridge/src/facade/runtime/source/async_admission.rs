use super::*;

impl RuntimeBridge {
    /// Validates one bridge-owned async source declaration without yet claiming
    /// that it has been lowered through an admitted Signal family.
    pub fn validate_async_source_declaration(
        &self,
        draft: BridgeAsyncSourceDeclarationDraft,
    ) -> Result<ValidatedBridgeAsyncSourceDeclaration, BridgeAsyncSourceDeclarationRejection> {
        let _ = self;
        ValidatedBridgeAsyncSourceDeclaration::validate(draft)
    }

    /// Lowers one already-validated bridge async source declaration through one
    /// explicit admitted Signal declaration family.
    pub fn lower_async_source_declaration(
        &self,
        declaration: &ValidatedBridgeAsyncSourceDeclaration,
    ) -> Result<LoweredBridgeAsyncSourceDeclaration, BridgeAsyncSourceDeclarationRejection> {
        let _ = self;
        LoweredBridgeAsyncSourceDeclaration::lower(declaration)
    }

    /// Unregisters the live Signal node for this lowering after its request
    /// settles. A later admission installs a new node for the declaration.
    pub fn unregister_async_source_declaration(
        &self,
        declaration: &LoweredBridgeAsyncSourceDeclaration,
    ) -> Result<bool, worth_signal::facade::SignalError> {
        self.signal_runtime_custody
            .with_state(|state| {
                state.unregister_declaration(declaration.lowering_identity().as_str())
            })
            .map_err(|error| {
                worth_signal::facade::SignalError::invalid_input(format!(
                    "Bridge Signal owner is unavailable: {error:?}"
                ))
            })?
    }
}
