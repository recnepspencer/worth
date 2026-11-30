//! The ancestor commits a historical fork shares rows with but must not read.
//!
//! A branch forked at `cutoff`, behind its source's newest commit `through`,
//! keeps the source's row tables unchanged and shares them copy-on-write. Every
//! commit recorded on those rows in `(cutoff, through]` belongs to an ancestor,
//! after the fork point. The branch's own commits are allocated after the fork,
//! so they sort above `through`. A row read through this set shows exactly the
//! state at the cutoff, and a write materializes only the row it touches.
use std::sync::Arc;

use worth_relational_contracts::internal_port::history::data::coordinates::CommitId;

use super::{CowMap, RowRef, TieredMap};

/// Disjoint commit ranges `(after, through]`, keyed by `after`.
///
/// Complexity: clone is `O(1)`; a probe is `O(log ranges)`. A branch holds at
/// most one range per historical fork on its own ancestry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HiddenCommits {
    ranges: CowMap<CommitId, CommitId>,
}

impl HiddenCommits {
    /// Also hides `(cutoff, through]`, where `through` is the newest commit the
    /// source itself shows. Ranges the new cutoff precedes fold into it.
    ///
    /// Complexity: `O((folded ranges + 1) * log ranges)`.
    pub(crate) fn hide(&mut self, cutoff: CommitId, through: CommitId) {
        let through = self
            .ranges
            .last()
            .map_or(through, |(_, end)| through.max(*end));
        let after = self
            .ranges
            .at_or_below(&cutoff)
            .filter(|(_, end)| **end >= cutoff)
            .map_or(cutoff, |(start, _)| *start);
        if through <= after {
            return;
        }
        while let Some(start) = self.ranges.last().map(|(start, _)| *start)
            && start >= after
        {
            self.ranges.remove(&start);
        }
        self.ranges.insert(after, through);
    }

    pub(crate) fn hides(&self, commit: CommitId) -> bool {
        self.hidden_after(commit).is_some()
    }

    /// When `commit` is hidden, the newest commit before its hidden range.
    pub(crate) fn hidden_after(&self, commit: CommitId) -> Option<CommitId> {
        self.range_of(commit).map(|(after, _)| after)
    }

    /// The hidden range `(after, through]` holding `commit`.
    pub(crate) fn range_of(&self, commit: CommitId) -> Option<(CommitId, CommitId)> {
        let before = CommitId(commit.0.checked_sub(1)?);
        self.ranges
            .at_or_below(&before)
            .filter(|(_, through)| commit <= **through)
            .map(|(after, through)| (*after, *through))
    }

    /// The commit the first hidden range at or above `commit` starts after.
    pub(crate) fn next_after(&self, commit: CommitId) -> Option<CommitId> {
        self.ranges.at_or_above(&commit).map(|(after, _)| *after)
    }

    /// Every hidden range as `(after, through)`, ascending.
    pub(crate) fn ranges(&self) -> impl Iterator<Item = (CommitId, CommitId)> + '_ {
        self.ranges
            .iter()
            .map(|(after, through)| (*after, *through))
    }

    /// The hidden range, when there is exactly one.
    pub(crate) fn only_range(&self) -> Option<(CommitId, CommitId)> {
        let mut ranges = self.ranges();
        ranges.next().filter(|_| ranges.next().is_none())
    }

    /// Whether some commit at or before `commit` is hidden.
    pub(crate) fn hides_before(&self, commit: CommitId) -> bool {
        self.ranges
            .first()
            .is_some_and(|(after, _)| *after < commit)
    }

    /// The hidden commits `history` records, ascending.
    ///
    /// Complexity: `O(ranges * log t + hidden commits)`.
    pub(crate) fn hidden_in<T: Clone>(&self, history: &im::OrdMap<CommitId, T>) -> Vec<CommitId> {
        let Some((newest, _)) = history.get_max() else {
            return Vec::new();
        };
        self.ranges()
            .take_while(|(after, _)| after < newest)
            .flat_map(|(after, through)| {
                let first = CommitId(after.0.saturating_add(1));
                history.range(first..=through).map(|(commit, _)| *commit)
            })
            .collect()
    }
}

/// One row as a branch with hidden ancestor commits sees it.
pub enum RowView<V> {
    /// No recorded commit is hidden: the shared row reads as it is.
    Whole,
    /// Some recorded commits are hidden: the row without them.
    Part(V),
    /// The row was born at a hidden commit.
    Absent,
}

/// A row whose value is keyed by the commits that wrote it.
pub trait CommitKeyedRow: Sized {
    /// Complexity: `O(hidden commits * log row)`; `O(log row)` when none are.
    fn view(&self, hidden: &HiddenCommits) -> RowView<Self>;
}

/// Rows without commit history are never hidden by a tiered table.
macro_rules! commitless_rows {
    ($($row:ty),* $(,)?) => {
        $(impl crate::lineage::tiered::CommitKeyedRow for $row {
            fn view(
                &self,
                _: &crate::lineage::tiered::HiddenCommits,
            ) -> crate::lineage::tiered::RowView<Self> {
                crate::lineage::tiered::RowView::Whole
            }
        })*
    };
}
pub(crate) use commitless_rows;

commitless_rows!(());
#[cfg(test)]
commitless_rows!(u64);

impl<K, V: CommitKeyedRow> TieredMap<K, V> {
    /// `row` as this table's branch sees it.
    pub(super) fn visible<'row>(&self, row: RowRef<'row, V>) -> Option<RowRef<'row, V>> {
        let Some(hidden) = &self.hidden else {
            return Some(row);
        };
        match row.view(hidden) {
            RowView::Whole => Some(row),
            RowView::Part(value) => Some(RowRef::Owned(value)),
            RowView::Absent => None,
        }
    }

    /// Whether some commit recorded on `row` is hidden from this branch.
    pub(super) fn partly_hidden(&self, row: &V) -> bool {
        self.hidden
            .as_ref()
            .is_some_and(|hidden| !matches!(row.view(hidden), RowView::Whole))
    }
}

impl<K, V> TieredMap<K, V> {
    /// Hides `commits` from this table's branch.
    pub(crate) fn hide_commits(&mut self, commits: Arc<HiddenCommits>) {
        self.hidden = Some(commits);
    }

    pub(crate) fn hidden(&self) -> Option<&HiddenCommits> {
        self.hidden.as_deref()
    }

    /// Reads every recorded commit again, once its rows hold only visible ones.
    pub(crate) fn show_every_commit(&mut self) {
        self.hidden = None;
    }
}
