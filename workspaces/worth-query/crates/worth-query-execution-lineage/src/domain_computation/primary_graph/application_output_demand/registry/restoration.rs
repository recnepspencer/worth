use super::admission::interest;
use super::ready_backing::PreparedReadyBacking;
use super::supersede_predecessors;
use super::WorthQueryOutputDemandInterest;
use super::WorthQueryOutputDemandKey;
use super::WorthQueryOutputDemandRegistry;
use super::{
    DemandState, OutputRefreshPredecessor, WorthQueryAcceptedOutputAuthority,
    WorthQueryOutputAdvancement, WorthQueryOutputCheckpoint,
};

use crate::domain_computation::primary_graph::output_lineage::RecordedSettlementIdentity;
use crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial;
use crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind;

pub mod origin;
pub use origin::RestoredOutputOrigin;

#[derive(Clone)]
pub struct WorthQueryRestoredAcceptedOutput {
    pub origin: RestoredOutputOrigin,
    pub correspondence: std::sync::Arc<
        crate::domain_computation::primary_graph::WorthQueryApplicationOutputCorrespondence,
    >,
    pub observation:
        worth_runtime_world::facade::ProductBranchObservation,
    pub source_scope:
        worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding,
    pub source_identity:
        crate::domain_computation::primary_graph::application_query::WorthQueryCheckpointSourceIdentity,
    pub observed_source_facts:
        crate::domain_computation::primary_graph::application_checkpoint::facts::FactPayload,
    /// Only a reconstruction verified against the authentic recovered Native
    /// snapshot may populate this original-output witness.
    pub native_output_witness: Option<
        std::sync::Arc<std::sync::OnceLock<crate::domain_computation::primary_graph::output_lineage::SealedNativeOutputWitness>>,
    >,
}

impl WorthQueryRestoredAcceptedOutput {
    pub fn same_authority(&self, other: &Self) -> bool {
        self.origin.same_owner(&other.origin)
            && std::sync::Arc::ptr_eq(&self.correspondence, &other.correspondence)
            && self.observation == other.observation
            && self.source_scope == other.source_scope
            && self.source_identity == other.source_identity
            && self
                .observed_source_facts
                .same_backing(&other.observed_source_facts)
    }
    pub fn settlement_posture(
        &self,
    ) -> crate::domain_computation::primary_graph::application_attempt::output_settlement_posture::WorthQueryOutputSettlementPosture{
        use crate::domain_computation::primary_graph::application_attempt::output_settlement_posture::WorthQueryOutputSettlementPosture as Posture;
        match &self.origin {
            RestoredOutputOrigin::Checkpoint(checkpoint) => match checkpoint.posture {
                super::WorthQueryAcceptedOutputCheckpointPosture::Performed => {
                    Posture::RecoveredPerformed
                }
                super::WorthQueryAcceptedOutputCheckpointPosture::StableReused => {
                    Posture::RecoveredStableReused
                }
            },
        }
    }
}

impl WorthQueryOutputDemandRegistry {
    pub fn admit_restored(
        &self,
        requested_key: WorthQueryOutputDemandKey,
        source_scope: worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding,
        product_occurrence: worth_runtime_world::facade::ProductBranchIncarnation,
        admission_kind: super::DemandAdmissionKind,
        restored: super::WorthQueryRestoredAcceptedOutput,
        settlement: &std::sync::Arc<RecordedSettlementIdentity>,
        performed_source: Option<&worth_runtime_world::facade::CompositeCommitIdentity>,
        successor_of: Option<OutputRefreshPredecessor<'_>>,
    ) -> Result<(WorthQueryOutputDemandInterest, bool), WorthQueryOutputDemandDenial> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let joined =
            state.joinable_restoration(&requested_key, &restored, settlement, successor_of)?;
        let key = joined
            .as_deref()
            .cloned()
            .unwrap_or_else(|| requested_key.clone());
        if let Some(predecessor) = successor_of {
            predecessor.validate_stable_interest(
                self,
                &state,
                &key,
                source_scope,
                product_occurrence,
            )?;
        }

        let existing = state.records.get(&key);
        if existing.is_some_and(|record| {
            record.product_occurrence != product_occurrence
                || record.source_scope != Some(source_scope)
        }) {
            return Err(WorthQueryOutputDemandDenial::new(
                WorthQueryOutputDemandDenialKind::ForeignSource,
                "restored output identity belongs to another source scope or occurrence",
            ));
        }
        let newly_adopted = joined.is_none();
        let prior_postings = existing
            .filter(|_| newly_adopted)
            .map(restorable_posting_count)
            .transpose()?
            .unwrap_or_default();
        let new_row = existing.is_none();
        let performed = performed_source
            .map(|commit| {
                state.prepare_performed_join(
                    &requested_key,
                    &key,
                    commit,
                    source_scope,
                    product_occurrence,
                )
            })
            .transpose()?;

        let required_member = state.prepare_required_member(&key)?;

        let mut retired = None;
        if newly_adopted {
            let prepared_record = new_row
                .then(|| {
                    state.prepare_new_record(
                        &key,
                        performed_source,
                        product_occurrence,
                        source_scope,
                        None,
                    )
                })
                .transpose()?;
            let mut posting = state.prepare_restored_posting(settlement, prior_postings)?;
            let supersession = if successor_of.is_some() {
                super::supersession::reject_older_successor(&state, &requested_key)
            } else {
                supersede_predecessors(&mut state, &requested_key)
            };
            if let Err(denial) = supersession {
                state.defer_cancelled_settlement_vacancy(posting.cleanup);
                return Err(denial);
            }

            let completion = super::WorthQueryCompletedOutputDemand {
                authority: WorthQueryAcceptedOutputAuthority::Restored(restored),
                readiness:
                    super::super::WorthQueryOutputReadinessDeliveryEvidence::without_execution(),
            };
            let mut restored_progress = super::WorthQueryOutputProgress::restored(
                PreparedReadyBacking::new().complete(completion),
            );
            if let Some(prepared) = prepared_record {
                state.install_prepared_record(prepared);
            }
            let mut record = state
                .records
                .get_mut(&key)
                .expect("restored record is installed");
            if let DemandState::Output(previous) = &record.state {
                restored_progress.next_claim = previous.next_claim;
            }
            // Existing dependents retain their old settlement addresses until
            // the regular settlement retirement path releases those postings.
            posting.settlements.append(&mut record.settlements);
            posting.settlements.push(std::sync::Arc::clone(settlement));
            record.settlements = posting.settlements;
            record.required_stop = None;
            retired = Some((
                std::mem::replace(&mut record.state, DemandState::Output(restored_progress)),
                record.performed_source.take(),
                record.successor_of.take(),
                record.held_successor.take(),
            ));
            record.wake.notify();
            record.finish();
            super::settlement_index::SettlementIndex::fill_prepared(
                &posting.posting,
                settlement,
                std::sync::Arc::clone(settlement),
                std::sync::Arc::new(key.clone()),
            );
        }
        if let Some(join) = performed {
            state.install_performed_join(&key, join);
        }
        let mut record = state
            .records
            .get_mut(&key)
            .expect("restored record is installed");
        record.interests = record.interests.saturating_add(1);
        record.required_interests += usize::from(admission_kind.is_required());
        let interest = interest(self, key, &record, admission_kind.is_required());
        record.finish();
        state.install_required_member(required_member);
        drop(state);
        drop(retired);
        Ok((interest, newly_adopted))
    }
}

fn restorable_posting_count(
    record: &super::DemandRecord,
) -> Result<usize, WorthQueryOutputDemandDenial> {
    if let DemandState::Failed(denial) = &record.state {
        return Err(denial.clone());
    }
    if record.prepared_prerequisite_claims != 0
        || !(matches!(record.state, DemandState::Admitted) || idle_ready(&record.state).is_some())
    {
        return Err(WorthQueryOutputDemandDenial::new(
            WorthQueryOutputDemandDenialKind::SchedulingDeferred,
            "another advance holds the selected output demand",
        ));
    }
    Ok(record.settlements.len())
}

fn idle_ready(state: &DemandState) -> Option<&super::ReadyCompletion> {
    let DemandState::Output(output) = state else {
        return None;
    };
    match (output.advancement(), output.checkpoint.as_ref()) {
        (WorthQueryOutputAdvancement::Idle, Some(WorthQueryOutputCheckpoint::Ready(ready))) => {
            Some(ready)
        }
        _ => None,
    }
}

/// A restored row's posting, prepared before the row is installed.
struct PreparedRestoredPosting {
    posting: super::settlement_index::Posting,
    cleanup: Box<super::settlement_index::PendingVacancyCleanup>,
    settlements: Vec<std::sync::Arc<RecordedSettlementIdentity>>,
}

impl super::DemandRegistryState {
    fn joinable_restoration(
        &self,
        requested: &WorthQueryOutputDemandKey,
        restored: &WorthQueryRestoredAcceptedOutput,
        settlement: &RecordedSettlementIdentity,
        successor_of: Option<OutputRefreshPredecessor<'_>>,
    ) -> Result<Option<std::sync::Arc<WorthQueryOutputDemandKey>>, WorthQueryOutputDemandDenial>
    {
        // A semantic source can outlive several publications. The exact
        // posting must still back the row's Ready, even if the new admission
        // decoded its verified facts into a different allocation.
        let posted = self.settlement_keys.get_exact_admitted(settlement)?;
        Ok(posted.filter(|key| {
            let Some(record) = self.records.get(key.as_ref()) else {
                return false;
            };
            let Some(ready) = idle_ready(&record.state) else {
                return false;
            };
            let WorthQueryAcceptedOutputAuthority::Restored(accepted) = &ready.authority else {
                return false;
            };
            key.same_semantic_source(requested)
                && record
                    .settlements
                    .last()
                    .is_some_and(|latest| latest.as_ref() == settlement)
                && accepted.observation == restored.observation
                && std::sync::Arc::ptr_eq(&accepted.correspondence, &restored.correspondence)
                && !successor_of.is_some_and(|prior| prior.matches_ready(&ready.authority))
        }))
    }

    /// No publication of this registry posts a restored output's settlement,
    /// so its row posts it at admission. A dependent then claims it as it
    /// claims a published one, and retiring the row retires its marks.
    fn prepare_restored_posting(
        &mut self,
        settlement: &std::sync::Arc<RecordedSettlementIdentity>,
        prior_postings: usize,
    ) -> Result<PreparedRestoredPosting, WorthQueryOutputDemandDenial> {
        let capacity = || {
            WorthQueryOutputDemandDenial::new(
                WorthQueryOutputDemandDenialKind::RetentionBudgetExceeded,
                "restored output posting exceeds registry custody capacity",
            )
        };
        let mut settlements = Vec::new();
        settlements
            .try_reserve_exact(prior_postings.checked_add(1).ok_or_else(capacity)?)
            .map_err(|_| capacity())?;
        let (posting, cleanup) = self.reserve_settlement_vacancy(settlement)?;
        Ok(PreparedRestoredPosting {
            posting,
            cleanup,
            settlements,
        })
    }
}

mod court_doors_for_test;
