//! Native binds a settlement's producers to its commit from the candidate's
//! own write footprint, under the installed owner's coupling.
use worth_execution::ExecutionRequest;
use worth_relational::facade::mvcc::{
    BranchBoundRelationalTransaction, RelationalAuthoredCoupledTransaction,
    RelationalInstalledApplicationPublicationAuthority, TransactionCommitError,
};
use worth_relational::facade::runtime::RelationalRuntime;

/// Select the sources `transaction` writes, readmit their current owners on
/// its basis, and bind them under `coupling`. Only these owners' producers may
/// append to the settlement; Native refuses a writer for any other source.
///
/// Complexity: O(w log w) selection over the write footprint, then one owner
/// lookup per selected source.
pub fn bind_settlement_coupling(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    installed: &RelationalInstalledApplicationPublicationAuthority,
    transaction: BranchBoundRelationalTransaction,
    coupling: worth_proof::AdmittedSettlementCoupling,
) -> Result<RelationalAuthoredCoupledTransaction, TransactionCommitError> {
    let sources = super::super::settlement_sources::settlement_coupled_sources(&transaction);
    let owners = runtime.readmit_settlement_coupled_owners(
        execution,
        installed,
        transaction.basis(),
        &sources,
    )?;
    transaction.bind_settlement_coupled_producers(installed, owners, coupling)
}
