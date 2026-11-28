use super::*;

pub trait BridgeSourceAdapter: std::any::Any + Send + Sync + 'static {
    fn declared_capabilities(&self) -> BridgeSourceCapabilitySet;

    fn open_snapshot(
        &self,
        identity: &TruthSnapshotIdentity,
        execution: worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Box<dyn TruthSnapshotReader>, RelationalBridgeSourceError>;
}
