//! Atomic coupled-member publication rooted in a merge settlement commit.
//!
//! A settlement is not an authored application attempt: it has no root attempt,
//! idempotency key, outcome, or root receipt. Its coupled producer members are
//! real registered writers whose lineage, invalidation currentness, output
//! witnesses, and durable accepted-output records commit atomically with the
//! merge commit.
use std::sync::Arc;

use worth_execution::{ExecutionAllocationPolicy, ExecutionRequest};
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;
use worth_relational::facade::mvcc::{
    PreparedRelationalCommitCandidate, RelationalPreparedOutputPublications,
    ValidatedRelationalProposal,
};
use worth_relational::facade::transactions::CommitResult;
use worth_runtime_world::facade::{
    PerformedCompositePublication, PlannedProductReferenceSuccessor, ProductBranchObservation,
};

use super::durable_custody::QueryCandidatePreparationDenial as CandidateDenial;
use super::precommit_snapshot::WorthQueryPrecommitSnapshot;
use super::{consumed_output, correspondence, coupled, managed_views, stops};
use crate::domain_computation::execution_runtime::product_world::{
    WorthQueryProductPublicationBinding, WorthQueryReservedProductPublicationReceipt,
};
use crate::domain_computation::primary_graph::application_attempt::provider_binding::registration::provider_registration::candidate_read_support::CandidateReadSupports;
use crate::domain_computation::primary_graph::application_attempt::WorthQueryAdmittedApplicationEmissionBatch;
use crate::domain_computation::primary_graph::application_query::derived_view::{
    PredicatePreparationOwner,
};
use crate::domain_computation::primary_graph::live_delivery::WorthQueryLivePublicationReservation;
use worth_query_execution_contracts::facade::WorthQueryLiveAdmissionDenial;
use crate::domain_computation::primary_graph::provider::invariant_execution::WorthQuerySettlementCoupledCandidate;
use crate::domain_computation::primary_graph::provider::pending_application_publication::{
    WorthQueryApplicationPublicationRecoveryReservation,
};
use crate::domain_computation::primary_graph::provider::{
    CoupledApplicationMember, WorthQueryPrimaryGraphProvider,
};
use crate::domain_computation::primary_graph::WorthQueryCommittedProductPublication;
use crate::domain_computation::{
    WorthQueryProviderSessionCommitStop, WorthQueryProviderSessionFailure,
    WorthQueryProviderSessionProtocolStage,
};

/// Typed denial from settlement-coupled preparation or post-commit cutover.
#[derive(Debug)]
pub enum WorthQuerySettlementPublicationDenial {
    /// Refused before any World commit effect occurred.
    PreEffect(WorthQueryProviderSessionFailure),
    /// Request or lineage prerequisite stopped before any World effect occurred.
    Stopped(WorthQueryProviderSessionCommitStop),
    /// World committed the merge, and post-commit publication paused in pending
    /// custody (`resume_pending_application_publication` completes it).
    PendingRecovery {
        cause: WorthQueryProviderSessionFailure,
        completion: WorthQuerySettlementCompletion,
    },
    /// The World delivery does not belong to this reserved Relational candidate.
    ForeignPerformed(
        Box<(
            WorthQueryReservedSettlementCommit,
            PerformedCompositePublication,
        )>,
    ),
}

/// Pre-effect custody for a settlement-coupled commit: extracted producer
/// writers, retained settlement discovery reads, pending recovery reservation,
/// causality delivery reservation, and pre-commit snapshot.
///
/// Dropping this value before publication releases every
/// reservation, snapshot, prepared lineage slot, and extracted member attempt
/// without leaving pending state behind.
pub struct WorthQueryPreparedSettlementCommit {
    transaction: worth_relational::facade::transactions::TransactionId,
    movement: crate::domain_computation::primary_graph::provider::invariant_execution::settlement_coupling::SettlementMove,
    members: Vec<CoupledApplicationMember>,
    root_reads: CandidateReadSupports,
    predicate: Option<PredicatePreparationOwner>,
    group_emissions: Option<WorthQueryAdmittedApplicationEmissionBatch>,
    before: WorthQueryPrecommitSnapshot,
    before_observation: ProductBranchObservation,
    recovery: WorthQueryApplicationPublicationRecoveryReservation,
    delivery: WorthQueryLivePublicationReservation,
    prepared_group_publications: Option<RelationalPreparedOutputPublications>,
    managed_views: Option<managed_views::PreparedViewPublication>,
}

/// Query custody after qualifying the exact Native candidate.
pub struct WorthQueryQualifiedSettlementCommit {
    prepared: WorthQueryPreparedSettlementCommit,
    commit: worth_relational::facade::history::CommitId,
}

/// Query custody with all lineage slots reserved for one World attempt.
pub struct WorthQueryReservedSettlementCommit {
    qualified: WorthQueryQualifiedSettlementCommit,
    planned: PlannedProductReferenceSuccessor,
    receipt: WorthQueryReservedProductPublicationReceipt,
    completion: WorthQuerySettlementCompletion,
}

impl std::fmt::Debug for WorthQueryReservedSettlementCommit {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryReservedSettlementCommit")
            .field("commit", &self.qualified.commit)
            .finish_non_exhaustive()
    }
}

mod checkpoint_seed;
mod completion;
mod receipt;
pub use receipt::{WorthQueryPublishedSettlement, WorthQuerySettlementCompletion};

impl WorthQueryPreparedSettlementCommit {
    /// Extract all registered coupled producer members atomically and reserve
    /// pre-effect custody before contacting World. Returns the validated Native
    /// proposal alongside the prepared Query custody.
    pub fn prepare(
        execution: &ExecutionRequest<'_, '_>,
        provider: &WorthQueryPrimaryGraphProvider,
        binding: &WorthQueryProductPublicationBinding,
        candidate: WorthQuerySettlementCoupledCandidate,
        predicate: Option<PredicatePreparationOwner>,
        allocation_policy: ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<(ValidatedRelationalProposal, Self), WorthQuerySettlementPublicationDenial> {
        let WorthQuerySettlementCoupledCandidate {
            movement,
            native,
            mut members,
            root_reads,
        } = candidate;
        if !movement.matches(binding.observation()) {
            return Err(WorthQuerySettlementPublicationDenial::PreEffect(
                pre_effect_failure("settlement candidate belongs to a different merge move"),
            ));
        }
        let transaction = native.proposal_identity().transaction_id();
        let attempts = provider.attempts.clone();
        let extracted = {
            provider
                .attempts
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take_settlement_members(&mut members, attempts)
        };
        if !extracted {
            return Err(WorthQuerySettlementPublicationDenial::PreEffect(
                pre_effect_failure(
                    "settlement coupled members lost their exact registered producer attempts",
                ),
            ));
        }
        super::super::super::coupled::prepare(
            &mut members,
            &native,
            execution,
            provider.graph.layout_ref(),
            allocation_policy,
        )
        .map_err(WorthQuerySettlementPublicationDenial::PreEffect)?;
        let group_emissions = coupled::prepare_settlement_emissions(execution, &members)
            .map_err(WorthQuerySettlementPublicationDenial::Stopped)?;
        let before_observation = binding.observation().clone();
        let recovery = provider
            .reserve_application_publication_recovery(&before_observation, None)
            .map_err(|detail| {
                WorthQuerySettlementPublicationDenial::PreEffect(pre_effect_failure(detail))
            })?;
        let delivery = provider
            .reserve_application_commit_causality(execution, &before_observation)
            .map_err(live_admission_denial)?;
        let before = WorthQueryPrecommitSnapshot::acquire(
            execution,
            provider.graph.clone(),
            before_observation.basis().relational_basis(),
        )
        .map_err(|denial| {
            WorthQuerySettlementPublicationDenial::PreEffect(
                crate::domain_computation::primary_graph::provider::session_commit::snapshot_admission_failure(
                    WorthQueryProviderSessionProtocolStage::Commit,
                    denial.into(),
                    "settlement publication could not retain its exact pre-commit basis",
                ),
            )
        })?;
        Ok((
            native,
            Self {
                transaction,
                movement,
                members,
                root_reads,
                predicate,
                group_emissions,
                before,
                before_observation,
                recovery,
                delivery,
                prepared_group_publications: None,
                managed_views: None,
            },
        ))
    }

    /// Qualify final read support for the settlement root and every coupled
    /// producer, rank consumption order, prepare Native output publications,
    /// admit member correspondence, and prepare managed views before World
    /// commits.
    pub fn prepare_candidate(
        mut self,
        execution: &ExecutionRequest<'_, '_>,
        provider: &WorthQueryPrimaryGraphProvider,
        binding: &WorthQueryProductPublicationBinding,
        mut candidate: PreparedRelationalCommitCandidate,
        allocation_policy: ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<
        (
            PreparedRelationalCommitCandidate,
            WorthQueryQualifiedSettlementCommit,
        ),
        WorthQuerySettlementPublicationDenial,
    > {
        let commit = candidate
            .prepared_commit_id()
            .filter(|_| candidate.transaction_id() == self.transaction)
            .ok_or_else(|| {
                WorthQuerySettlementPublicationDenial::PreEffect(pre_effect_failure(
                    "settlement qualification needs its exact Native candidate",
                ))
            })?;
        coupled::prepare_members(
            execution,
            provider,
            coupled::CoupledSupportRoot::Settlement(self.root_reads.retained()),
            &mut self.members,
            &mut candidate,
            self.before.as_snapshot(),
            allocation_policy,
        )
        .map_err(candidate_denial)?;
        self.prepared_group_publications = if self.members.is_empty() {
            None
        } else {
            let publication = provider
                .graph
                .application_publication_ref()
                .ok_or_else(|| {
                    WorthQuerySettlementPublicationDenial::PreEffect(pre_effect_failure(
                        "settlement output preparation requires the installed group issuer",
                    ))
                })?;
            Some(
                candidate
                    .prepare_required_output_publications(execution, &publication.native)
                    .map_err(|cause| candidate_denial(CandidateDenial::Native(cause)))?,
            )
        };
        if let Some(prepared) = self.prepared_group_publications.as_ref() {
            correspondence::admit_members(&mut self.members, prepared)
                .map_err(|cause| candidate_denial(CandidateDenial::Correspondence(cause)))?;
        }
        self.managed_views = managed_views::prepare(execution, provider, binding, &candidate);
        Ok((
            candidate,
            WorthQueryQualifiedSettlementCommit {
                prepared: self,
                commit,
            },
        ))
    }
}

impl WorthQueryReservedSettlementCommit {
    /// Carries the settlement members' leases into the same World publication.
    pub fn take_blob_promotion(&mut self) -> Option<worth_runtime_world::facade::BlobPromotion> {
        coupled::blobs::take_promotions(None, &mut self.qualified.prepared.members)
    }
}

impl WorthQueryQualifiedSettlementCommit {
    /// Reserve each coupled producer's output lineage slot against World's
    /// planned successor before World commits.
    pub fn prepare_lineage(
        mut self,
        provider: &WorthQueryPrimaryGraphProvider,
        planned: &PlannedProductReferenceSuccessor,
        binding: &WorthQueryProductPublicationBinding,
    ) -> Result<WorthQueryReservedSettlementCommit, WorthQuerySettlementPublicationDenial> {
        if !self.prepared.movement.matches_planned(planned)
            || !self.prepared.movement.matches(binding.observation())
        {
            return Err(WorthQuerySettlementPublicationDenial::PreEffect(
                pre_effect_failure(
                    "settlement lineage requires the exact admitted World reservation",
                ),
            ));
        }
        let receipt = WorthQueryReservedProductPublicationReceipt::new(
            binding.root_identity(),
            planned.recovery_handle().clone(),
            true,
            false,
            false,
        );
        coupled::prepare_lineage(provider, &mut self.prepared.members, planned).map_err(|denial| {
            use crate::domain_computation::provider_session::CommitDeferredPrimaryExt;
            WorthQuerySettlementPublicationDenial::Stopped(
                WorthQueryProviderSessionCommitStop::Deferred(
                    crate::domain_computation::WorthQueryProviderSessionCommitDeferred::required_prerequisite(
                        denial,
                        "settlement member output lineage could not reserve before World publication",
                    ),
                ),
            )
        })?;
        Ok(WorthQueryReservedSettlementCommit {
            qualified: self,
            planned: planned.clone(),
            receipt,
            completion: WorthQuerySettlementCompletion::default(),
        })
    }
}

fn pre_effect_failure(detail: &'static str) -> WorthQueryProviderSessionFailure {
    crate::domain_computation::primary_graph::provider::session_commit::provider_failure(
        WorthQueryProviderSessionProtocolStage::Commit,
        detail,
    )
}

fn live_admission_denial(
    denial: WorthQueryLiveAdmissionDenial,
) -> WorthQuerySettlementPublicationDenial {
    match denial {
        WorthQueryLiveAdmissionDenial::Execution(cause) => {
            WorthQuerySettlementPublicationDenial::Stopped(
                crate::domain_computation::primary_graph::provider::relational_execution_denial::relational_execution_stop(cause, None),
            )
        }
        WorthQueryLiveAdmissionDenial::Unavailable(detail) => {
            WorthQuerySettlementPublicationDenial::PreEffect(pre_effect_failure(detail))
        }
    }
}

fn candidate_denial(cause: CandidateDenial) -> WorthQuerySettlementPublicationDenial {
    let stop = match cause {
        CandidateDenial::MissingCustody(detail) => {
            WorthQueryProviderSessionCommitStop::PreEffectDenied(pre_effect_failure(detail))
        }
        CandidateDenial::ConsumedOutput(cause) => consumed_output::memory_stop(cause),
        CandidateDenial::CoupledSupport(cause) => cause.into_memory_stop(),
        CandidateDenial::Dispatch(cause) => return live_admission_denial(cause),
        CandidateDenial::Correspondence(cause) => cause.into_memory_stop(),
        CandidateDenial::Native(error) => stops::transaction_commit_stop(error),
        CandidateDenial::ManagedSource(cause) => cause.into_memory_stop(),
        CandidateDenial::OutputWitness(stop) => stops::native_output_witness_stop(stop),
        CandidateDenial::SourceFacts(cause) => stops::source_rebase_preparation_stop(cause),
        CandidateDenial::Index(cause) => stops::index_preparation_stop(cause),
        CandidateDenial::TouchedRecords(cause) => cause.into_memory_stop(),
    };
    WorthQuerySettlementPublicationDenial::Stopped(stop)
}
