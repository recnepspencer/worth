//! Install a restored Ready and its exact settlement posting under one guard.
use std::sync::Arc;

use super::super::{
    held_successor::HeldRequiredSuccessor,
    ready_backing::PreparedReadyBacking,
    record_preparation::PreparedRecord,
    settlement_index::SettlementIndex,
    succession::Succession,
    supersession::{reject_older_successor, supersede_predecessors_matching},
    DemandRegistryState, WorthQueryCompletedOutputDemand, WorthQueryOutputProgress,
    WorthQueryRetainedOutputDemandSource,
};
use super::*;

pub(super) struct DisplacedRestoration {
    _state: DemandState,
    _source: Option<WorthQueryRetainedOutputDemandSource>,
    _succession: Option<Succession>,
    _held_successor: Option<HeldRequiredSuccessor>,
    _prerequisites: Vec<Arc<WorthQueryOutputDemandKey>>,
}

impl DemandRegistryState {
    pub(super) fn install_restoration(
        &mut self,
        key: &WorthQueryOutputDemandKey,
        restored: WorthQueryRestoredAcceptedOutput,
        settlement: &Arc<RecordedSettlementIdentity>,
        prior_postings: usize,
        prepared_record: Option<PreparedRecord>,
        refresh: bool,
    ) -> Result<DisplacedRestoration, WorthQueryOutputDemandDenial> {
        let mut posting = self.prepare_restored_posting(settlement, prior_postings)?;
        let supersession = if refresh {
            reject_older_successor(self, key)
        } else {
            // The restoration has already prepared same-meaning predecessors
            // for handoff after the new Ready is installed.
            supersede_predecessors_matching(self, key, |prior| !prior.same_semantic_source(key))
        };
        if let Err(denial) = supersession {
            self.defer_cancelled_settlement_vacancy(posting.cleanup);
            return Err(denial);
        }

        let completion = WorthQueryCompletedOutputDemand {
            authority: WorthQueryAcceptedOutputAuthority::Restored(restored),
            readiness:
                super::super::super::WorthQueryOutputReadinessDeliveryEvidence::without_execution(),
        };
        let mut restored_progress =
            WorthQueryOutputProgress::restored(PreparedReadyBacking::new().complete(completion));
        let prerequisites = if let Some(prepared) = prepared_record {
            self.install_prepared_record(prepared);
            Vec::new()
        } else {
            self.release_displaced_prerequisites(key)
        };
        let mut record = self
            .records
            .get_mut(key)
            .expect("restored record is installed");
        if let DemandState::Output(previous) = &record.state {
            restored_progress.next_claim = previous.next_claim;
        }
        // Incoming reads still resolve exact older settlements until the
        // invalidation owner retires them after this restoration is marked.
        posting.settlements.append(&mut record.settlements);
        posting.settlements.push(Arc::clone(settlement));
        record.settlements = posting.settlements;
        record.required_stop = None;
        let retired = DisplacedRestoration {
            _state: std::mem::replace(&mut record.state, DemandState::Output(restored_progress)),
            _source: record.performed_source.take(),
            _succession: record.successor_of.take(),
            _held_successor: record.held_successor.take(),
            _prerequisites: prerequisites,
        };
        record.wake.notify();
        record.finish();
        SettlementIndex::fill_prepared(
            &posting.posting,
            settlement,
            Arc::clone(settlement),
            Arc::new(key.clone()),
        );
        Ok(retired)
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

/// A restored row's posting, prepared before the row is installed.
struct PreparedRestoredPosting {
    posting: super::super::settlement_index::Posting,
    cleanup: Box<super::super::settlement_index::PendingVacancyCleanup>,
    settlements: Vec<std::sync::Arc<RecordedSettlementIdentity>>,
}
