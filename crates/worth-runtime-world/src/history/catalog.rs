mod home_retirement;
pub(crate) use home_retirement::HistoryHomeRetirement;
mod admission;
mod ancestry;
mod close_admission;
mod commit_range;
pub use commit_range::{RetainedCommitRange, RetainedRangeCommit};
mod counters;
mod denial;
mod directed_patch;
pub use directed_patch::{
    DirectedPatchDenial, PatchStanding, PatchStandingReport, RetainedDirectedPatch,
};
mod entry;
mod event_origins;
mod exact_position;
mod graph_walk;
mod history_retirement;
mod mainline;
pub(crate) use mainline::{
    CheckpointMainlineEntry, MainlineIndex, MainlinePoint, MainlinePredecessor,
};
mod merge_base;
mod merge_reach;
pub use merge_base::{
    CompositeMergeBaseDenial, FastForwardRelation, RetainedFastForward, RetainedMergeBases,
};
mod memory_original;
pub(crate) use memory_original::{MemoryOriginalRegistration, MemoryOriginalSlot};
mod metadata;
mod provenance;
pub use provenance::{RetainedCommitProvenance, RetainedProvenanceKind};
mod publication;
mod publication_page;
mod publication_protection;
mod reachability;
mod readmission;
mod reservation;
mod result_snapshot_cleanup;
pub(crate) use reservation::InstalledRootCommitRollback;
mod slots;
mod support;
mod traversal;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use crate::budget::RuntimeWorldBudgetLimit;
use crate::identity::{CompositeCommitIdentity, RuntimeWorldOwnerIdentity};
use crate::retention::frontier_index::FrontierLedger;

#[cfg(test)]
use super::reclamation::{
    CompositeHistoryReclamationRequest, HistoryReclamationDenial, HistoryReclamationOutcome,
};
use super::retention::{
    CompositeHistoryProtectionObligation, ExplicitCommitHistoryProtectionObligation,
    HistoryProtectionClass, ProductHeadHistoryProtectionObligation,
};
use super::{CompositeCommitParent, CompositeRuntimeWorldCommit, PublicationRevision};

pub(crate) use ancestry::AncestorSelectionPath;
pub use ancestry::{CompositeAncestorSelectionDenial, RetainedCompositeAncestor};
pub use counters::HistoryCatalogCounters;
pub use denial::CompositeHistoryCatalogDenial;
pub(crate) use entry::CompositeHistoryCatalogEntry;
pub(crate) use exact_position::RetainedExactHistoryPosition;
pub(crate) use history_retirement::{PendingDurableHistoryRetirement, RetiredHistoryEntries};
pub use metadata::HistoryMetadataLedger;
pub(super) use metadata::HistoryReservationMetadata;
pub use publication_page::{
    RuntimeWorldFundedPublicationPage, RuntimeWorldPublicationCursor,
    RuntimeWorldPublicationFrontier, RuntimeWorldPublicationPage, RuntimeWorldPublicationRow,
};
pub use publication_protection::RuntimeWorldPerformedPublicationProtection;
pub(in crate::history) use reachability::{
    lock_index, HistoryReachabilityHandle, HistoryReachabilityIndex,
};
pub(crate) use reservation::ReservedCompositeCommitCapacity;
use support::{lock_state, validate_owner};
#[cfg(test)]
use support::{prevalidate_candidate_prefix, remove_installed};
pub use traversal::CompositeHistoryTraversal;
pub(crate) use traversal::HistoryTraversalControl;

/// Installed limits consumed by the immutable history owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RuntimeWorldHistoryCatalogContract {
    maximum_commits: RuntimeWorldBudgetLimit,
    maximum_metadata_bytes: RuntimeWorldBudgetLimit,
    /// Commits kept on the first-parent line below each live head or undone
    /// tip, so personal undo and redo can return to them.
    undo_window: usize,
}

impl RuntimeWorldHistoryCatalogContract {
    pub(crate) const fn installed(
        maximum_commits: RuntimeWorldBudgetLimit,
        maximum_metadata_bytes: RuntimeWorldBudgetLimit,
    ) -> Self {
        Self {
            maximum_commits,
            maximum_metadata_bytes,
            undo_window: 0,
        }
    }

    pub(crate) const fn with_installed_undo_window(
        mut self,
        budgets: &crate::budget::RuntimeWorldBudgets,
    ) -> Self {
        if !cfg!(test) {
            self.undo_window = history_retirement::installed_undo_window(budgets);
        }
        self
    }

    pub(crate) const fn undo_window(self) -> usize {
        self.undo_window
    }

    /// This contract keeping `commits` below each head and tip for undo.
    #[cfg(test)]
    pub(crate) const fn with_undo_window(mut self, commits: usize) -> Self {
        self.undo_window = commits;
        self
    }

    pub(crate) const fn maximum_commits(self) -> RuntimeWorldBudgetLimit {
        self.maximum_commits
    }

    pub(crate) const fn maximum_metadata_bytes(self) -> RuntimeWorldBudgetLimit {
        self.maximum_metadata_bytes
    }
}

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod tests;

/// Immutable history owned by one Runtime World owner.
#[derive(Debug, Clone)]
pub(crate) struct CompositeHistoryCatalog {
    state: Arc<Mutex<CompositeHistoryCatalogState>>,
    originals: memory_original::MemoryOriginalRegistry,
}

#[derive(Debug)]
pub(super) struct CompositeHistoryCatalogState {
    owner: RuntimeWorldOwnerIdentity,
    limits: RuntimeWorldHistoryCatalogContract,
    // Reservation allocates the eventual stable slot before owner effects.
    // Only a populated slot is an installed occurrence.
    entries: HashMap<CompositeCommitIdentity, Arc<OnceLock<CompositeHistoryCatalogEntry>>>,
    by_ordinal: HashMap<u64, CompositeCommitIdentity>,
    checkpoint_index: Option<worth_execution::ExecutionOrderedMap<u64, CheckpointMainlineEntry>>,
    externally_retained_ordinals: HashSet<u64>,
    inspection_order: BTreeSet<CompositeCommitIdentity>,
    publication_revision: Arc<PublicationRevision>,
    reservations: HashMap<CompositeCommitIdentity, HistoryReservationMetadata>,
    metadata: HistoryMetadataLedger,
    reachability: HistoryReachabilityHandle,
    counters: counters::HistoryCatalogCountersHandle,
    root: Option<CompositeCommitIdentity>,
    spliced: HashMap<CompositeCommitIdentity, history_retirement::SplicedParent>,
    retiring: HashSet<CompositeCommitIdentity>,
    /// What a removed commit kept, still to be released.
    unkept_commits: BTreeSet<CompositeCommitIdentity>,
    /// Installed commits that use a patch, by ordinal.
    patching: BTreeSet<u64>,
    root_reserved: bool,
    root_ever_installed: bool,
}

impl CompositeHistoryCatalog {
    /// The publication index this catalog's own commits append to. A durable
    /// World's medium appends instead, in journal order.
    pub(crate) fn record_frontiers(&self) -> Arc<FrontierLedger> {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.publication_revision.record_frontiers()
    }

    pub(crate) fn new(
        owner: RuntimeWorldOwnerIdentity,
        contract: RuntimeWorldHistoryCatalogContract,
    ) -> Self {
        let counters = counters::new_handle();
        let reachability = Arc::new(Mutex::new(HistoryReachabilityIndex::new(Arc::clone(
            &counters,
        ))));
        Self {
            originals: Default::default(),
            state: Arc::new(Mutex::new(CompositeHistoryCatalogState {
                owner,
                limits: contract,
                entries: HashMap::new(),
                by_ordinal: HashMap::new(),
                checkpoint_index: None,
                externally_retained_ordinals: HashSet::new(),
                inspection_order: BTreeSet::new(),
                publication_revision: Arc::new(PublicationRevision::default()),
                reservations: HashMap::new(),
                metadata: HistoryMetadataLedger::default(),
                reachability,
                counters,
                root: None,
                spliced: HashMap::new(),
                retiring: HashSet::new(),
                unkept_commits: BTreeSet::new(),
                patching: BTreeSet::new(),
                root_reserved: false,
                root_ever_installed: false,
            })),
        }
    }

    #[cfg(test)]
    pub(crate) fn append(
        &self,
        commit: Arc<CompositeRuntimeWorldCommit>,
        pins: crate::retention::HistoryRetentionObligation,
    ) -> Result<Arc<CompositeRuntimeWorldCommit>, CompositeHistoryCatalogDenial> {
        let reservation = self.reserve(commit.as_ref())?;
        reservation.install(commit, pins)
    }

    #[cfg(test)]
    pub(crate) fn lookup(
        &self,
        identity: &CompositeCommitIdentity,
    ) -> Option<Arc<CompositeRuntimeWorldCommit>> {
        let state = lock_state(&self.state);
        counters::lock_counters(&state.counters).record_entry_lookup();
        state
            .entries
            .get(identity)
            .and_then(|slot| slot.get())
            .map(|entry| entry.shared_commit())
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        let state = lock_state(&self.state);
        state.entries.len() - state.reservations.len()
    }

    #[cfg(test)]
    pub(crate) fn reserved_len(&self) -> usize {
        lock_state(&self.state).reservations.len()
    }

    pub(crate) fn arm_installed_root_rollback(
        &self,
        identity: &CompositeCommitIdentity,
    ) -> reservation::InstalledRootCommitRollback {
        let state = lock_state(&self.state);
        assert!(
            state
                .entries
                .get(identity)
                .and_then(|slot| slot.get())
                .is_some_and(|entry| matches!(
                    entry.commit().parent(),
                    CompositeCommitParent::Root
                )),
            "root rollback must be armed for an installed root entry"
        );
        reservation::InstalledRootCommitRollback::new(Arc::clone(&self.state), identity.clone())
    }

    pub(crate) fn snapshot(&self) -> crate::inspection::RuntimeWorldHistorySnapshot {
        let state = lock_state(&self.state);
        let costs = *counters::lock_counters(&state.counters);
        crate::inspection::RuntimeWorldHistorySnapshot {
            installed: state.entries.len() - state.reservations.len(),
            reserved: state.reservations.len(),
            metadata: state.metadata,
            costs,
        }
    }

    #[cfg(test)]
    pub(crate) fn metadata_ledger(&self) -> HistoryMetadataLedger {
        lock_state(&self.state).metadata
    }

    #[cfg(test)]
    pub(crate) fn counters(&self) -> HistoryCatalogCounters {
        let state = lock_state(&self.state);

        *counters::lock_counters(&state.counters)
    }

    fn protect_exact(
        &self,
        identity: CompositeCommitIdentity,
        class: HistoryProtectionClass,
    ) -> Result<CompositeHistoryProtectionObligation, CompositeHistoryCatalogDenial> {
        let state = lock_state(&self.state);
        validate_owner(&state, identity.owner_identity())?;
        if state.retiring.contains(&identity)
            || state
                .entries
                .get(&identity)
                .is_none_or(|slot| slot.get().is_none())
        {
            return Err(CompositeHistoryCatalogDenial::UnknownProtectionTarget(
                identity,
            ));
        }
        lock_index(&state.reachability).increment_direct_protection(&identity)?;
        Ok(CompositeHistoryProtectionObligation::new(
            Arc::clone(&state.reachability),
            identity,
            class,
        ))
    }

    /// Issue the only cross-module history protection capability used by a
    /// product reference. Callers cannot choose another protection class.
    pub(crate) fn protect_product_head(
        &self,
        commit: &CompositeRuntimeWorldCommit,
    ) -> Result<ProductHeadHistoryProtectionObligation, CompositeHistoryCatalogDenial> {
        self.protect_exact(
            commit.identity().clone(),
            HistoryProtectionClass::ProductHead,
        )
        .map(ProductHeadHistoryProtectionObligation::issued)
    }

    /// Issue the exact history protection carried by a live commit-bound
    /// consumer such as a managed product-branch observation.
    pub(crate) fn protect_explicit_commit(
        &self,
        commit: &CompositeRuntimeWorldCommit,
    ) -> Result<ExplicitCommitHistoryProtectionObligation, CompositeHistoryCatalogDenial> {
        self.protect_exact(
            commit.identity().clone(),
            HistoryProtectionClass::ExplicitObligation,
        )
        .map(ExplicitCommitHistoryProtectionObligation::issued)
    }

    #[cfg(test)]
    pub(crate) fn reclaim_batch(
        &self,
        request: CompositeHistoryReclamationRequest,
    ) -> Result<HistoryReclamationOutcome, HistoryReclamationDenial> {
        let candidate_count = request
            .candidate_commits()
            .len()
            .min(request.maximum_reclaims());
        // Removed entries can own the last immutable component-result image.
        // Allocate the bounded release list before taking the catalog lock,
        // and release those images only after that lock is gone.
        let mut released_entries = Vec::with_capacity(candidate_count);
        let mut state = lock_state(&self.state);
        validate_owner(&state, request.owner()).map_err(HistoryReclamationDenial::Catalog)?;
        let maximum_reclaims = request.maximum_reclaims();
        if maximum_reclaims == 0 {
            return Ok(HistoryReclamationOutcome::new(0));
        }
        let candidates = &request.candidate_commits()[..candidate_count];
        prevalidate_candidate_prefix(&mut state, candidates)?;

        let mut outcome = HistoryReclamationOutcome::new(maximum_reclaims);
        for candidate in candidates {
            outcome.examined_one();
            let reachability = {
                let mut index = lock_index(&state.reachability);
                index
                    .lookup(candidate)
                    .expect("prevalidated candidate has a reachability row")
            };
            if reachability.direct_protections() > 0 {
                outcome.record_skipped_protected();
                continue;
            }
            if reachability.descendant_dependencies() > 0 || reachability.is_kept() {
                outcome.record_skipped_with_descendant_dependencies();
                continue;
            }
            let entry = remove_installed(&mut state, candidate);
            outcome.reclaimed_one(candidate.clone());
            released_entries.push(entry);
        }
        drop(state);
        drop(released_entries);
        Ok(outcome)
    }
}
