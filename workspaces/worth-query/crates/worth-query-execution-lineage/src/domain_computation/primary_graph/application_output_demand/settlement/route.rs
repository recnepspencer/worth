//! A settled family's route address is distinct from its currentness evidence.
use super::*;
impl WorthQueryOutputDemandSettlement {
    pub fn source_route(
        &self,
    ) -> Option<(
        worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding,
        [u8; 32],
    )> {
        if let Some(receipt) = self.application_commit_receipt() {
            return Some((
                receipt.principal_scope().scope(),
                receipt.idempotency_binding().source_partition_identity()?,
            ));
        }
        if let Some(stable) = &self.stable {
            return Some((
                stable.exact_settlement().source().scope,
                stable.source_partition_identity()?,
            ));
        }
        self.restored_source
            .as_ref()
            .map(|restored| (restored.source_scope, restored.origin.partition()))
    }
}
