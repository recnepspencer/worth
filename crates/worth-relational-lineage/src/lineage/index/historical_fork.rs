//! Forks of [`PersistentNameBranchIndex`] behind its head.
//!
//! [`PersistentNameBranchIndex::fork_at`] shares every table and records which
//! ancestor commits the fork must not read. A checkpoint capture is the one
//! place that writes those rows out, through
//! [`PersistentNameBranchIndex::materialized_in`].

use std::sync::Arc;

use crate::contracts::history::data::coordinates::{BranchId, CommitId};
use crate::contracts::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use crate::lineage::naming_pages::store::ColdNamingStore;
use crate::lineage::tiered::{CommitKeyedRow, HiddenCommits, RowView};

use super::touched_rows::{TouchedRowLog, TouchedRows};
use super::{PersistentNameBranchIndex, PersistentNameIndexDenial};

impl PersistentNameBranchIndex {
    /// This index forked to `target` as of `cutoff`.
    ///
    /// A `cutoff` behind the head hides the commits between them. Refuses
    /// `BasisPruned` when `cutoff` is below the retention floor.
    ///
    /// Complexity: O(log commits), independent of names, branches and how far
    /// back `cutoff` is; reads no row and faults no page.
    pub(crate) fn fork_at(
        &self,
        target: BranchId,
        cutoff: CommitId,
    ) -> Result<Self, PersistentNameIndexDenial> {
        let link = self.base().map(|base| base.forked(target.clone()));
        self.fork_to(target, link).cut_at(cutoff)
    }

    /// Narrow a selected index in place, keeping its exact cold base.
    pub(crate) fn cut_at(mut self, cutoff: CommitId) -> Result<Self, PersistentNameIndexDenial> {
        if let Some(retention_floor) = self.retention_floor
            && cutoff < retention_floor
        {
            return Err(PersistentNameIndexDenial::BasisPruned {
                basis: cutoff,
                retention_floor,
            });
        }
        if let Some(through) = self.head
            && through > cutoff
        {
            let mut hidden = self.names.hidden().cloned().unwrap_or_default();
            hidden.hide(cutoff, through);
            let hidden = Arc::new(hidden);
            self.earliest_commit = self.earliest_commit.filter(|earliest| *earliest <= cutoff);
            self.head = self.earliest_commit.map(|_| self.head_as_of(cutoff));
            self.names.hide_commits(Arc::clone(&hidden));
            self.holder_lineages.hide_commits(Arc::clone(&hidden));
            self.member_groups.hide_commits(hidden);
        }
        Ok(self)
    }

    /// The newest commit this index shows at or before `cutoff`; `cutoff`
    /// itself, which no shown commit exceeds, behind the last checkpoint.
    fn head_as_of(&self, cutoff: CommitId) -> CommitId {
        self.touched
            .newest_shown(cutoff, self.names.hidden())
            .unwrap_or(cutoff)
    }

    /// Starts the touched-row log over, once this index reads clean over a
    /// checkpoint recording `earliest` and `head`.
    pub(crate) fn adopt_checkpointed_span(
        &mut self,
        earliest: Option<CommitId>,
        head: Option<CommitId>,
    ) {
        self.earliest_commit = earliest;
        self.head = head;
        self.touched = TouchedRowLog::starting_after(head);
    }

    /// Whether some shared row still records commits this branch does not read.
    pub(crate) fn hides_commits(&self) -> bool {
        self.names.hidden().is_some()
    }

    /// This index with every row a hidden commit wrote rewritten as the branch
    /// sees it, reading cold rows from `store`.
    ///
    /// Complexity: O(rows the hidden commits wrote), or O(names) once for a fork
    /// behind the last checkpoint. For checkpoint capture only.
    pub(crate) fn materialized_in(&self, store: Option<&ColdNamingStore>) -> Result<Self, Cause> {
        let mut written = self.rewrite_hidden_in(store)?;
        written.show_all_rows();
        Ok(written)
    }

    /// Rewrites hidden rows while keeping the overlay active over the cold route.
    pub(super) fn rewrite_hidden_in(&self, store: Option<&ColdNamingStore>) -> Result<Self, Cause> {
        let written = self.fork_to(self.branch_id.clone(), self.base().cloned());
        let Some(hidden) = self.names.hidden() else {
            return Ok(written);
        };
        let (mut rows, complete) = self.touched.rows_hidden_by(hidden);
        if !complete {
            self.scan_hidden_rows(hidden, store, &mut rows)?;
        }
        self.written_over(written, &rows, hidden, store)
    }

    /// The oldest commit a fork of unchanged source rows reads back to, and the
    /// newest it hides. Such forks in newest-first order write out
    /// incrementally through [`Self::materialized_after`].
    pub(crate) fn hidden_span(&self) -> Option<(CommitId, CommitId)> {
        self.names.hidden()?.only_range()
    }

    /// Like [`Self::materialized_in`], continuing from `newer` already written
    /// out as `newer_written`: a fork sharing this one's rows that hides fewer
    /// commits. `None` when `newer` is not one.
    ///
    /// Complexity: O(rows written by the commits only this fork hides).
    pub(crate) fn materialized_after(
        &self,
        newer: &Self,
        newer_written: &Self,
        store: Option<&ColdNamingStore>,
    ) -> Result<Option<Self>, Cause> {
        let (Some(hidden), Some((after, through)), Some((newer_after, newer_through))) =
            (self.names.hidden(), self.hidden_span(), newer.hidden_span())
        else {
            return Ok(None);
        };
        if through != newer_through
            || after > newer_after
            || !self.names.reads_same_rows(&newer.names, store)
            || !self
                .holder_lineages
                .reads_same_rows(&newer.holder_lineages, store)
            || !self
                .lineage_names
                .reads_same_rows(&newer.lineage_names, store)
            || !self
                .lineage_holders
                .reads_same_rows(&newer.lineage_holders, store)
            || !self
                .member_groups
                .reads_same_rows(&newer.member_groups, store)
        {
            return Ok(None);
        }
        let Some(rows) = self.touched.rows_within(after, newer_after) else {
            return Ok(None);
        };
        let mut written = newer_written.fork_to(self.branch_id.clone(), self.base().cloned());
        written.retention_floor = self.retention_floor;
        written.earliest_commit = self.earliest_commit;
        written.head = self.head;
        let mut written = self.written_over(written, &rows, hidden, store)?;
        written.show_all_rows();
        Ok(Some(written))
    }

    /// `written` with `rows` as this branch sees them.
    fn written_over(
        &self,
        mut written: Self,
        rows: &TouchedRows,
        hidden: &HiddenCommits,
        store: Option<&ColdNamingStore>,
    ) -> Result<Self, Cause> {
        for lineage in &rows.bound_names {
            written.lineage_names.remove_blind(lineage);
        }
        for lineage in &rows.bound_holders {
            written.lineage_holders.remove_blind(lineage);
        }
        self.write_names(&mut written, rows, hidden, store)?;
        self.write_holders(&mut written, rows, hidden, store)?;
        for member in &rows.members {
            let Some(row) = self.member_groups.recorded_in(member, store)? else {
                continue;
            };
            match row.view(hidden) {
                RowView::Whole => {}
                RowView::Part(tenures) => written.member_groups.insert(*member, tenures),
                RowView::Absent => written.member_groups.remove_blind(member),
            }
        }
        Ok(written)
    }

    fn show_all_rows(&mut self) {
        self.names.show_every_commit();
        self.holder_lineages.show_every_commit();
        self.member_groups.show_every_commit();
    }

    fn write_names(
        &self,
        written: &mut Self,
        rows: &TouchedRows,
        hidden: &HiddenCommits,
        store: Option<&ColdNamingStore>,
    ) -> Result<(), Cause> {
        for key in &rows.names {
            let Some(row) = self.names.recorded_in(key, store)? else {
                continue;
            };
            match row.view(hidden) {
                RowView::Whole => {}
                RowView::Part(entry) => written.names.insert(*key, entry),
                RowView::Absent => written.names.remove_blind(key),
            }
        }
        Ok(())
    }

    fn write_holders(
        &self,
        written: &mut Self,
        rows: &TouchedRows,
        hidden: &HiddenCommits,
        store: Option<&ColdNamingStore>,
    ) -> Result<(), Cause> {
        for holder in &rows.holders {
            let Some(row) = self.holder_lineages.recorded_in(holder, store)? else {
                continue;
            };
            match row.view(hidden) {
                RowView::Whole => {}
                RowView::Part(epochs) => written.holder_lineages.insert(*holder, epochs),
                RowView::Absent => written.holder_lineages.remove_blind(holder),
            }
        }
        Ok(())
    }

    /// Adds rows recording hidden commits from before the log began.
    fn scan_hidden_rows(
        &self,
        hidden: &HiddenCommits,
        store: Option<&ColdNamingStore>,
        rows: &mut TouchedRows,
    ) -> Result<(), Cause> {
        self.names
            .scan_recorded(&[self.names.table()], store, |key, row| {
                if !matches!(row.view(hidden), RowView::Whole) {
                    rows.names.insert(key);
                    rows.bound_names
                        .extend(row.lineages_bound_at_hidden(hidden));
                }
                Ok(true)
            })?;
        self.holder_lineages.scan_recorded(
            &[self.holder_lineages.table()],
            store,
            |holder, row| {
                if !matches!(row.view(hidden), RowView::Whole) {
                    rows.holders.insert(holder);
                    rows.bound_holders
                        .extend(row.lineages_bound_at_hidden(hidden));
                }
                Ok(true)
            },
        )?;
        self.member_groups
            .scan_recorded(&[self.member_groups.table()], store, |member, row| {
                if !matches!(row.view(hidden), RowView::Whole) {
                    rows.members.insert(member);
                }
                Ok(true)
            })?;
        Ok(())
    }
}
