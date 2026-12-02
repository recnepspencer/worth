//! Settlement custody is selected by the current ownership owner per source.
use super::*;
use worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasisOwnerPort as _;
use worth_relational_storage::internal_port::storage::overlay::current_access::CurrentPartitionAccess as _;

impl AuthoredPublicationReads<'_> {
    /// Admit synchronous writers for the sources a settlement commit writes.
    /// As for an edit, no current owner is required to republish. Unlike an
    /// edit's source, one may be absent from the basis: the settlement carries
    /// it in. Binding these owners still requires the installed publication
    /// owner's `AdmittedSettlementCoupling`.
    pub fn readmit_settlement_coupled_owners(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        installed: &RelationalInstalledApplicationPublicationAuthority,
        basis: &AdmittedRelationalBranchBasis,
        sources: &[EntityId],
    ) -> Result<RelationalAuthoredCoupledOwners, TransactionCommitError> {
        let mut sources = sources.to_vec();
        sources.sort_unstable();
        sources.dedup();
        let Some(&subject) = sources.first() else {
            return Err(
                contracts::transactions::data::outcomes::transaction_commit_error::origin_denial(
                    "a settlement coupling names no source",
                ),
            );
        };
        if installed.runtime_instance_id != self.runtime_instance_id()
            || basis.descriptor().runtime_instance_id() != self.runtime_instance_id()
            || !basis.is_current()
        {
            return Err(TransactionCommitError::publication(
                PublicationError::authored_retirement(
                    Cause::ForeignCoupledOwner,
                    RecordRef::Entity(subject),
                ),
            ));
        }
        for source in &sources {
            basis
                .demand_head_partition(execution, source.partition_id)
                .map_err(custody::execution_stop)?;
        }
        // A source the settlement carries in is not in C: it has no owner yet.
        let records = sources
            .iter()
            .filter(|source| {
                basis
                    .get_current_partition(source.partition_id)
                    .and_then(|partition| partition.entity_arena().get(source))
                    .is_some_and(|row| row.is_live())
            })
            .map(|source| RecordRef::Entity(*source))
            .collect::<Vec<_>>();
        let current = execution
            .run_native_with_checkpoint(|context| {
                crate::publication::ownership::source_scope::current(
                    execution,
                    basis,
                    Some(&installed.source_scope_ownership),
                    &records,
                    context,
                )
            })
            .map_err(custody::execution_stop)?
            .0?;
        let owners = current
            .iter()
            .map(|selected| {
                self.readmit_canonical_publication(execution, installed, basis, &selected.origin)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let deferred_edges = owners
            .iter()
            .flat_map(|owner| owner.origin.relations.iter().map(|edge| edge.id))
            .collect();
        Ok(RelationalAuthoredCoupledOwners {
            before: basis.clone(),
            source: CoupledSource::Settlement { sources },
            retirements: Vec::new(),
            owners,
            survivors: Vec::new(),
            current,
            deferred_edges,
            stages: Vec::new(),
            corrective_root: None,
        })
    }
}
