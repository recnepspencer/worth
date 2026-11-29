use super::*;

pub trait BridgeSourceAdapter: Send + Sync + 'static {
    #[doc(hidden)]
    fn native_attachment(self: std::sync::Arc<Self>) -> Option<std::sync::Arc<crate::facade::RuntimeBridgeRelationalSource>> {
        None
    }

    fn declared_capabilities(&self) -> BridgeSourceCapabilitySet;

    fn open_snapshot(
        &self,
        identity: &TruthSnapshotIdentity,
        execution: worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Box<dyn TruthSnapshotReader>, RelationalBridgeSourceError>;
}
