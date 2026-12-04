//! Native binds a settlement's producers to its commit from the candidate's
//! own write footprint, under the installed owner's coupling.
use worth_execution::ExecutionRequest;
use worth_relational::facade::mvcc::{
    BranchBoundRelationalTransaction, RelationalAuthoredCoupledTransaction,
    RelationalInstalledApplicationPublicationAuthority, TransactionCommitError,
};
use worth_relational::facade::runtime::RelationalRuntime;

/// Readmit the current owners of `sources`, the records `transaction` writes
/// ([`settlement_coupled_sources`]), on its basis, and bind them under
/// `coupling`. Only these owners' producers may append to the settlement;
/// Native refuses a writer for any other source. A settlement with no source
/// couples nothing and is not bound: Native refuses an empty roster.
///
/// Complexity: one owner lookup per selected source.
///
/// [`settlement_coupled_sources`]: super::super::settlement_sources::settlement_coupled_sources
pub fn bind_settlement_coupling(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    installed: &RelationalInstalledApplicationPublicationAuthority,
    transaction: BranchBoundRelationalTransaction,
    sources: (
        &[worth_relational::facade::identity::EntityId],
        &[worth_relational::facade::identity::EntityId],
    ),
    coupling: worth_proof::AdmittedSettlementCoupling,
) -> Result<RelationalAuthoredCoupledTransaction, TransactionCommitError> {
    let owners = runtime.readmit_settlement_coupled_owners(
        execution,
        installed,
        transaction.basis(),
        sources,
    )?;
    transaction.bind_settlement_coupled_producers(installed, owners, coupling)
}
