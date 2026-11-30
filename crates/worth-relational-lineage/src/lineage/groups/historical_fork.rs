//! A branch's group state behind its head.
//!
//! [`BranchGroupState::fork_at`] shares every table and records which ancestor
//! commits the fork must not read. A checkpoint capture is the one place that
//! writes the rows those commits hide out, through [`BranchGroupState::settled_in`].

use std::sync::Arc;

use crate::contracts::history::data::coordinates::{BranchId, CommitId};
use crate::contracts::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use crate::lineage::naming_pages::store::ColdNamingStore;
use crate::lineage::tiered::NamingBaseLink;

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
    /// This branch's state as of `commit`, forked over `base`.
    ///
    /// Complexity: O(schemes + log commits), independent of live groups, group
    /// log, checkpoints and how far back `commit` is; reads no row and faults
    /// no page.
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

    /// This branch's state as of `commit`, read through `target`'s own route.
    pub(crate) fn forked_to(&self, target: &BranchId, commit: CommitId) -> Self {
        self.fork_at(commit, self.base.as_ref().map(|b| b.forked(target.clone())))
    }

    /// Whether some shared row is one this branch does not read.
    pub(crate) fn hides_commits(&self) -> bool {
        self.history.hidden.is_some()
    }

    /// Writes the visible rows for checkpoint capture, scanning resident tables
    /// or merged tables if a hidden range crosses the checkpoint.
    pub(crate) fn settled_in(&self, store: Option<&ColdNamingStore>) -> Result<Self, Cause> {
        let mut settled = self.fork(self.base.clone());
        let resident = self.history.hidden_are_resident();
        for groups in settled.schemes.values_mut() {
            groups.settle(store, resident)?;
        }
        if let Some(hidden) = settled.history.hidden.take() {
            for (after, through) in hidden.ranges() {
                let first = CommitId(after.0 + 1);
                for (commit, _) in self
                    .history
                    .applied
                    .iter_from(&first)
                    .take_while(|(c, _)| **c <= through)
                {
                    settled.history.applied.remove(commit);
                }
            }
        }
        Ok(settled)
    }
}
