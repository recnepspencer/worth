//! Naming's fork origins and their cutoff-indexed reverse lookup.
use std::collections::BTreeSet;

use crate::contracts::history::data::coordinates::{BranchId, CommitId};
use crate::lineage::tiered::CowMap;

use super::LineageState;

#[derive(Debug, Default, Clone)]
pub(super) struct ForkAncestry {
    parents: CowMap<BranchId, (BranchId, CommitId)>,
    children_by_cutoff: CowMap<BranchId, CowMap<CommitId, BTreeSet<BranchId>>>,
}

impl ForkAncestry {
    /// Forward origins are also the reconstruction inputs captured at checkpoint.
    pub(super) fn parents(&self) -> &CowMap<BranchId, (BranchId, CommitId)> {
        &self.parents
    }

    fn register(&mut self, target: BranchId, source: BranchId, cutoff: CommitId) {
        if let Some((old_source, old_cutoff)) = self.parents.get(&target) {
            if old_source == &source && *old_cutoff == cutoff {
                return;
            }
            let by_cutoff = self
                .children_by_cutoff
                .get_mut(old_source)
                .expect("each fork origin has a reverse parent");
            let children = by_cutoff
                .get_mut(old_cutoff)
                .expect("each fork origin has a reverse cutoff");
            assert!(
                children.remove(&target),
                "each fork origin has a reverse child"
            );
            if children.is_empty() {
                by_cutoff.remove(old_cutoff);
            }
            if by_cutoff.is_empty() {
                self.children_by_cutoff.remove(old_source);
            }
        }
        self.parents
            .insert(target.clone(), (source.clone(), cutoff));
        self.children_by_cutoff
            .get_or_default(&source)
            .get_or_default(&cutoff)
            .insert(target);
    }

    /// Forks inheriting a publication on any of its touched branches. Each
    /// reached parent costs one cutoff seek plus the rows that reach the commit.
    pub(super) fn forks_inheriting<'a>(
        &'a self,
        branches: impl Iterator<Item = &'a BranchId>,
        commit: CommitId,
    ) -> Vec<BranchId> {
        if self.children_by_cutoff.is_empty() {
            return Vec::new();
        }
        let mut affected = BTreeSet::new();
        let mut stack = Vec::new();
        for branch in branches {
            if self.children_by_cutoff.contains_key(branch) {
                stack.push((branch, CommitId(u64::MAX)));
            }
        }
        while let Some((parent, inherited_bound)) = stack.pop() {
            let Some(by_cutoff) = self.children_by_cutoff.get(parent) else {
                continue;
            };
            for (&fork_commit, children) in by_cutoff.iter_from(&commit) {
                let bound = inherited_bound.min(fork_commit);
                if bound < commit {
                    continue;
                }
                for child in children {
                    if affected.insert(child) {
                        stack.push((child, bound));
                    }
                }
            }
        }
        affected.into_iter().cloned().collect()
    }

    /// The branch and its ancestors, nearest first, with inherited cutoffs.
    pub(super) fn ancestors<'a>(
        &'a self,
        branch: &'a BranchId,
        cutoff: CommitId,
    ) -> impl Iterator<Item = (&'a BranchId, CommitId)> {
        let mut next = Some((branch, cutoff));
        let mut visited = BTreeSet::new();
        std::iter::from_fn(move || {
            let (branch, bound) = next.take()?;
            if !visited.insert(branch) {
                return None;
            }
            next = self
                .parents
                .get(branch)
                .map(|(parent, cutoff)| (parent, bound.min(*cutoff)));
            Some((branch, bound))
        })
    }
}

impl LineageState {
    pub fn record_fork_ancestry_metadata(
        &mut self,
        target: BranchId,
        source: BranchId,
        fork_commit_id: CommitId,
    ) {
        self.fork_ancestry.register(target, source, fork_commit_id);
    }
}

#[cfg(test)]
#[path = "fork_children_conformance_trace.rs"]
mod fork_children_conformance_trace;
