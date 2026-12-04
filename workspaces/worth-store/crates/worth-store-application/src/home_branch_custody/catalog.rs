//! One writer over the recorded branch custody.
use super::import_vocabulary::HomeImportedReview;
use super::ledger::CustodyLedger;
use super::occurrences::HomeMergeOccurrence;
use super::record::{self, CustodyRecord, MAXIMUM_FRAME_BYTES};
use super::record_decode::decode;
use super::vocabulary::{
    HomeBranchAudit, HomeCommitProvenance, HomeCustodyPrincipal, HomePromotionEntry,
    HomePromotionIntent, HomePromotionKey, HomeReviewEntry, HomeReviewId, HomeReviewOpening,
};
use super::HomeBranchCustodyDenial as Denial;
use crate::query_journal::{ApplicationQueryJournal, QueryJournalPublicationOutcome as Physical};
use std::collections::BTreeSet;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::HomeIdentity;
use worth_runtime_world::facade::PinId;
use worth_store::physical_runtime::ServingPhysicalRuntime;

/// Every review, promotion, provenance and audit record of one Home. A
/// Directory Home records each before it returns; a Memory Home keeps them
/// while it is open.
pub struct HomeBranchCustody {
    home: HomeIdentity,
    pub(crate) review_frontiers: crate::home_retention::review::ReviewFrontierOwner,
    journal: Option<ApplicationQueryJournal>,
    state: Mutex<Option<CustodyState>>,
    recorded: Condvar,
}

#[derive(Default)]
struct CustodyState {
    ledger: CustodyLedger,
    /// The one record whose physical fate its request did not learn.
    unresolved: Option<CustodyRecord>,
    review_pin_releases: BTreeSet<PinId>,
}

mod review_frontiers;
mod transitions;

impl std::fmt::Debug for HomeBranchCustody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HomeBranchCustody")
            .field("home", &self.home)
            .finish_non_exhaustive()
    }
}

impl HomeBranchCustody {
    pub(crate) fn directory(
        serving: &Arc<ServingPhysicalRuntime>,
        home: HomeIdentity,
        forks: Arc<crate::HomeForkCatalog>,
    ) -> Self {
        let journal = ApplicationQueryJournal::new(serving, super::HOME_BRANCH_CUSTODY_JOURNAL);
        Self {
            home,
            journal: Some(journal),
            review_frontiers: crate::home_retention::review::ReviewFrontierOwner::Directory(forks),
            state: Mutex::new(None),
            recorded: Condvar::new(),
        }
    }

    pub fn memory(home: HomeIdentity, retention: crate::VolatileHomeRetention) -> Self {
        Self {
            home,
            journal: None,
            review_frontiers: crate::home_retention::review::ReviewFrontierOwner::Memory(retention),
            state: Mutex::new(Some(CustodyState::default())),
            recorded: Condvar::new(),
        }
    }

    /// Fold the whole recorded custody, once, before the Home serves.
    pub fn readmit(&self, request: &ExecutionRequest<'_, '_>) -> Result<(), Denial> {
        let mut slot = self.state();
        let Some(journal) = &self.journal else {
            return Ok(());
        };
        if slot.is_some() {
            return Ok(());
        }
        let mut ledger = CustodyLedger::default();
        loop {
            let position = ledger.position().checked_add(1).ok_or(Denial::Malformed)?;
            let Some(frame) = journal.read_frame(request, position, MAXIMUM_FRAME_BYTES)? else {
                break;
            };
            let record = decode(self.home, position, &frame)?;
            ledger.apply(position, record::digest(&frame), record)?;
        }
        journal.admit_prefix(ledger.position(), ledger.digest(), request)?;
        *slot = Some(CustodyState {
            ledger,
            ..CustodyState::default()
        });
        Ok(())
    }

    /// Service requires the recorded custody, and nothing of unknown fate.
    pub(crate) fn require_admitted(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        let admitted = self.state().is_some();
        match &self.journal {
            Some(journal) => Ok(journal.require_admitted(admitted, request)?),
            None => Ok(()),
        }
    }

    pub fn review(&self, review: HomeReviewId) -> Result<HomeReviewEntry, Denial> {
        self.read(|ledger| ledger.review(review).cloned())
    }

    /// The review opened under `key`, if one was.
    pub fn requested_review(&self, key: &[u8; 32]) -> Result<Option<HomeReviewEntry>, Denial> {
        self.read(|ledger| Ok(ledger.requested(key).cloned()))
    }

    /// Borrow recorded imports while holding the custody lock. The visitor
    /// must finish before consulting any other service on this Home.
    pub fn with_imported_reviews<T>(
        &self,
        request: &ExecutionRequest<'_, '_>,
        visit: impl FnOnce(&[HomeImportedReview]) -> T,
    ) -> Result<T, Denial> {
        let mut slot = self.state();
        let state = slot.as_mut().ok_or(Denial::OwnerUnavailable)?;
        self.settle_unresolved(request, state)?;
        Ok(visit(state.ledger.imports()))
    }

    pub fn promotion(&self, key: HomePromotionKey) -> Result<HomePromotionEntry, Denial> {
        self.read(|ledger| ledger.promotion(key).cloned())
    }

    /// Settlements that began and whose fate is unknown, after settling the
    /// record this catalog itself left unresolved.
    pub fn settling(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(Vec<HomeReviewId>, Vec<HomePromotionKey>), Denial> {
        let mut slot = self.state();
        let state = slot.as_mut().ok_or(Denial::OwnerUnavailable)?;
        self.settle_unresolved(request, state)?;
        Ok(state.ledger.settling())
    }

    pub fn provenance(
        &self,
        branch: u64,
        commit: u64,
    ) -> Result<Option<HomeCommitProvenance>, Denial> {
        self.read(|ledger| Ok(ledger.provenance(branch, commit)))
    }

    pub fn occurrence(
        &self,
        branch: u64,
        merge: u64,
    ) -> Result<Option<HomeMergeOccurrence>, Denial> {
        self.read(|ledger| Ok(ledger.occurrence(branch, merge)))
    }

    /// The revision through which `branch`'s history was read for provenance.
    pub fn reconciled_through(&self, branch: u64) -> Result<u64, Denial> {
        self.read(|ledger| Ok(ledger.reconciled_through(branch)))
    }

    /// Every merge of `branch` that stands undone, and the commit undoing it.
    pub fn undone_merges(&self, branch: u64) -> Result<Vec<(HomeCommitProvenance, u64)>, Denial> {
        self.read(|ledger| Ok(ledger.undone_merges(branch)))
    }

    /// Audit records from index `after` on, at most `limit` of them.
    pub fn audit_after(&self, after: usize, limit: usize) -> Result<Vec<HomeBranchAudit>, Denial> {
        self.read(|ledger| {
            let audit = ledger.audit();
            let start = after.min(audit.len());
            let end = start.saturating_add(limit).min(audit.len());
            Ok(audit[start..end].to_vec())
        })
    }

    pub fn audit_len(&self) -> Result<usize, Denial> {
        self.read(|ledger| Ok(ledger.audit().len()))
    }

    /// Wait until an audit record past index `seen` exists, or `timeout` passes.
    /// Answers how many audit records there are.
    pub fn wait_for_audit(&self, seen: usize, timeout: Duration) -> Result<usize, Denial> {
        let slot = self.state();
        let (slot, _) = self
            .recorded
            .wait_timeout_while(slot, timeout, |state| {
                state
                    .as_ref()
                    .is_some_and(|state| state.ledger.audit().len() <= seen)
            })
            .unwrap_or_else(PoisonError::into_inner);
        let state = slot.as_ref().ok_or(Denial::OwnerUnavailable)?;
        Ok(state.ledger.audit().len())
    }

    /// Record a review transition and answer the review's revision after it.
    fn transition(
        &self,
        request: &ExecutionRequest<'_, '_>,
        review: HomeReviewId,
        record: CustodyRecord,
    ) -> Result<u64, Denial> {
        self.record(request, record)?;
        self.read(|ledger| Ok(ledger.review(review)?.revision))
    }

    pub(super) fn record(
        &self,
        request: &ExecutionRequest<'_, '_>,
        record: CustodyRecord,
    ) -> Result<u64, Denial> {
        let mut slot = self.state();
        let state = slot.as_mut().ok_or(Denial::OwnerUnavailable)?;
        self.settle_unresolved(request, state)?;
        // A retry of a record the unresolved write already folded is its success.
        if state.ledger.holds(&record) {
            return Ok(state.ledger.position());
        }
        state.ledger.check(&record)?;
        let position = self.write(request, state, record)?;
        self.drain_review_frontiers(state);
        drop(slot);
        self.recorded.notify_all();
        Ok(position)
    }

    /// An authored successor supersedes an earlier redo tip on the same branch.
    pub fn release_superseded_redo_tip(
        &self,
        request: &ExecutionRequest<'_, '_>,
        branch: u64,
        committed: u64,
    ) -> Result<(), Denial> {
        self.release_matching_redo_tip(request, branch, |tip| tip.tip_commit < committed)
    }

    /// Release exactly the pin observed before adopting another branch.
    pub fn release_observed_redo_tip(
        &self,
        request: &ExecutionRequest<'_, '_>,
        branch: u64,
        observed: super::undo::HomeRedoTip,
    ) -> Result<(), Denial> {
        self.release_matching_redo_tip(request, branch, |tip| tip == observed)
    }

    fn release_matching_redo_tip(
        &self,
        request: &ExecutionRequest<'_, '_>,
        branch: u64,
        matches: impl FnOnce(super::undo::HomeRedoTip) -> bool,
    ) -> Result<(), Denial> {
        let mut slot = self.state();
        let state = slot.as_mut().ok_or(Denial::OwnerUnavailable)?;
        self.settle_unresolved(request, state)?;
        if state.ledger.undo().redo_tip(branch).is_some_and(matches) {
            self.write(request, state, CustodyRecord::RedoTipReleased { branch })?;
            self.drain_review_frontiers(state);
            drop(slot);
            self.recorded.notify_all();
        }
        Ok(())
    }

    fn settle_unresolved(
        &self,
        request: &ExecutionRequest<'_, '_>,
        state: &mut CustodyState,
    ) -> Result<(), Denial> {
        if let Some(earlier) = state.unresolved.take() {
            let frontier = match &earlier {
                CustodyRecord::ReviewOpened { frontier_pin, .. }
                | CustodyRecord::ReviewImported { frontier_pin, .. } => Some(*frontier_pin),
                CustodyRecord::RedoTipPinned { tip, .. } => Some(tip.frontier_pin),
                _ => None,
            };
            match self.write(request, state, earlier) {
                Ok(_) => {}
                Err(cause) => {
                    if state.unresolved.is_none() {
                        state.review_pin_releases.extend(frontier);
                    }
                    if !matches!(cause, Denial::RecordNotWritten) {
                        self.drain_review_frontiers(state);
                        return Err(cause);
                    }
                }
            }
        }
        self.drain_review_frontiers(state);
        Ok(())
    }

    /// Write one record at the next position and fold it. A record whose fate
    /// this request did not learn stays with the catalog, to be settled first.
    fn write(
        &self,
        request: &ExecutionRequest<'_, '_>,
        state: &mut CustodyState,
        record: CustodyRecord,
    ) -> Result<u64, Denial> {
        let position = (state.ledger.position().checked_add(1)).ok_or(Denial::Malformed)?;
        let frame = record::encode(self.home, position, &record);
        if let Some(journal) = &self.journal {
            match settle(journal, request, position, &frame) {
                Ok(()) => {}
                Err(cause @ (Denial::Execution(_) | Denial::PublicationUnresolved)) => {
                    state.unresolved = Some(record);
                    return Err(cause);
                }
                Err(cause) => return Err(cause),
            }
        }
        let released = match &record {
            CustodyRecord::ReviewCancelled { review, .. }
            | CustodyRecord::SettlementLanded { review, .. } => {
                Some(state.ledger.review(*review)?.frontier_pin)
            }
            CustodyRecord::RedoTipReleased { branch } => state
                .ledger
                .undo()
                .redo_tip(*branch)
                .map(|tip| tip.frontier_pin),
            _ => None,
        };
        (state.ledger).apply(position, record::digest(&frame), record)?;
        state.review_pin_releases.extend(released);
        Ok(position)
    }

    pub(super) fn read<T>(
        &self,
        read: impl FnOnce(&CustodyLedger) -> Result<T, Denial>,
    ) -> Result<T, Denial> {
        read(&(self.state().as_ref().ok_or(Denial::OwnerUnavailable)?).ledger)
    }

    fn state(&self) -> MutexGuard<'_, Option<CustodyState>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Drive one record to its fate on the calling request.
fn settle(
    journal: &ApplicationQueryJournal,
    request: &ExecutionRequest<'_, '_>,
    position: u64,
    frame: &[u8],
) -> Result<(), Denial> {
    loop {
        match journal.advance(request, position, frame) {
            Physical::Committed { .. } => return Ok(()),
            Physical::ProvenNoEffect { position, digest } => {
                journal.acknowledge_no_effect(position, digest)?;
                return Err(Denial::RecordNotWritten);
            }
            Physical::Refused(cause) => return Err(cause.into()),
            Physical::Unresolved => return Err(Denial::PublicationUnresolved),
            Physical::Pending => {
                request.consult().map_err(Denial::Execution)?;
                std::thread::yield_now();
            }
        }
    }
}
