//! The retained commits one head has and another commit does not.
use std::num::NonZeroUsize;
use std::sync::Arc;

use worth_execution::ExecutionRequest;

use super::merge_base::CatalogView;
use super::support::{effective_parent, is_retained};
use super::traversal::protect_installed;
use super::{
    CompositeHistoryCatalog, CompositeHistoryProtectionObligation, CompositeMergeBaseDenial,
    CompositeRuntimeWorldCommit,
};
use crate::history::{dag, EventId};
use crate::identity::CompositeCommitIdentity;
use worth_foundational::facade::HomeIncarnationDomain;

/// One commit of a range, and the retained commit its mainline continues.
///
/// Retirement may have spliced out commits between the two. What they changed
/// is then part of this commit's change.
#[derive(Debug)]
pub struct RetainedRangeCommit {
    commit: Arc<CompositeRuntimeWorldCommit>,
    mainline: Arc<CompositeRuntimeWorldCommit>,
    home: HomeIncarnationDomain,
}

impl RetainedRangeCommit {
    pub fn commit(&self) -> &CompositeRuntimeWorldCommit {
        &self.commit
    }

    pub fn mainline(&self) -> &CompositeRuntimeWorldCommit {
        &self.mainline
    }

    /// Whether this commit carries another branch's changes. Its own value
    /// changes are then results, never events of their own.
    pub fn is_merge(&self) -> bool {
        self.commit.parent().merged_source().is_some()
    }

    /// The identity of this commit's `op_index`th authored delta.
    pub fn event(&self, op_index: u32) -> EventId {
        EventId {
            origin_home: self.home,
            origin_commit: *self.commit.identity(),
            op_index,
        }
    }
}

/// `Anc(head) \ Anc(below)`, newest first, retained while this lives.
#[derive(Debug)]
pub struct RetainedCommitRange {
    commits: Vec<RetainedRangeCommit>,
    visited: usize,
    _protections: Vec<CompositeHistoryProtectionObligation>,
    _catalog: CompositeHistoryCatalog,
}

impl RetainedCommitRange {
    pub fn commits(&self) -> &[RetainedRangeCommit] {
        &self.commits
    }

    /// Commits the walk read.
    pub const fn visited(&self) -> usize {
        self.visited
    }
}

impl CompositeHistoryCatalog {
    pub(crate) fn exclusive_range(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        home: HomeIncarnationDomain,
        head: &CompositeCommitIdentity,
        below: &CompositeCommitIdentity,
        budget: NonZeroUsize,
    ) -> Result<RetainedCommitRange, CompositeMergeBaseDenial> {
        let state = self.admit_walk(execution, head, below)?;
        let range = dag::exclusive_commits(
            &CatalogView(&state),
            head.ordinal(),
            below.ordinal(),
            budget.get(),
        )?;
        let mut commits = Vec::with_capacity(range.commits.len());
        let mut protections = Vec::with_capacity(2 * range.commits.len());
        let mut retain = |identity: &CompositeCommitIdentity| {
            let entry = state
                .entries
                .get(identity)
                .filter(|_| is_retained(&state, identity))
                .and_then(|slot| slot.get())
                .ok_or(CompositeMergeBaseDenial::HistoryUnavailable)?;
            protections.push(protect_installed(&state, identity)?);
            Ok::<_, CompositeMergeBaseDenial>(entry.shared_commit())
        };
        for ordinal in &range.commits {
            let identity = state
                .by_ordinal
                .get(ordinal)
                .ok_or(CompositeMergeBaseDenial::HistoryUnavailable)?;
            let commit = retain(identity)?;
            // A root has no mainline. `below` descends from it or shares
            // nothing with it, and either way no range can account for it.
            let (mainline, _) = effective_parent(&state, &commit)
                .ok_or(CompositeMergeBaseDenial::HistoryUnavailable)?;
            commits.push(RetainedRangeCommit {
                mainline: retain(&mainline)?,
                commit,
                home,
            });
        }
        Ok(RetainedCommitRange {
            commits,
            visited: range.visited,
            _protections: protections,
            _catalog: self.clone(),
        })
    }
}
