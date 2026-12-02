//! A settlement couples its affected producers to its own commit. Its root is
//! the settlement, not an application attempt: there is no staged operation,
//! idempotency key, outcome or emission to fabricate. Native admits the
//! coupling only under the installed owner's `AdmittedSettlementCoupling`.
use super::*;
use worth_relational::facade::mvcc::{
    BranchBoundRelationalTransaction, ValidatedRelationalProposal,
};
pub mod binding;

/// A settlement candidate validated with the producers it couples. The
/// provider holds no custody for it: dropping it publishes nothing, and the
/// members' writers stay with the assembly that prepared them.
pub struct WorthQuerySettlementCoupledCandidate {
    pub native: ValidatedRelationalProposal,
    pub members: Vec<super::super::CoupledApplicationMember>,
}

impl WorthQueryPrimaryGraphProvider {
    /// The installed publication owner's coupling for `admitted`, when `moves`
    /// (the World's installed move authority) admitted it as a merge. Any
    /// other move publishes no settlement commit to couple outputs to.
    pub fn admit_settlement_coupling(
        &self,
        moves: &worth_proof::InstalledReferenceMoveAuthority,
        admitted: &worth_proof::AdmittedReferenceMove,
    ) -> Option<worth_proof::AdmittedSettlementCoupling> {
        self.graph
            .application_publication_ref()?
            .owner
            .admit_settlement_coupling(moves, admitted)
    }

    /// Assemble and validate `transaction`, a settlement body staged with an
    /// identity-carrying intent, together with the producers of every output
    /// scoped on a record it writes ([`settlement_sources`]). `coupling` is the
    /// installed owner's proof for the admitted move; it binds this one commit.
    ///
    /// Any refusal (no installed owner, an unadmitted coupling, a producer that
    /// fails or is refused, or a judgment the candidate fails) returns before
    /// the provider retains anything for the settlement. As for an authored
    /// root, the assembly's own writers are its caller's to abort.
    ///
    /// [`settlement_sources`]: super::settlement_sources::settlement_coupled_sources
    pub fn admit_settlement_coupled_candidate(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        transaction: BranchBoundRelationalTransaction,
        coupling: worth_proof::AdmittedSettlementCoupling,
        assembly: &dyn CoupledProducerAssembly,
        factory: Option<&dyn crate::ports::PredicatePreparationFactoryPort>,
    ) -> Result<WorthQuerySettlementCoupledCandidate, WorthQueryInvariantExecutionFailure> {
        let publisher = self
            .graph
            .application_publication_ref()
            .ok_or_else(owner_failure)?;
        // A settlement has no authored stage: Native refuses later stages under
        // settlement custody, and Query must not stage any either.
        if !assembly.authored_stage_sources().is_empty() {
            return Err(closure_failure("a settlement root authors no stage"));
        }
        let branch = transaction.basis().identity().branch_id().clone();
        let bound = self
            .graph
            .with_runtime(execution, |runtime| {
                binding::bind_settlement_coupling(
                    runtime,
                    execution,
                    &publisher.native,
                    transaction,
                    coupling,
                )
            })
            .map_err(map_validation_failure)?;
        let port = self
            .graph
            .with_runtime(execution, |runtime| runtime.preparation_port());
        let prepared = port
            .prepare_authored_coupled_transaction(execution, bound, assembly)
            .map_err(map_validation_failure)?
            .ok_or_else(|| {
                WorthQueryInvariantExecutionFailure::new(
                    WorthQueryInvariantExecutionDenialKind::ProviderRejected,
                    "declared producer refused settlement-coupled preparation",
                )
            })?;
        let candidate = self
            .graph
            .with_runtime(execution, |runtime| match factory {
                Some(factory) => runtime.validate_branch_transaction_with_source_context(
                    execution,
                    prepared,
                    factory.as_context_factory(),
                ),
                None => runtime.validate_branch_transaction(execution, prepared),
            })
            .map_err(map_validation_failure)?;
        validate_owner_evidence(candidate.invariant_evidence(), &branch)?;
        // The settlement owns the one Native judgment; each producer member
        // admits its own contract and touches against it.
        let requirements = assembly.invariant_requirements(execution, self, &candidate)?;
        let closed = ClosedCoupledInvariantReceipts::admit(&candidate, &requirements)?;
        assembly.admit_validated(execution, self, &closed)?;
        drop(closed);
        let members = assembly.prepared_members();
        super::super::coupled_members::require_complete(execution, &candidate, &members)?;
        Ok(WorthQuerySettlementCoupledCandidate {
            native: candidate,
            members,
        })
    }
}
