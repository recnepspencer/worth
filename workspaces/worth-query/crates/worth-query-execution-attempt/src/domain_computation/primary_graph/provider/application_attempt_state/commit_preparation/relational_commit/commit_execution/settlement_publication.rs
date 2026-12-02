//! Atomic coupled-member publication rooted in a merge settlement commit.
//!
//! A settlement is not an authored application attempt: it has no root attempt,
//! idempotency key, outcome, or root receipt. Its coupled producer members are
//! real registered writers whose lineage, invalidation currentness, output
//! witnesses, and durable accepted-output records commit atomically with the
//! merge commit.
use std::sync::{Arc, OnceLock};

use worth_execution::{ExecutionAllocationPolicy, ExecutionRequest};
use worth_query_execution_lineage::facade::ports::{
    CommittedProductPublicationInternalPort as _, PrimaryGraphIntegrationHandleInternalPort as _,
};
use worth_query_execution_runtime::facade::ports::{
    ProductPublicationBindingInternalPort as _, ProductPublicationReceiptInternalPort as _,
};
use worth_relational::facade::mvcc::{
    PreparedRelationalCommitCandidate, RelationalPreparedOutputPublications,
    ValidatedRelationalProposal,
};
use worth_relational::facade::transactions::CommitResult;
use worth_runtime_bridge::facade::BridgeLivePublicationWakes;
use worth_runtime_world::facade::{PlannedProductReferenceSuccessor, ProductBranchObservation};

use super::super::evidence_seal;
use super::durable_custody::QueryCandidatePreparationDenial as CandidateDenial;
use super::precommit_snapshot::WorthQueryPrecommitSnapshot;
use super::{consumed_output, correspondence, coupled, managed_views, publication, stops};
use crate::domain_computation::execution_runtime::product_world::{
    WorthQueryProductPublicationBinding, WorthQueryProductPublicationReceipt,
};
use crate::domain_computation::primary_graph::application_attempt::provider_binding::registration::provider_registration::candidate_read_support::CandidateReadSupports;
use crate::domain_computation::primary_graph::application_attempt::WorthQueryAdmittedApplicationEmissionBatch;
use crate::domain_computation::primary_graph::application_query::derived_view::{
    PredicatePreparationOwner, PredicatePreparationRetirement,
};
use crate::domain_computation::primary_graph::live_delivery::{
    WorthQueryLiveAdmissionDenial, WorthQueryLivePublicationReservation,
};
use crate::domain_computation::primary_graph::provider::invariant_execution::WorthQuerySettlementCoupledCandidate;
use crate::domain_computation::primary_graph::provider::pending_application_publication::{
    WorthQueryApplicationPublicationRecoveryReservation, WorthQueryPendingApplicationPublication,
};
use crate::domain_computation::primary_graph::provider::{
    CoupledApplicationMember, WorthQueryPrimaryGraphProvider,
};
use crate::domain_computation::primary_graph::WorthQueryCommittedProductPublication;
use crate::domain_computation::{
    WorthQueryProviderSessionCommitStop, WorthQueryProviderSessionFailure,
    WorthQueryProviderSessionProtocolStage,
};

/// Outcome of publishing a settlement-coupled commit.
pub struct WorthQueryPublishedSettlement {
    pub publication: WorthQueryCommittedProductPublication,
    pub wakes: BridgeLivePublicationWakes,
    pub committed: Arc<CommitResult>,
}

/// Typed denial from settlement-coupled preparation or post-commit cutover.
#[derive(Debug)]
pub enum WorthQuerySettlementPublicationDenial {
    /// Refused before any World commit effect occurred.
    PreEffect(WorthQueryProviderSessionFailure),
    /// Request or lineage prerequisite stopped before any World effect occurred.
    Stopped(WorthQueryProviderSessionCommitStop),
    /// World committed the merge, and post-commit publication paused in pending
    /// custody (`resume_pending_application_publication` completes it).
    PendingRecovery(WorthQueryProviderSessionFailure),
}

/// Pre-effect custody for a settlement-coupled commit: extracted producer
/// writers, retained settlement discovery reads, pending recovery reservation,
/// causality delivery reservation, and pre-commit snapshot.
///
/// Dropping this value before [`Self::finish_performed`] releases every
/// reservation, snapshot, prepared lineage slot, and extracted member attempt
/// without leaving pending state behind.
pub struct WorthQueryPreparedSettlementCommit {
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
            native,
            mut members,
            root_reads,
        } = candidate;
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
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        provider: &WorthQueryPrimaryGraphProvider,
        binding: &WorthQueryProductPublicationBinding,
        candidate: &mut PreparedRelationalCommitCandidate,
        allocation_policy: ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<(), WorthQuerySettlementPublicationDenial> {
        coupled::prepare_members(
            execution,
            provider,
            coupled::CoupledSupportRoot::Settlement(self.root_reads.retained()),
            &mut self.members,
            candidate,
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
        self.managed_views = managed_views::prepare(execution, provider, binding, candidate);
        Ok(())
    }

    /// Reserve each coupled producer's output lineage slot against World's
    /// planned successor before World commits.
    pub fn prepare_lineage(
        &mut self,
        provider: &WorthQueryPrimaryGraphProvider,
        planned: &PlannedProductReferenceSuccessor,
    ) -> Result<(), WorthQuerySettlementPublicationDenial> {
        coupled::prepare_lineage(provider, &mut self.members, planned).map_err(|denial| {
            use crate::domain_computation::provider_session::CommitDeferredPrimaryExt;
            WorthQuerySettlementPublicationDenial::Stopped(
                WorthQueryProviderSessionCommitStop::Deferred(
                    crate::domain_computation::WorthQueryProviderSessionCommitDeferred::required_prerequisite(
                        denial,
                        "settlement member output lineage could not reserve before World publication",
                    ),
                ),
            )
        })
    }

    /// Settle every coupled producer member and the settlement root atomically
    /// through pending publication custody after World performed the merge.
    pub fn finish_performed(
        mut self,
        execution: &ExecutionRequest<'_, '_>,
        provider: &WorthQueryPrimaryGraphProvider,
        receipt: WorthQueryProductPublicationReceipt,
        retired: &mut PredicatePreparationRetirement,
    ) -> Result<WorthQueryPublishedSettlement, WorthQuerySettlementPublicationDenial> {
        let next_basis = receipt
            .publication()
            .commit()
            .basis()
            .relational_basis()
            .clone();
        let committed = receipt
            .publication()
            .component_results()
            .retain_relational_commit_result()
            .expect("World performed a prepared Relational settlement candidate");
        if let Some(managed_views) = self.managed_views.take() {
            managed_views.apply(Some(&committed), &next_basis, &receipt);
        }
        coupled::finish_group_origins_into(
            &mut self.members,
            self.prepared_group_publications.take(),
            &committed,
        );
        let coupled_deletions = evidence_seal::postcommit_currentness::coupled_deletions::CoupledCommitDeletions::default();
        let wakes = Arc::new(OnceLock::new());
        let publication_result = provider.graph.with_runtime(execution, |runtime| {
            for member in &mut self.members {
                let mut session = coupled::build_member_session(
                    member,
                    self.before.as_snapshot(),
                    &next_basis,
                    &committed,
                    &receipt,
                    &coupled_deletions,
                );
                let evidence = evidence_seal::seal_on_runtime(execution, runtime, &mut session);
                let mut pending =
                    publication::prepare_pending(provider, runtime, session, evidence);
                pending.omit_shared_before_lease();
                member.pending = Some(pending);
            }
            let mut pending = WorthQueryPendingApplicationPublication::new_settlement(
                self.before.into_publication(),
                next_basis,
                Arc::clone(&committed),
                receipt.clone(),
                self.before_observation,
                self.delivery,
                Arc::clone(&wakes),
            );
            pending.retain_members(self.members, self.group_emissions);
            let result = provider.install_and_publish_application(
                execution,
                runtime,
                self.recovery,
                pending,
                &mut self.predicate,
                retired,
            );
            crate::relational_snapshot_release::release_query_snapshot(
                runtime,
                &committed.snapshot,
            );
            result
        });
        publication_result.map_err(WorthQuerySettlementPublicationDenial::PendingRecovery)?;
        let wakes = Arc::try_unwrap(wakes)
            .ok()
            .and_then(OnceLock::into_inner)
            .unwrap_or_default();
        Ok(WorthQueryPublishedSettlement {
            publication: WorthQueryCommittedProductPublication::from_receipt(receipt),
            wakes,
            committed,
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
