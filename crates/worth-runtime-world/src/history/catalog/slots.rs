use super::reachability::HistoryReachabilitySlot;
use super::{
    lock_index, CompositeCommitParent, CompositeHistoryCatalogEntry, CompositeHistoryCatalogState,
};
use crate::identity::CompositeCommitIdentity;
use std::sync::{Arc, OnceLock};

/// Allocated before effects and carried through publication. Hash indexes
/// select occurrences at admission; final installation writes these exact slots.
#[derive(Debug)]
pub(super) struct ReservedHistorySlots {
    entry: Arc<OnceLock<CompositeHistoryCatalogEntry>>,
    pub(super) reachability: HistoryReachabilitySlot,
}

impl ReservedHistorySlots {
    pub(super) fn reserve(
        state: &mut CompositeHistoryCatalogState,
        identity: &CompositeCommitIdentity,
    ) -> Self {
        let entry = Arc::new(OnceLock::new());
        assert!(state
            .entries
            .insert(identity.clone(), Arc::clone(&entry))
            .is_none());
        let reachability = lock_index(&state.reachability).reserve(identity.clone());
        Self {
            entry,
            reachability,
        }
    }

    pub(super) fn install(
        &self,
        state: &mut CompositeHistoryCatalogState,
        entry: CompositeHistoryCatalogEntry,
    ) {
        let root = matches!(entry.commit().parent(), CompositeCommitParent::Root);
        let parent = entry.commit().parent().mainline().cloned();
        self.install_with_parent(
            state,
            entry,
            parent.as_ref().map(|parent| (parent, 1)),
            root,
        );
    }

    pub(super) fn install_with_parent(
        &self,
        state: &mut CompositeHistoryCatalogState,
        mut entry: CompositeHistoryCatalogEntry,
        installed_parent: Option<(&CompositeCommitIdentity, usize)>,
        marks_root: bool,
    ) {
        let identity = entry.identity().clone();
        let parent = installed_parent.map(|(parent, distance)| (parent.ordinal(), distance as u64));
        let checkpoint = state
            .checkpoint_index
            .as_ref()
            .and_then(|index| index.get(&identity.ordinal()))
            .filter(|row| {
                row.parent == parent
                    && row.records_provenance == entry.commit().ancestry().takes_no_fold()
            })
            .map(|row| row.index);
        entry.mainline = match checkpoint {
            Some(index) => {
                super::counters::lock_counters(&state.counters).record_checkpoint_index_reuse();
                index
            }
            None => super::mainline::MainlineIndex::install(state, &entry, installed_parent),
        };
        let mut reachability = lock_index(&state.reachability);
        reachability.install_reserved_slot(&self.reachability);
        if let Some((parent, _)) = installed_parent {
            reachability.install_forming_child(parent, &identity);
        }
        for kept in entry.commit().ancestry().kept() {
            reachability.install_forming_keeper(kept);
        }
        drop(reachability);
        if entry.commit().patch().is_some() {
            state.patching.insert(identity.ordinal());
        }
        self.entry
            .set(entry)
            .expect("one reservation populates one immutable occurrence");
        super::counters::lock_counters(&state.counters).record_reserved_entry_write();
        if marks_root {
            if state.root.is_none() {
                state.root = Some(identity);
            }
            state.root_ever_installed = true;
        }
    }
}
