//! The rows each commit wrote, so a capture finds a historical fork's hidden
//! rows without scanning the index.
//!
//! The log covers the commits since the index last read clean over a
//! checkpoint; a fork behind that point is found by a scan.

use std::collections::BTreeSet;

use crate::contracts::history::data::coordinates::CommitId;
use crate::contracts::identity::data::primitives::LineageId;
use crate::contracts::lineage::data::name_resolution::PersistentNameKey;
use crate::contracts::lineage::data::naming::PersistentNameIdentity;
use crate::lineage::tiered::{CowMap, HiddenCommits};

use super::LineageHolder;

/// The keys of the commit-keyed rows one or more commits wrote.
#[derive(Debug, Default)]
pub(super) struct TouchedRows {
    pub(super) names: BTreeSet<PersistentNameKey>,
    pub(super) holders: BTreeSet<LineageHolder>,
    pub(super) bound_names: BTreeSet<LineageId>,
    pub(super) bound_holders: BTreeSet<LineageId>,
    pub(super) members: BTreeSet<PersistentNameIdentity>,
}

/// Every logged commit's touched rows.
///
/// Complexity: clone is `O(1)`; a commit is recorded in `O(log commits)`.
#[derive(Debug, Clone, Default)]
pub(super) struct TouchedRowLog {
    by_commit: CowMap<CommitId, TouchedRows>,
    /// The commit the log starts after; `None` starts at the empty index.
    after: Option<CommitId>,
}

impl TouchedRowLog {
    pub(super) fn starting_after(after: Option<CommitId>) -> Self {
        Self {
            by_commit: CowMap::new(),
            after,
        }
    }

    pub(super) fn record(&mut self, commit: CommitId, rows: TouchedRows) {
        self.by_commit.insert(commit, rows);
    }

    /// Drops commits no fork at or above `floor` hides.
    pub(super) fn forget_through(&mut self, floor: CommitId) {
        while let Some(first) = self.by_commit.first().map(|(at, _)| *at)
            && first <= floor
        {
            self.by_commit.remove(&first);
            self.after = Some(first);
        }
    }

    /// The newest logged commit at or before `commit` that `hidden` shows.
    pub(super) fn newest_shown(
        &self,
        mut commit: CommitId,
        hidden: Option<&HiddenCommits>,
    ) -> Option<CommitId> {
        loop {
            let (at, _) = self.by_commit.at_or_below(&commit)?;
            match hidden.and_then(|hidden| hidden.hidden_after(*at)) {
                Some(after) => commit = after,
                None => return Some(*at),
            }
        }
    }

    /// Logged rows a hidden commit wrote, and whether the log covers all hidden commits.
    ///
    /// Complexity: O(hidden commits' rows).
    pub(super) fn rows_hidden_by(&self, hidden: &HiddenCommits) -> (TouchedRows, bool) {
        let complete = self.after.is_none_or(|after| !hidden.hides_before(after));
        let mut rows = TouchedRows::default();
        for (after, through) in hidden.ranges() {
            self.add_rows_within(after, through, &mut rows);
        }
        (rows, complete)
    }

    /// Every row a commit in `(after, through]` wrote; `None` when the log
    /// starts too late.
    pub(super) fn rows_within(&self, after: CommitId, through: CommitId) -> Option<TouchedRows> {
        if self.after.is_some_and(|start| after < start) {
            return None;
        }
        let mut rows = TouchedRows::default();
        self.add_rows_within(after, through, &mut rows);
        Some(rows)
    }

    fn add_rows_within(&self, after: CommitId, through: CommitId, rows: &mut TouchedRows) {
        let first = CommitId(after.0.saturating_add(1));
        let commits = self.by_commit.iter_from(&first);
        for (_, touched) in commits.take_while(|(commit, _)| **commit <= through) {
            rows.names.extend(&touched.names);
            rows.holders.extend(&touched.holders);
            rows.members.extend(&touched.members);
            rows.bound_names.extend(&touched.bound_names);
            rows.bound_holders.extend(&touched.bound_holders);
        }
    }
}
