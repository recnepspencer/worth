//! A settlement couples its affected producers to its own commit. Its root is
//! the settlement, not an application attempt: there is no staged operation,
//! idempotency key, outcome or emission to fabricate. Native admits the
//! coupling only under the installed owner's `AdmittedSettlementCoupling`.
use worth_query_execution_kernel::facade::StagedCandidate;
use super::*;
use crate::domain_computation::primary_graph::application_attempt::provider_binding::registration::provider_registration::candidate_read_support::CandidateReadSupports;
use worth_relational::facade::mvcc::{
    BranchBoundRelationalTransaction, ValidatedRelationalProposal,
};
pub mod binding;

use worth_runtime_world::facade::{
    CompositeCommitIdentity, ProductBranchObservation, SettlementMovementKind,
};

pub(in super::super) struct SettlementMove {
    decision: worth_proof::ReferenceMoveDecision,
    target: CompositeCommitIdentity,
    source: CompositeCommitIdentity,
    kind: SettlementMovementKind,
}

impl SettlementMove {
    pub(in super::super) fn matches(&self, binding: &ProductBranchObservation) -> bool {
        binding.selected_commit() == &self.target
            && binding.settlement_source(&self.decision) == Some((&self.source, self.kind))
    }
    pub(in super::super) fn matches_planned(
        &self,
        planned: &worth_runtime_world::facade::PlannedProductReferenceSuccessor,
    ) -> bool {
        planned.matches_settlement_movement(&self.decision, &self.target, &self.source, self.kind)
    }
    pub(in super::super) fn matches_performed(
        &self,
        performed: &worth_runtime_world::facade::PerformedCompositePublication,
    ) -> bool {
        performed.matches_settlement_movement(&self.decision, &self.target, &self.source, self.kind)
    }
}

/// A settlement candidate validated with the producers it couples. The
/// candidate carries its assembly's discovery reads. Dropping it releases
/// them and publishes nothing. Its writers stay with the assembly until
/// publication extracts them from the provider.
pub struct WorthQuerySettlementCoupledCandidate {
    pub(in super::super) movement: SettlementMove,
    pub(in super::super) native: ValidatedRelationalProposal,
    pub(in super::super) members: Vec<super::super::CoupledApplicationMember>,
    pub(in super::super) root_reads: CandidateReadSupports,
}

impl WorthQuerySettlementCoupledCandidate {
    /// Promote a prepared predicate factory from this candidate's accepted metadata.
    pub fn promote_predicate(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        factory: Box<dyn crate::ports::PredicatePreparationFactoryPort>,
    ) -> Result<
        Option<crate::ports::PredicatePreparationOwner>,
        worth_relational::facade::runtime::ManagedIndexSourcePreparationDenial,
    > {
        let Some(accepted) = self.native.managed_source_preparation_metadata() else {
            return Ok(None);
        };
        factory.promote(execution, accepted).map(Some)
    }

    /// Each `(family, source_scope)` route whose producer ran in this candidate.
    pub fn coupled_output_routes(
        &self,
    ) -> Vec<(&str, worth_relational::facade::identity::EntityId)> {
        self.members
            .iter()
            .filter_map(|member| match &member.kind {
                super::super::CoupledApplicationMemberKind::Producer { meaning, .. } => {
                    Some((meaning.family.as_str(), meaning.source_scope))
                }
                super::super::CoupledApplicationMemberKind::AuthoredStage { .. } => None,
            })
            .collect()
    }
}

/// What admitting a settlement's coupling decided.
pub enum WorthQuerySettlementCoupling {
    /// The settlement writes records that may own outputs; their producers
    /// are coupled into its one candidate.
    Coupled(WorthQuerySettlementCoupledCandidate),
    /// The settlement writes no record that can own an output (it only
    /// creates fresh records or changes relation fields), so no producer
    /// couples. Nothing was consumed: the body and the coupling come back, and
    /// the body is judged and published as an ordinary settlement commit.
    Uncoupled {
        transaction: BranchBoundRelationalTransaction,
        coupling: worth_proof::AdmittedSettlementCoupling,
    },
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
    /// A settlement that writes no such source couples nothing and returns
    /// [`WorthQuerySettlementCoupling::Uncoupled`] with its body and coupling
    /// unconsumed. Any refusal (no installed owner, an authored assembly, an
    /// unadmitted coupling, a producer that fails or is refused, or a judgment
    /// the candidate fails) returns before the provider retains anything for
    /// the settlement. As for an authored root, the assembly's own writers are
    /// its caller's to abort.
    ///
    /// [`settlement_sources`]: super::settlement_sources::settlement_coupled_sources
    #[allow(clippy::too_many_arguments)]
    pub fn admit_settlement_coupled_candidate(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        transaction: BranchBoundRelationalTransaction,
        coupling: worth_proof::AdmittedSettlementCoupling,
        admitted_head: &ProductBranchObservation,
        assembly: &dyn CoupledProducerAssembly,
        factory: Option<&dyn crate::ports::PredicatePreparationFactoryPort>,
        dependent_sources: &[worth_relational::facade::identity::EntityId],
    ) -> Result<WorthQuerySettlementCoupling, WorthQueryInvariantExecutionFailure> {
        let publisher = self
            .graph
            .application_publication_ref()
            .ok_or_else(owner_failure)?;
        // A settlement is not an authored edit and has no authored stage:
        // Native refuses later stages under settlement custody, and Query must
        // not run an edit's assembly or stage any either.
        if assembly.is_authored_edit() || !assembly.authored_stage_sources().is_empty() {
            return Err(closure_failure("a settlement root authors no stage"));
        }
        let root = assembly
            .settlement_root()
            .ok_or_else(|| closure_failure("a settlement requires its own coupled root"))?;
        let decision = *coupling.decision();
        let (merged_source, kind) = admitted_head
            .settlement_source(&decision)
            .ok_or_else(|| closure_failure("settlement requires its admitted merge movement"))?;
        if transaction.basis() != admitted_head.basis().relational_basis() {
            return Err(closure_failure(
                "settlement belongs to a different merge target",
            ));
        }
        let movement = SettlementMove {
            decision,
            target: admitted_head.selected_commit().clone(),
            source: merged_source.clone(),
            kind,
        };
        let sources = self
            .graph
            .with_runtime(execution, |runtime| {
                super::settlement_sources::settlement_coupled_sources(
                    execution,
                    runtime,
                    &transaction,
                )
            })
            .map_err(map_source_observation_failure)?;
        if sources.is_empty() && dependent_sources.is_empty() {
            return Ok(WorthQuerySettlementCoupling::Uncoupled {
                transaction,
                coupling,
            });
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
                    (&sources, dependent_sources),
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
            .with_runtime(execution, |runtime| {
                self.candidate_executor.evaluate(
                    execution,
                    StagedCandidate {
                        runtime,
                        transaction: prepared,
                        managed_sources: factory.map(|factory| factory.as_context_factory()),
                    },
                )
            })
            .map_err(map_validation_failure)?;
        validate_owner_evidence(candidate.invariant_evidence(), &branch)?;
        // The settlement owns the one Native judgment; each producer member
        // admits its own contract and touches against it.
        let requirements = assembly.invariant_requirements(execution, self, &candidate)?;
        let closed = ClosedCoupledInvariantReceipts::admit_settlement(&candidate, &requirements)?;
        assembly.admit_validated(execution, self, &closed)?;
        drop(closed);
        let members = assembly.prepared_members();
        super::super::coupled_members::require_complete(execution, &candidate, &members)?;
        Ok(WorthQuerySettlementCoupling::Coupled(
            WorthQuerySettlementCoupledCandidate {
                movement,
                native: candidate,
                members,
                root_reads: root.take_candidate_read_support(),
            },
        ))
    }
}

fn map_source_observation_failure(
    denial: worth_relational::facade::change_source::RelationalObservationReadDenial,
) -> WorthQueryInvariantExecutionFailure {
    use worth_relational::facade::change_source::RelationalObservationReadDenial;
    use worth_relational::facade::transactions::{
        CommitExecutionDenial, CommitExecutionDenialKind,
    };
    match denial {
        RelationalObservationReadDenial::Execution(cause) => {
            super::super::invariant_execution_failure::map_execution_failure(
                CommitExecutionDenial {
                    kind: CommitExecutionDenialKind::Cause(cause),
                    partition_identity: None,
                },
            )
        }
        RelationalObservationReadDenial::ForeignObservation => {
            closure_failure("settlement coupled source basis belongs to another runtime")
        }
    }
}
