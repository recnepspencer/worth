//! A settlement commit couples producer outputs only under its admitted move.
use super::*;
use worth_relational_contracts::internal_port::runtime::operation_control::RelationalOperationControlOwnerPort as _;

impl BranchBoundRelationalTransaction {
    /// Attach installed producer dispatch to a settlement commit: a transaction
    /// that carries identities, the owners Native readmitted for the sources it
    /// writes, and the installed publication owner's coupling for its admitted
    /// reference move. Producers then publish their outputs in the same commit,
    /// or nothing publishes. The coupling is consumed: it binds one commit.
    pub fn bind_settlement_coupled_producers(
        mut self,
        installed: &RelationalInstalledApplicationPublicationAuthority,
        owners: RelationalAuthoredCoupledOwners,
        coupling: worth_proof::AdmittedSettlementCoupling,
    ) -> Result<RelationalAuthoredCoupledTransaction, TransactionCommitError> {
        if self.authored_coupling.is_some()
            || !installed.authority().admits_settlement_coupling(&coupling)
            || !self.control.branch_settlement().is_some_and(|proof| {
                installed.authority().admits_branch_settlement(
                    proof,
                    crate::mvcc::transaction::settlement_target(&self.basis),
                )
            })
            || !self.intent.carries_identities()
            || owners.source().settlement_sources().is_none()
            || !owners.stages().is_empty()
            || owners.corrective_root().is_some()
            || installed.runtime_instance_id() != self.basis.identity().runtime_instance_id()
            || owners.before() != &self.basis
            || self.intent.materialization_mode().is_some()
        {
            return Err(part::reject(
                crate::publication::data::AuthoredRetirementRefusal::ForeignCoupledOwner,
                owners.source().subject(),
            ));
        }
        self.authored_coupling = Some(Arc::new(BoundAuthoredCoupling {
            owners,
            applied: std::sync::Mutex::new(None),
            completed: std::sync::Mutex::new(None),
            installed: installed.clone(),
            retirement_admission: None,
        }));
        Ok(RelationalAuthoredCoupledTransaction { transaction: self })
    }
}
