//! Own one applied proposal round while the transaction keeps unique authority.
use super::proposal_sequence::ReservedProposalCoordinates;
use super::proposal_source::RelationalProposalSource;
use crate::authority::commit::phases::applied_mutation::AppliedDraftCustody;
use crate::authority::commit::phases::prepare::PreparedWorkingStateScope;
use crate::authority::commit::pipeline::{CommitPhaseBacking, CommitPhaseReservation};
use crate::mvcc::validation::proposal_identity::RelationalMutationProposalIdentity;
use crate::mvcc::BranchBoundRelationalTransaction;
use crate::mvcc::RelationalTransactionValidationInput;
use crate::runtime::RelationalPreparationRuntime;
use crate::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use worth_relational_publication::internal_port::authority::commit::structural_summary::CommitStructuralSummaryFieldsPort as _;

pub(super) struct PreparedProposalRound {
    pub(super) prepared: PreparedWorkingStateScope,
    pub(super) mutation: AppliedDraftCustody,
    pub(super) identity: RelationalMutationProposalIdentity,
    pub(super) validation_input: RelationalTransactionValidationInput,
    pub(super) unique_fields: worth_relational_mutation::internal_port::validation::unique_field_probes::UniqueFieldProbeBatch,
    pub(super) invariants: crate::validation::engine::InvariantExecutionResult,
}

impl RelationalPreparationRuntime {
    pub(crate) fn stage_home_target_preflight_partitions(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        transaction: &mut BranchBoundRelationalTransaction,
        prior_staged_partitions: &std::collections::BTreeMap<
            crate::identity::data::PartitionId,
            crate::storage::overlay::PartitionState,
        >,
    ) -> Result<
        (
            crate::identity::data::VersionId,
            crate::runtime::RuntimeSymbolTable,
            std::collections::BTreeMap<
                crate::identity::data::PartitionId,
                (
                    crate::storage::overlay::PartitionState,
                    crate::storage::overlay::PartitionMutationJournal,
                ),
            >,
        ),
        TransactionCommitError,
    > {
        let basis = transaction.basis.clone();
        let selected =
            crate::branch::root_selection::SelectedRelationalBranchState::from_admitted_basis(
                &basis,
            );
        let source = RelationalProposalSource::Transaction;
        let mut reserved = ReservedProposalCoordinates::default();
        crate::storage::residency::probe_head(
            execution,
            &selected.with_symbol_admission(&self.services.symbols),
            |partitions| {
                let overlay_view =
                    worth_relational_storage::internal_port::storage::overlay::access::OverlayStateView::new(
                        partitions,
                        prior_staged_partitions,
                    );
                let round = self.preparation_round();
                let read = crate::branch::selected_read::SelectedRelationalBranchRead::in_round(
                    &selected,
                    if prior_staged_partitions.is_empty() {
                        partitions
                    } else {
                        &overlay_view
                    },
                );
                crate::authority::commit::preparation::probe_symbol_rounds(
                    execution,
                    &round,
                    &basis,
                    |symbols, round| {
                        transaction.with_funded_preparation_overlay(execution, |transaction| {
                            super::proposal_candidate::prepare(
                                round,
                                execution,
                                transaction,
                                &source,
                                read,
                                None,
                                symbols,
                                round,
                                &mut reserved,
                            )
                            .map(|candidate| candidate.into_inner().into_staged_partitions())
                        })
                    },
                )
            },
        )
        .map_err(|failure| {
            crate::authority::commit::preparation::storage_denial::storage_read_denial(
                &basis, failure,
            )
        })?
    }

    pub(super) fn prepare_proposal_round(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        transaction: &mut BranchBoundRelationalTransaction,
        source: &RelationalProposalSource,
        context: Option<&dyn crate::validation::candidate_source::ManagedIndexSourceContextFactory>,
    ) -> Result<CommitPhaseBacking<PreparedProposalRound>, TransactionCommitError> {
        let _cleanup =
            crate::authority::commit::phases::applied_mutation::CoupledPreparationCleanup::new(
                transaction.authored_coupling.as_ref(),
            );
        let basis = transaction.basis.clone();
        let selected =
            crate::branch::root_selection::SelectedRelationalBranchState::from_admitted_basis(
                &basis,
            );
        let mut reserved = ReservedProposalCoordinates::default();
        let (mut answer, round) = crate::storage::residency::probe_head(
            execution,
            &selected.with_symbol_admission(&self.services.symbols),
            |partitions| {
                let round = self
                    .preparation_round()
                    .with_authored_coupling(transaction.authored_coupling.clone());
                let read = crate::branch::selected_read::SelectedRelationalBranchRead::in_round(
                    &selected, partitions,
                );
                let answer = round.prepare_proposal_symbol_round(
                    execution,
                    transaction,
                    source,
                    read,
                    context,
                    &mut reserved,
                );
                (answer, round)
            },
        )
        .map_err(|failure| {
            crate::authority::commit::preparation::storage_denial::storage_read_denial(
                &basis, failure,
            )
        })?;
        if let Ok(prepared) = &answer {
            crate::execution::transaction_stage(
                execution,
                self.commit_work_budget.as_ref(),
                || {
                    self.mirror_residency
                        .demand_head(
                            execution,
                            &self.services.symbols,
                            basis.identity().branch_id(),
                            prepared
                                .value()
                                .prepared
                                .structural_summary
                                .touched_partitions()
                                .iter()
                                .copied()
                                // A sparse-prepared region publishes layered;
                                // its mirror entry is replaced, never warmed.
                                .filter(|id| !selected.holds_sparse_custody(*id)),
                        )
                        .map_err(|failure| {
                            crate::authority::commit::preparation::storage_denial::storage_read_denial(
                                &basis, failure,
                            )
                        })
                },
            )?;
        }
        self.settle_preparation_round(&round);
        if let Ok(prepared) = &mut answer {
            prepared.value_mut().mutation.accept_probes();
        }
        answer
    }

    fn prepare_proposal_symbol_round(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        transaction: &mut BranchBoundRelationalTransaction,
        source: &RelationalProposalSource,
        selected: crate::branch::SelectedRelationalBranchRead<'_>,
        context: Option<&dyn crate::validation::candidate_source::ManagedIndexSourceContextFactory>,
        reserved: &mut ReservedProposalCoordinates,
    ) -> Result<CommitPhaseBacking<PreparedProposalRound>, TransactionCommitError> {
        let basis = transaction.basis.clone();
        crate::authority::commit::preparation::probe_symbol_rounds(
            execution,
            self,
            &basis,
            |symbols, round| {
                transaction.with_funded_preparation_overlay(execution, |transaction| {
                    let storage = CommitPhaseReservation::prepare(execution)?;
                    let candidate = super::proposal_candidate::prepare(
                        self,
                        execution,
                        transaction,
                        source,
                        selected,
                        context,
                        symbols,
                        round,
                        reserved,
                    )?;
                    super::proposal_candidate::validate(
                        execution, selected, round, candidate, storage,
                    )
                })
            },
        )
    }
}
