//! Bind the persisted origin-entry integrity court to two committed bases.
use super::RelationalRuntime;
use crate::branch::basis::AdmittedRelationalBranchBasis;
use crate::identity::data::EntityId;
use crate::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use worth_execution::ExecutionRequest;

impl RelationalRuntime {
    /// `substitute` committed the same deterministic birth with different
    /// member content; its persisted records replace this basis's records.
    #[doc(hidden)]
    pub fn probe_persisted_origin_entries_for_test(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        basis: &AdmittedRelationalBranchBasis,
        substitute: &AdmittedRelationalBranchBasis,
        source: EntityId,
    ) -> Result<crate::publication::ownership::OriginEntryIntegrityForTest, TransactionCommitError>
    {
        crate::publication::ownership::origin_entry_court::inspect(
            execution, basis, substitute, source,
        )
    }
}
