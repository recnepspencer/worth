use super::admission::interest;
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

mod adoption;
pub mod origin;
mod supersession;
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
    ) -> Result<
        (
            WorthQueryOutputDemandInterest,
            Option<super::SupersededSettlements>,
        ),
        WorthQueryOutputDemandDenial,
    > {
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

        let mut adopted = None;
        if newly_adopted {
            let predecessors = state.prepare_restored_predecessors(&key)?;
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
            let retired = state.install_restoration(
                &key,
                restored,
                settlement,
                prior_postings,
                prepared_record,
                successor_of.is_some(),
            )?;
            adopted = Some((predecessors, retired));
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
        let retired = adopted.map(|(predecessors, replaced)| {
            let retired = state.supersede_restored_predecessors(predecessors);
            (replaced, retired)
        });
        let cleanup = newly_adopted
            .then(|| state.take_optional_closed_cleanup())
            .flatten();
        drop(state);
        drop(retired);
        self.finish_foreign_cleanup(cleanup);
        let superseded = newly_adopted.then(|| {
            super::SupersededSettlements::new(
                self.clone(),
                std::sync::Arc::new(interest.key.clone()),
            )
        });
        Ok((interest, superseded))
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
}

mod court_doors_for_test;
