//! Freeze pins each branch's actual naming bases in O(branches + schemes).
//! Seal edits touched pages or materializes branches with mixed bases.

use std::collections::{BTreeMap, BTreeSet};

use worth_relational_storage::internal_port::storage::residency::chunked::member_io::ChunkMemberSink;

use crate::contracts::history::data::coordinates::{BranchId, CommitId};
use crate::contracts::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use crate::lineage::groups::{BranchGroupState, GroupStateDenial};
use crate::lineage::naming_pages::builder::seal_pages;
use crate::lineage::naming_pages::store::ColdNamingStore;
use crate::lineage::naming_pages::tables::{branch_key_digest, row_key, GROUP_LOG};
use crate::lineage::naming_pages::{
    BranchNamingRoot, CheckpointNamingState, GroupStateHeader, NameIndexHeader, RetiredBranchFork,
    SchemeHeader,
};
use crate::lineage::tiered::{CowMap, NamingBaseLink, PinnedNamingStore};

use super::branch_tables::BranchTable;
use super::cold_naming::CapturedNamingBranches;
use super::group_states::PublishedGroupLineage;
use super::name_indexes::BranchNameIndex;
use super::LineageSubsystem;

#[path = "naming_capture_carry.rs"]
mod carry;
#[path = "naming_capture_delta.rs"]
mod delta;
#[path = "naming_capture_diff.rs"]
mod diff;
#[path = "naming_capture_forest.rs"]
mod forest;
#[path = "naming_capture_historical.rs"]
mod historical;

pub(super) struct FrozenBranch {
    pub(super) index: Option<BranchNameIndex>,
    pub(super) groups: Option<Result<BranchGroupState, GroupStateDenial>>,
    pub(super) redo_tip: Option<CommitId>,
}

impl FrozenBranch {
    /// Returns `Some(common)` if every present live component shares the exact
    /// same cold base (`None` or `Some(same_link)`), or `None` when components
    /// have mixed cold bases (e.g. truncated resident naming + shared cold groups).
    fn unified_base(&self) -> Option<Option<&NamingBaseLink>> {
        let mut bases: Vec<Option<&NamingBaseLink>> = Vec::with_capacity(3);
        if let Some(BranchNameIndex::Current(index)) = &self.index {
            bases.push(index.base());
        }
        if let Some(Ok(groups)) = &self.groups {
            bases.push(groups.base());
        }
        let first = bases.first().copied().unwrap_or(None);
        if bases.iter().all(|b| *b == first) {
            Some(first)
        } else {
            None
        }
    }

    fn headers(&self, branch: BranchId) -> BranchNamingRoot {
        let index = self.index.as_ref().map(|slot| match slot {
            BranchNameIndex::Current(index) => NameIndexHeader {
                earliest_commit: index.earliest_commit().map(|c| c.0),
                head: index.head().map(|c| c.0),
                retention_floor: index.retention_floor().map(|c| c.0),
                unavailable: false,
            },
            BranchNameIndex::Unavailable(_) => NameIndexHeader {
                earliest_commit: None,
                head: None,
                retention_floor: None,
                unavailable: true,
            },
        });
        let groups = self.groups.as_ref().map(|slot| match slot {
            Ok(groups) => GroupStateHeader {
                earliest_commit: groups.earliest_commit().map(|c| c.0),
                latest_commit: groups.latest_commit().map(|c| c.0),
                schemes: groups
                    .scheme_headers()
                    .map(|(id, rule, born)| SchemeHeader {
                        id: id.to_owned(),
                        rule: rule.canonical_tag(),
                        born: born.0,
                    })
                    .collect(),
                unavailable: false,
            },
            Err(_) => GroupStateHeader {
                earliest_commit: None,
                latest_commit: None,
                schemes: Vec::new(),
                unavailable: true,
            },
        });
        BranchNamingRoot {
            branch,
            naming: None,
            index,
            groups,
            pages: Vec::new(),
            delta_base: None,
            redo_tip: self.redo_tip,
        }
    }

    pub(super) fn latest_commit(&self) -> u64 {
        let i = match &self.index {
            Some(BranchNameIndex::Current(idx)) => idx.head().map_or(0, |c| c.0),
            _ => 0,
        };
        let g = self
            .groups
            .as_ref()
            .and_then(|s| s.as_ref().ok())
            .and_then(|g| g.latest_commit())
            .map_or(0, |c| c.0);
        i.max(g)
    }

    pub(super) fn has_active_index(&self) -> bool {
        matches!(self.index, Some(BranchNameIndex::Current(_)))
    }

    pub(super) fn index_retention_floor(&self) -> Option<CommitId> {
        match &self.index {
            Some(BranchNameIndex::Current(idx)) => idx.retention_floor(),
            _ => None,
        }
    }

    fn delta_len(&self) -> usize {
        (match &self.index {
            Some(BranchNameIndex::Current(i)) => i.delta_len(),
            _ => 0,
        }) + self
            .groups
            .as_ref()
            .and_then(|s| s.as_ref().ok())
            .map_or(0, |g| g.delta_len())
    }

    fn encoded_changes(&self) -> Vec<(Vec<u8>, Option<Vec<u8>>)> {
        let mut out = Vec::new();
        if let Some(BranchNameIndex::Current(i)) = &self.index {
            out.extend(i.encoded_changes());
        }
        if let Some(Ok(g)) = &self.groups {
            for s in g.schemes_raw() {
                out.extend(s.encoded_changes());
            }
        }
        out
    }

    fn collect_encoded_in(
        &self,
        store: Option<&ColdNamingStore>,
    ) -> Result<Vec<(Vec<u8>, Option<Vec<u8>>)>, Cause> {
        let mut out = Vec::new();
        if let Some(BranchNameIndex::Current(i)) = &self.index {
            out.extend(i.collect_encoded_in(store)?);
        }
        if let Some(Ok(g)) = &self.groups {
            for s in g.schemes_raw() {
                out.extend(s.collect_encoded_in(store)?);
            }
        }
        Ok(out)
    }
}

/// The runtime's naming state frozen for one capture.
///
/// Pins the exact checkpoint naming store (and its directory custody) active
/// at freeze time so a concurrent checkpoint ACK cannot swap the base out
/// from underneath this capture before sealing finishes.
/// Frozen naming routes with custody of the store they were frozen against.
pub struct FrozenLineageNaming {
    branches: BTreeMap<BranchId, FrozenBranch>,
    branch_forks: CowMap<BranchId, (BranchId, CommitId)>,
    captured_branches: CapturedNamingBranches,
    group_log: im::Vector<PublishedGroupLineage>,
    cold: Option<PinnedNamingStore>,
}

impl std::fmt::Debug for FrozenLineageNaming {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FrozenLineageNaming")
            .field("branches", &self.branches.len())
            .field("group_log", &self.group_log.len())
            .finish_non_exhaustive()
    }
}

impl LineageSubsystem {
    /// Shares the current branch roots and pins their cold store.
    pub fn freeze_naming(&self) -> FrozenLineageNaming {
        let state = self.state.read();
        let mut ids: BTreeSet<BranchId> = state.name_indexes.by_branch.keys().cloned().collect();
        ids.extend(state.group_states.by_branch.keys().cloned());
        ids.extend(state.navigation_leads.keys().cloned());
        let branches: BTreeMap<BranchId, FrozenBranch> = ids
            .into_iter()
            .map(|branch| {
                // A navigated branch is captured at its lead; reopen cuts it
                // at the branch head again.
                let lead = state.navigation_lead(&branch);
                let index = match lead {
                    Some(lead) => lead.index.as_ref(),
                    None => state.name_indexes.by_branch.get(&branch),
                };
                let groups = match lead {
                    Some(lead) => lead.groups.as_ref(),
                    None => state.group_states.by_branch.get(&branch),
                };
                let frozen = FrozenBranch {
                    index: index.map(BranchTable::separate),
                    groups: groups.map(BranchTable::separate),
                    redo_tip: lead.map(|lead| lead.tip),
                };
                (branch, frozen)
            })
            .collect();
        let captured_branches = branches
            .iter()
            .map(|(branch, frozen)| {
                let generation = state.branch_generations.get(branch).copied().unwrap_or(0);
                let hidden = frozen
                    .groups
                    .as_ref()
                    .and_then(|g| g.as_ref().ok())
                    .and_then(BranchGroupState::hidden_commits);
                (branch.clone(), (generation, hidden))
            })
            .collect();
        let cold = state.cold_naming.as_ref().and_then(|source| source.store());
        FrozenLineageNaming {
            branches,
            branch_forks: state.fork_ancestry.parents().clone(),
            captured_branches,
            group_log: state.published_group_lineage.clone(),
            cold,
        }
    }
}

impl FrozenLineageNaming {
    /// Stage cleanup on the frozen roots. The ordinary acknowledgement
    /// installs the result only for unchanged branch mutation stamps.
    pub fn reclaim_unselected_groups(&mut self, commits: &[CommitId]) -> Result<(), Cause> {
        for branch in self.branches.values_mut() {
            if let Some(Ok(groups)) = &mut branch.groups {
                *groups = groups.reclaim_unselected(commits)?;
            }
        }
        Ok(())
    }

    /// The exact checkpoint store pinned when this capture was frozen, if any.
    pub fn cold_store(&self) -> Option<&PinnedNamingStore> {
        self.cold.as_ref()
    }

    pub fn captured_branches(&self) -> &CapturedNamingBranches {
        &self.captured_branches
    }

    /// Exact retired ancestry needed by an in-memory recovery image.
    pub fn retired_checkpoint_forks(&self, branches: BTreeSet<BranchId>) -> Vec<RetiredBranchFork> {
        forest::build_fork_forest(self, None, &branches).retired_forks
    }

    /// Seals the committed branch roster and group log into `sink`.
    /// Complexity: O(names + fork deltas + rows of touched pages).
    pub fn seal(
        &self,
        committed_branches: &[BranchId],
        sink: &mut dyn ChunkMemberSink,
    ) -> Result<CheckpointNamingState, Cause> {
        self.seal_with_diff_visits(committed_branches, sink)
            .map(|(state, _)| state)
    }

    /// Like [`Self::seal`], also returning total `CowMap` diff nodes visited
    /// across candidate counting probes.
    pub fn seal_with_diff_visits(
        &self,
        committed_branches: &[BranchId],
        sink: &mut dyn ChunkMemberSink,
    ) -> Result<(CheckpointNamingState, usize), Cause> {
        let all_branches: BTreeSet<BranchId> = committed_branches.iter().cloned().collect();
        let written = self.historical_forks_written_out()?;
        let sealed = written.as_ref().unwrap_or(self);
        let (roots, retired_forks, visited) =
            delta::seal_all_branches(sealed, &all_branches, sink)?;
        let (group_log, group_log_through) = self.seal_group_log(sink)?;
        Ok((
            CheckpointNamingState {
                branches: roots,
                group_log,
                group_log_through,
                retired_forks,
            },
            visited,
        ))
    }

    fn seal_group_log(
        &self,
        sink: &mut dyn ChunkMemberSink,
    ) -> Result<
        (
            Vec<crate::lineage::naming_pages::NamingPageRef>,
            Option<u64>,
        ),
        Cause,
    > {
        use crate::lineage::naming_pages::codec::NamingCodec;
        let store = self.cold.as_ref();
        let through = store.and_then(|store| store.state().group_log_through);
        let mut next_ordinal: u64 = store
            .and_then(|store| {
                store
                    .state()
                    .group_log
                    .iter()
                    .rev()
                    .find(|p| p.last.first() == Some(&GROUP_LOG))
            })
            .map(|p| {
                <((u64, CommitId), [u8; 32])>::from_bytes(&p.last[1..]).map(|((ord, _), _)| ord)
            })
            .transpose()?
            .unwrap_or(0);
        let mut pending: Vec<_> = self
            .group_log
            .iter()
            .filter(|record| through.is_none_or(|t| record.commit.0 > t))
            .collect();
        pending.sort_unstable_by(|a, b| {
            a.commit
                .cmp(&b.commit)
                .then_with(|| branch_key_digest(&a.branch).cmp(&branch_key_digest(&b.branch)))
        });
        let mut changes = Vec::with_capacity(pending.len());
        let mut newest = through;
        for record in pending {
            next_ordinal = next_ordinal.checked_add(1).ok_or(Cause::Damaged)?;
            let frame = crate::durability::naming::encode_group_lineage_frame(&record.transitions)
                .map_err(|_| Cause::Damaged)?;
            let key = row_key(
                GROUP_LOG,
                &(
                    (next_ordinal, record.commit),
                    branch_key_digest(&record.branch),
                ),
            );
            changes.push((key, Some(frame)));
            newest = Some(newest.map_or(record.commit.0, |at| at.max(record.commit.0)));
        }
        let prior = store.map(|store| (store.store().as_ref(), store.state().group_log.as_slice()));
        Ok((seal_pages(prior, changes, sink)?, newest))
    }
}
