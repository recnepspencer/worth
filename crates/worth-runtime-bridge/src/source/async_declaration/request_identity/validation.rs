use super::super::LoweredBridgeAsyncSourceDeclaration;
use super::binding::ValidatedBridgeAsyncRequestBasisBinding;
use super::rejection::{
    BridgeAsyncRequestIdentityRejection, BridgeAsyncRequestIdentityRejectionKind,
};
pub(super) fn validate_shared_binding(
    lowered: &LoweredBridgeAsyncSourceDeclaration,
    basis_binding: &ValidatedBridgeAsyncRequestBasisBinding,
) -> Result<(), BridgeAsyncRequestIdentityRejection> {
    if lowered.declaration_identity() != basis_binding.declaration_identity()
        || lowered.lowering_identity() != basis_binding.lowering_identity()
    {
        return Err(BridgeAsyncRequestIdentityRejection::new(
            BridgeAsyncRequestIdentityRejectionKind::LoweringIdentityMismatch,
            "bridge async request identity binding requires one exact lowered declaration and matching request-basis binding",
        ));
    }
    Ok(())
}
