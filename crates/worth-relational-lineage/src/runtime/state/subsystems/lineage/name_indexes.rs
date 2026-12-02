//! Runtime maintenance of each branch's derived persistent-name index.
//!
//! Derived from canonical lineage events installed in publication order; a
//! refused batch marks that branch unavailable until canonical rebuild.

use std::collections::BTreeSet;

use crate::contracts::history::data::coordinates::{BranchId, CommitId};
use crate::contracts::lineage::data::events::LineageEventRecord;
use crate::lineage::index::{
    PersistentNameBranchIndex, PersistentNameCommittedBatch, PersistentNameIndexDenial,
};
use crate::lineage::tiered::NamingReadScope;

use super::branch_tables::{BranchTable, BranchTables};
use super::group_states::PublishedGroupLineage;
use super::naming_rebuild::named_holders;
use super::recovery_token::FullLineageRecoveryToken;
use super::state::PublishedLineageEvent;
use super::{LineageState, LineageSubsystem};

/// One branch's derived name index, or the refusal that stopped it.
#[derive(Debug)]
pub(super) enum BranchNameIndex {
    Current(PersistentNameBranchIndex),
    Unavailable(PersistentNameIndexDenial),
}

impl BranchTable for BranchNameIndex {
    fn separate(&self) -> Self {
        match self {
            Self::Current(index) => {
                Self::Current(index.fork_to(index.branch_id().clone(), index.base().cloned()))
            }
            Self::Unavailable(denial) => Self::Unavailable(denial.clone()),
        }
    }
}

/// Every branch's derived name index.
///
/// Deliberately not `Clone`: [`Self::fork_all`] shares tables copy-on-write.
#[derive(Debug, Default)]
pub(crate) struct BranchNameIndexes {
    pub(super) by_branch: BranchTables<BranchNameIndex>,
}

impl BranchNameIndexes {
    /// The branch's current index, its recorded refusal, or an empty index
    /// for a branch that has published no named lineage yet.
    pub(super) fn read(
        &self,
        branch_id: &BranchId,
    ) -> Result<Option<&PersistentNameBranchIndex>, &PersistentNameIndexDenial> {
        match self.by_branch.get(branch_id) {
            None => Ok(None),
            Some(BranchNameIndex::Current(index)) => Ok(Some(index)),
            Some(BranchNameIndex::Unavailable(denial)) => Err(denial),
        }
    }

    pub(super) fn clear(&mut self) {
        self.by_branch.clear();
    }

    /// Every index for a forked runtime, preserving each branch's own cold base.
    ///
    /// Complexity: O(1).
    pub(super) fn fork_all(&self) -> Self {
        Self {
            by_branch: self.by_branch.shared(),
        }
    }

    /// Ingests one commit's events for `branch_id`, creating a pure-resident
    /// index on its first named lineage.
    ///
    /// Complexity: O(batch events), independent of retained names or commits.
    fn ingest(&mut self, branch_id: &BranchId, batch: &PersistentNameCommittedBatch) {
        if self.by_branch.get(branch_id).is_none() {
            let empty = PersistentNameBranchIndex::new(branch_id.clone(), None);
            self.by_branch
                .insert(branch_id.clone(), BranchNameIndex::Current(empty));
        }
        if let Some(slot) = self.by_branch.get_mut(branch_id)
            && let BranchNameIndex::Current(index) = slot
            && let Err(denial) = index.apply(batch)
        {
            *slot = BranchNameIndex::Unavailable(denial);
        }
    }
}

impl LineageSubsystem {
    /// Runs `read` over `branch_id`'s derived name index under the lineage
    /// read lock; `None` is a branch with no named lineage yet. Rows `read`
    /// faults from cold pages live in the boundary's scope; a fault that
    /// failed refuses the whole read typed.
    ///
    /// The lock is held only for `read`, which must not reenter lineage
    /// installation.
    pub fn read_name_index<T>(
        &self,
        branch_id: &BranchId,
        read: impl FnOnce(Option<&PersistentNameBranchIndex>, &NamingReadScope) -> T,
    ) -> Result<T, PersistentNameIndexDenial> {
        let state = self.state.read();
        let scope = NamingReadScope::new();
        let answer = state
            .name_indexes
            .read(branch_id)
            .map(|index| read(index, &scope))
            .map_err(Clone::clone)?;
        scope.settle_index()?;
        Ok(answer)
    }
}

impl LineageState {
    /// Ingests the events installed at positions `from..` (one commit) into
    /// their branch indexes.
    pub(super) fn ingest_installed_name_events(&mut self, from: usize, from_group: usize) {
        let mut name_indexes = std::mem::take(&mut self.name_indexes);
        let groups: Vec<_> = (from_group..self.published_group_lineage.len())
            .map(|position| &self.published_group_lineage[position])
            .collect();
        let events =
            (from..self.published_events.len()).map(|position| &self.published_events[position]);
        let batches = self.name_batches(events, &groups);
        for (branch_id, batch) in &batches {
            self.bump_branch_generation(branch_id);
            name_indexes.ingest(branch_id, batch);
        }
        for fork in self.forks_inheriting(&batches) {
            self.bump_branch_generation(&fork);
            let rebuilt = match self.full_history.as_ref() {
                Some(full) => self.rebuild_branch_name_index(full, &fork, CommitId(u64::MAX)),
                None => {
                    BranchNameIndex::Unavailable(PersistentNameIndexDenial::CheckpointedUnavailable)
                }
            };
            name_indexes.by_branch.insert(fork, rebuilt);
        }
        self.name_indexes = name_indexes;
    }

    /// Forked branches whose inherited history reaches one of `batches`,
    /// queried via cutoff-indexed `fork_children` (`O(log C + inheriting)`).
    fn forks_inheriting(
        &self,
        batches: &[(BranchId, PersistentNameCommittedBatch)],
    ) -> Vec<BranchId> {
        if self.fork_children.is_empty() || batches.is_empty() {
            return Vec::new();
        }
        let mut affected = BTreeSet::new();
        let mut stack: Vec<(&BranchId, CommitId, CommitId)> = Vec::new();
        for (branch, batch) in batches {
            if self.fork_children.contains_key(branch) {
                stack.push((branch, batch.commit(), CommitId(u64::MAX)));
            }
        }
        while let Some((parent, batch_commit, inherited_bound)) = stack.pop() {
            let Some(by_cutoff) = self.fork_children.get(parent) else {
                continue;
            };
            for (&fork_commit, children) in by_cutoff.iter_from(&batch_commit) {
                let bound = inherited_bound.min(fork_commit);
                if bound < batch_commit {
                    continue;
                }
                for child in children {
                    if affected.insert(child.clone()) {
                        stack.push((child, batch_commit, bound));
                    }
                }
            }
        }
        affected.into_iter().collect()
    }

    /// Ingests readmitted events that arrived in canonical order.
    pub(super) fn ingest_readmitted_name_events(&mut self, positions: &[usize]) {
        let events: Vec<_> = positions
            .iter()
            .map(|position| self.published_events[*position].clone())
            .collect();
        let mut name_indexes = std::mem::take(&mut self.name_indexes);
        let mut groups: Vec<_> = events
            .iter()
            .filter_map(|p| self.group_lineage_at(p.event.branch_id(), p.publication_commit_id))
            .collect();
        groups.dedup_by_key(|record| record.commit);
        for (branch_id, batch) in self.name_batches(&events, &groups) {
            name_indexes.ingest(&branch_id, &batch);
        }
        self.name_indexes = name_indexes;
    }

    /// Starts `target`'s index from `source`'s at `fork_commit`, sharing every
    /// table and refusing a fork below the retention floor.
    ///
    /// Complexity: O(log branches), independent of names and history.
    pub(super) fn fork_name_index(
        &mut self,
        target: &BranchId,
        source: &BranchId,
        fork_commit: CommitId,
    ) {
        let inherited = match self.fork_source_index(source, fork_commit) {
            Some(BranchNameIndex::Current(index)) => {
                match index.fork_at(target.clone(), fork_commit) {
                    Ok(fork) => BranchNameIndex::Current(fork),
                    Err(denial) => BranchNameIndex::Unavailable(denial),
                }
            }
            Some(BranchNameIndex::Unavailable(denial)) => {
                BranchNameIndex::Unavailable(denial.clone())
            }
            None => match self.full_history.as_ref() {
                Some(full) if self.has_recorded_lineage(source) => {
                    self.rebuild_branch_name_index(full, target, CommitId(u64::MAX))
                }
                _ => BranchNameIndex::Current(PersistentNameBranchIndex::new(target.clone(), None)),
            },
        };
        self.name_indexes
            .by_branch
            .insert(target.clone(), inherited);
    }

    /// Whether `branch` has events of its own or a fork ancestry to rebuild from.
    fn has_recorded_lineage(&self, branch: &BranchId) -> bool {
        self.resolution_indexes.has_branch_events(branch) || self.branch_forks.contains_key(branch)
    }

    /// Rebuilds every branch index from the installed canonical events.
    pub(crate) fn rebuild_name_indexes(&mut self, full: &FullLineageRecoveryToken) {
        full.assert_owner(self.state_id);
        let mut branches: Vec<BranchId> = self.branch_forks.keys().cloned().collect();
        branches.extend(
            self.published_events
                .iter()
                .map(|p| p.event.branch_id().clone()),
        );
        branches.sort();
        branches.dedup();
        let rebuilt = branches
            .into_iter()
            .map(|branch| {
                let index = self.rebuild_branch_name_index(full, &branch, CommitId(u64::MAX));
                (branch, index)
            })
            .collect();
        self.name_indexes = BranchNameIndexes { by_branch: rebuilt };
    }

    /// `branch`'s index through `cutoff` along its fork ancestry.
    pub(super) fn rebuild_branch_name_index(
        &self,
        _full: &FullLineageRecoveryToken,
        branch: &BranchId,
        cutoff: CommitId,
    ) -> BranchNameIndex {
        let ancestry = self.ancestry(branch, cutoff);
        let mut index: Option<PersistentNameBranchIndex> = None;
        for (ancestor, bound) in ancestry.iter().rev() {
            let mut current = match index.take() {
                Some(inherited) => inherited.rebranched(ancestor.clone()),
                None => PersistentNameBranchIndex::new(ancestor.clone(), None),
            };
            let own: Vec<_> = self
                .published_events
                .iter()
                .filter(|p| {
                    p.event.branch_id() == ancestor
                        && p.publication_commit_id <= *bound
                        && !self.navigation_hides(ancestor, p.publication_commit_id, *bound)
                })
                .cloned()
                .collect();
            let groups = self.own_group_lineage(ancestor, *bound);
            for (_, batch) in self.name_batches(&own, &groups) {
                if let Err(denial) = current.apply(&batch) {
                    return BranchNameIndex::Unavailable(denial);
                }
            }
            index = Some(current);
        }
        BranchNameIndex::Current(index.expect("the ancestry always holds the branch itself"))
    }

    /// `branch` and its fork ancestors, nearest first, with inherited cutoffs.
    pub(super) fn ancestry(
        &self,
        branch: &BranchId,
        cutoff: CommitId,
    ) -> Vec<(BranchId, CommitId)> {
        let mut ancestry = vec![(branch.clone(), cutoff)];
        let mut visited = BTreeSet::from([branch.clone()]);
        while let Some((parent, fork_commit)) = ancestry
            .last()
            .and_then(|(child, _)| self.branch_forks.get(child))
        {
            if !visited.insert(parent.clone()) {
                break;
            }
            let inherited = ancestry.last().map_or(cutoff, |(_, bound)| *bound);
            ancestry.push((parent.clone(), inherited.min(*fork_commit)));
        }
        ancestry
    }

    /// Groups consecutive events by branch and commit into committed batches.
    fn name_batches<'event>(
        &self,
        events: impl IntoIterator<Item = &'event PublishedLineageEvent>,
        groups: &[&PublishedGroupLineage],
    ) -> Vec<(BranchId, PersistentNameCommittedBatch)> {
        let mut batches: Vec<(BranchId, CommitId, Vec<LineageEventRecord>)> = Vec::new();
        for published in events {
            let branch = published.event.branch_id();
            let ev = published.event.as_ref().clone();
            match batches.last_mut() {
                Some((lb, c, run)) if lb == branch && *c == published.publication_commit_id => {
                    run.push(ev);
                }
                _ => batches.push((branch.clone(), published.publication_commit_id, vec![ev])),
            }
        }
        for r in groups {
            if !batches
                .iter()
                .any(|(b, c, _)| *b == r.branch && *c == r.commit)
            {
                batches.push((r.branch.clone(), r.commit, Vec::new()));
            }
        }
        batches.sort_by_key(|(_, commit, _)| *commit);
        batches
            .into_iter()
            .map(|(branch, commit, run)| {
                let (e, r) = named_holders(&run, &self.nodes, &self.relation_lineage_holders);
                let mut batch =
                    PersistentNameCommittedBatch::new(commit).with_lineage_events(run, e, r);
                if let Some(rec) = groups
                    .iter()
                    .find(|g| g.branch == branch && g.commit == commit)
                {
                    batch = batch.with_published_group_transitions(rec.transitions.clone());
                }
                (branch, batch)
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "fork_children_conformance_trace.rs"]
mod fork_children_conformance_trace;
