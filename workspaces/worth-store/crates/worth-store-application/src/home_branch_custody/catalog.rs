//! One writer over the recorded branch custody.
use super::import_vocabulary::HomeImportedReview;
use super::ledger::CustodyLedger;
use super::occurrences::HomeMergeOccurrence;
use super::record::CustodyRecord;
use super::vocabulary::{
    HomeBranchAudit, HomeCommitProvenance, HomeCustodyPrincipal, HomePromotionEntry,
    HomePromotionIntent, HomePromotionKey, HomeReviewEntry, HomeReviewId, HomeReviewOpening,
};
use super::HomeBranchCustodyDenial as Denial;
use crate::query_journal::ApplicationQueryJournal;
use std::collections::BTreeSet;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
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
    serving: Weak<ServingPhysicalRuntime>,
    state: Mutex<Option<CustodyState>>,
    selected: Mutex<Option<crate::checkpoint::SelectedHomeSource>>,
    recorded: Condvar,
}

#[derive(Default)]
struct CustodyState {
    ledger: CustodyLedger,
    memory: Vec<worth_execution::ExecutionMemoryReservation>,
    /// The one record whose physical fate its request did not learn.
    unresolved: Option<publication::PendingCustodyRecord>,
    review_pin_releases: BTreeSet<PinId>,
}

mod audit;
mod checkpoint;
mod publication;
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
        selected: crate::checkpoint::SelectedHomeSource,
    ) -> Self {
        let journal = ApplicationQueryJournal::new(serving, super::HOME_BRANCH_CUSTODY_JOURNAL);
        Self {
            home,
            journal: Some(journal),
            serving: Arc::downgrade(serving),
            review_frontiers: crate::home_retention::review::ReviewFrontierOwner::Directory(forks),
            state: Mutex::new(None),
            selected: Mutex::new(Some(selected)),
            recorded: Condvar::new(),
        }
    }

    pub fn memory(home: HomeIdentity, retention: crate::VolatileHomeRetention) -> Self {
        Self {
            home,
            journal: None,
            serving: Weak::new(),
            review_frontiers: crate::home_retention::review::ReviewFrontierOwner::Memory(retention),
            state: Mutex::new(Some(CustodyState::default())),
            selected: Mutex::new(None),
            recorded: Condvar::new(),
        }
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
