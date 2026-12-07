//! Writes historical forks' shared rows out before a capture seals them.
//!
//! A fork behind its source's head hides ancestor commits at read. A sealed
//! page holds exactly its branch's rows, so a capture removes those commits
//! here, in the checkpoint lane. Forks of one source that wrote nothing yet are
//! written newest first, each from the one before it.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use super::{FrozenBranch, FrozenLineageNaming};
use crate::contracts::history::data::coordinates::BranchId;
use crate::contracts::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use crate::lineage::index::PersistentNameBranchIndex;
use crate::lineage::naming_pages::store::ColdNamingStore;
use crate::runtime::state::subsystems::lineage::branch_tables::BranchTable;
use crate::runtime::state::subsystems::lineage::name_indexes::BranchNameIndex;

impl FrozenLineageNaming {
    /// This capture with every historical fork's index and groups written out,
    /// or `None` when no branch hides ancestor commits.
    ///
    /// Complexity: O(branches + rows the hidden commits wrote), plus O(names)
    /// for each fork behind the last checkpoint.
    pub(super) fn historical_forks_written_out(&self) -> Result<Option<Self>, Cause> {
        let mut forks: Vec<_> = self
            .branches
            .iter()
            .filter_map(|(id, frozen)| Some((id, frozen.historical_index()?)))
            .collect();
        if forks.is_empty()
            && !self
                .captured_branches
                .values()
                .any(|(_, hidden)| hidden.is_some())
        {
            return Ok(None);
        }
        forks.sort_by_key(|(_, index)| {
            let span = index.hidden_span();
            (
                span.map(|(_, through)| through),
                Reverse(span.map(|(after, _)| after)),
            )
        });
        let store = self.cold.as_ref().map(|pinned| pinned.store().as_ref());
        let mut written = write_out(&forks, store)?;
        let branches = self
            .branches
            .iter()
            .map(|(id, frozen)| Ok((id.clone(), frozen.written_out(written.remove(id), store)?)))
            .collect::<Result<_, Cause>>()?;
        Ok(Some(Self {
            branches,
            branch_forks: self.branch_forks.clone(),
            captured_branches: self.captured_branches.clone(),
            group_log: self.group_log.clone(),
            cold: self.cold.clone(),
        }))
    }
}

fn write_out(
    newest_first: &[(&BranchId, &PersistentNameBranchIndex)],
    store: Option<&ColdNamingStore>,
) -> Result<BTreeMap<BranchId, PersistentNameBranchIndex>, Cause> {
    let mut written: BTreeMap<BranchId, PersistentNameBranchIndex> = BTreeMap::new();
    let mut newer: Option<(&BranchId, &PersistentNameBranchIndex)> = None;
    for &(id, index) in newest_first {
        let continued = match newer.and_then(|(id, newer)| Some((newer, written.get(id)?))) {
            Some((newer, newer_written)) => {
                index.materialized_after(newer, newer_written, store)?
            }
            None => None,
        };
        let out = match continued {
            Some(out) => out,
            None => index.materialized_in(store)?,
        };
        written.insert(id.clone(), out);
        newer = Some((id, index));
    }
    Ok(written)
}

impl FrozenBranch {
    fn historical_index(&self) -> Option<&PersistentNameBranchIndex> {
        match &self.index {
            Some(BranchNameIndex::Current(index)) if index.hides_commits() => Some(index),
            _ => None,
        }
    }

    /// This branch with its groups written out, and `written` as its index when
    /// one was.
    fn written_out(
        &self,
        written: Option<PersistentNameBranchIndex>,
        store: Option<&ColdNamingStore>,
    ) -> Result<Self, Cause> {
        Ok(Self {
            index: match written {
                Some(written) => Some(BranchNameIndex::Current(written)),
                None => self.index.as_ref().map(BranchTable::separate),
            },
            groups: match &self.groups {
                Some(Ok(groups)) => Some(Ok(groups.settled_in(store)?)),
                other => other.as_ref().map(BranchTable::separate),
            },
            redo_tip: self.redo_tip,
        })
    }
}
