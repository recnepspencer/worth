//! Historical group forks and checkpoint settlement.

use std::sync::Arc;

use crate::contracts::history::data::coordinates::{BranchId, CommitId};
use crate::contracts::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use crate::lineage::naming_pages::store::ColdNamingStore;
use crate::lineage::tiered::{HiddenCommits, NamingBaseLink};

use super::branch_state::{BranchGroupState, GroupHistory};

impl GroupHistory {
    /// The newest commit at or before `commit` that this branch applied, or
    /// behind the last checkpoint a bound no applied commit exceeds.
    fn newest_at(&self, commit: CommitId) -> CommitId {
        let mut at = commit;
        while let Some((applied, _)) = self.applied.at_or_below(&at) {
            match self.hidden.as_ref().and_then(|h| h.hidden_after(*applied)) {
                Some(after) => at = after,
                None => return *applied,
            }
        }
        self.clean_through
            .filter(|clean| *clean <= at)
            .unwrap_or(at)
    }

    /// Whether every row a hidden commit wrote is resident.
    fn hidden_are_resident(&self) -> bool {
        let paged = self.clean_through.zip(self.hidden.as_ref());
        paged.is_none_or(|(clean, hidden)| !hidden.hides_before(clean))
    }
}

impl BranchGroupState {
    /// Forks at `commit` without reading any rows. Cost depends on schemes,
    /// commit seeks and merged hidden ranges.
    pub(crate) fn fork_at(&self, commit: CommitId, base: Option<NamingBaseLink>) -> Self {
        let mut fork = self.fork(base);
        let Some(latest) = self.latest_commit.filter(|latest| *latest > commit) else {
            return fork;
        };
        let mut hidden = self.history.hidden.as_deref().cloned().unwrap_or_default();
        hidden.hide(commit, latest);
        let hidden = Arc::new(hidden);
        for groups in fork.schemes.values_mut() {
            groups.born = groups.born.filter(|born| *born <= commit);
        }
        fork.schemes
            .retain(|_, groups| groups.born.is_some() || groups.base().is_some());
        for groups in fork.schemes.values_mut() {
            groups.hide_commits(&hidden, self.history.clean_through);
        }
        fork.earliest_commit = self.earliest_commit.filter(|earliest| *earliest <= commit);
        fork.latest_commit = fork.earliest_commit.map(|_| self.history.newest_at(commit));
        fork.history.hidden = Some(hidden);
        fork
    }

    pub(crate) fn forked_to(&self, target: &BranchId, commit: CommitId) -> Self {
        self.fork_at(commit, self.base.as_ref().map(|b| b.forked(target.clone())))
    }

    pub(crate) fn hidden_commits(&self) -> Option<Arc<HiddenCommits>> {
        self.history.hidden.clone()
    }

    // Keep descendant masks: they can still hide writes visible to the sealed root.
    pub(crate) fn adopt_settlement(&mut self, mask: &HiddenCommits, paged: Option<CommitId>) {
        if self.base.is_some() {
            self.history.clean_through = paged;
            self.history
                .applied
                .discard(|commit, _| mask.hides(*commit));
            for groups in self.schemes.values_mut() {
                groups.adopt_settlement(mask, paged);
            }
        }
    }

    pub(crate) fn reclaim_unselected(&self, commits: &[CommitId]) -> Result<Self, Cause> {
        let mut retained = self.settled_in(None)?;
        for groups in retained.schemes.values_mut() {
            groups.reclaim_unselected(commits)?;
        }
        Ok(retained)
    }

    pub(crate) fn settled_in(&self, store: Option<&ColdNamingStore>) -> Result<Self, Cause> {
        let mut settled = self.fork(self.base.clone());
        let resident = self.history.hidden_are_resident();
        for groups in settled.schemes.values_mut() {
            groups.settle(store, resident)?;
        }
        settled.history.hidden = None;
        Ok(settled)
    }
}
