//! Merge bases and first-parent fast-forward over what this catalog retains.
//!
//! Retirement only splices out commits with one parent and one child, and those
//! are never a merge base of two others. The walk over the retained commits is
//! therefore a walk over the whole history, until it needs a commit that is gone.
use std::num::NonZeroUsize;
use std::sync::Arc;

use worth_execution::report::Disposition::{CorrectInput, Final};
use worth_execution::ExecutionRequest;

use super::support::{effective_parent, is_retained, lock_state, validate_owner};
use super::traversal::protect_installed;
use super::{
    CompositeHistoryCatalog, CompositeHistoryCatalogDenial, CompositeHistoryCatalogState,
    CompositeHistoryProtectionObligation, CompositeRuntimeWorldCommit, HistoryTraversalControl,
};
use crate::identity::CompositeCommitIdentity;
use worth_runtime_world_history_dag::facade::{
    self as dag, FirstParentRelation, RetainedCommit, RetainedHistory, WalkDenial,
};

/// Every maximal common ancestor of two commits, retained while this lives.
#[derive(Debug)]
pub struct RetainedMergeBases {
    commits: Vec<Arc<CompositeRuntimeWorldCommit>>,
    visited: usize,
    _protections: Vec<CompositeHistoryProtectionObligation>,
    _catalog: CompositeHistoryCatalog,
}

impl RetainedMergeBases {
    /// Newest generation first. More than one is a criss-cross.
    pub fn commits(&self) -> impl ExactSizeIterator<Item = &CompositeRuntimeWorldCommit> {
        self.commits.iter().map(Arc::as_ref)
    }

    /// The base of this identity.
    pub(crate) fn named(
        &self,
        commit: &CompositeCommitIdentity,
    ) -> Option<Arc<CompositeRuntimeWorldCommit>> {
        let named = |base: &&Arc<CompositeRuntimeWorldCommit>| base.identity() == commit;
        self.commits.iter().find(named).cloned()
    }

    /// Commits the walk read. History older than the bases is not read.
    pub const fn visited(&self) -> usize {
        self.visited
    }
}

/// Where a target commit stands on a source commit's first-parent chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FastForwardRelation {
    /// They are one commit.
    AlreadyCurrent,
    /// The source descends from the target by first parents alone.
    FastForward,
    /// It does not, even if a merged parent leads to the target.
    NotFirstParent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetainedFastForward {
    relation: FastForwardRelation,
    visited: usize,
}

impl RetainedFastForward {
    pub const fn relation(self) -> FastForwardRelation {
        self.relation
    }

    /// First parents the walk followed.
    pub const fn visited(self) -> usize {
        self.visited
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompositeMergeBaseDenial {
    /// A commit the answer depends on is no longer retained.
    HistoryUnavailable,
    WalkBudgetExhausted,
    /// The commits have no common ancestor.
    EmptyIntersection,
    Catalog(CompositeHistoryCatalogDenial),
}

impl From<CompositeHistoryCatalogDenial> for CompositeMergeBaseDenial {
    fn from(cause: CompositeHistoryCatalogDenial) -> Self {
        Self::Catalog(cause)
    }
}

impl From<WalkDenial> for CompositeMergeBaseDenial {
    fn from(cause: WalkDenial) -> Self {
        match cause {
            WalkDenial::HistoryUnavailable { .. } => Self::HistoryUnavailable,
            WalkDenial::WalkBudgetExhausted => Self::WalkBudgetExhausted,
            WalkDenial::EmptyIntersection => Self::EmptyIntersection,
        }
    }
}

crate::denial_report::world_denial_report!(CompositeMergeBaseDenial, "merge_base", {
    Self::HistoryUnavailable => (
        "history_unavailable",
        "A commit this ancestry depends on is no longer retained.",
        (NotFound, Final)
    ),
    Self::WalkBudgetExhausted => (
        "walk_budget_exhausted",
        "The ancestry walk reached its limit.",
        (Exhausted, CorrectInput)
    ),
    Self::EmptyIntersection => (
        "empty_intersection",
        "The two commits have no common ancestor.",
        (InvalidInput, CorrectInput)
    ),
    Self::Catalog(cause) => ("catalog", "The history catalog refused the ancestry walk.", (from cause)),
});

/// The catalog's answer to a walk. Generations were fixed when each commit was
/// recorded, always above both parents', so the walk's order is the history's.
/// Retirement hands the root to a retired base's only child, so every retained
/// commit descends from the root and no walk needs what lay behind it.
pub(super) struct CatalogView<'state>(pub(super) &'state CompositeHistoryCatalogState);

impl RetainedHistory for CatalogView<'_> {
    fn read(&self, commit: u64) -> Option<RetainedCommit> {
        let entry = self.0.entries.get(self.0.by_ordinal.get(&commit)?)?.get()?;
        let commit = entry.commit();
        let is_root = self.0.root.as_ref() == Some(commit.identity());
        Some(RetainedCommit {
            generation: commit.generation(),
            mainline: effective_parent(self.0, commit)
                .filter(|_| !is_root)
                .map(|(parent, _)| parent.ordinal()),
            source: commit
                .parent()
                .merged_source()
                .map(CompositeCommitIdentity::ordinal),
        })
    }
}

impl CompositeHistoryCatalog {
    pub(crate) fn maximal_common_ancestors(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        target: &CompositeCommitIdentity,
        source: &CompositeCommitIdentity,
    ) -> Result<RetainedMergeBases, CompositeMergeBaseDenial> {
        let state = self.admit_walk(execution, target, source)?;
        let bases = match super::mainline::merge_base(&state, target.ordinal(), source.ordinal()) {
            Some((base, visited)) => {
                super::graph_walk::charge(execution, visited)?;
                dag::MergeBases {
                    commits: vec![base],
                    visited,
                }
            }
            None => {
                let (older, newer) = if target.ordinal() < source.ordinal() {
                    (target.ordinal(), source.ordinal())
                } else {
                    (source.ordinal(), target.ordinal())
                };
                match super::merge_reach::contains(execution, &state, older, newer, usize::MAX)? {
                    Some((true, visited)) => dag::MergeBases {
                        commits: vec![older],
                        visited,
                    },
                    _ => super::graph_walk::read(execution, &state, |view| {
                        dag::maximal_common_ancestors(
                            view,
                            target.ordinal(),
                            source.ordinal(),
                            usize::MAX,
                        )
                    })?,
                }
            }
        };
        let mut commits = Vec::with_capacity(bases.commits.len());
        let mut protections = Vec::with_capacity(bases.commits.len());
        for ordinal in &bases.commits {
            let entry = state
                .by_ordinal
                .get(ordinal)
                .filter(|base| is_retained(&state, base))
                .and_then(|base| state.entries.get(base)?.get())
                .ok_or(CompositeMergeBaseDenial::HistoryUnavailable)?;
            protections.push(protect_installed(&state, entry.identity())?);
            commits.push(entry.shared_commit());
        }
        Ok(RetainedMergeBases {
            commits,
            visited: bases.visited,
            _protections: protections,
            _catalog: self.clone(),
        })
    }

    pub(crate) fn first_parent_fast_forward(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        target: &CompositeCommitIdentity,
        source: &CompositeCommitIdentity,
        budget: Option<NonZeroUsize>,
    ) -> Result<RetainedFastForward, CompositeMergeBaseDenial> {
        let state = self.admit_walk(execution, target, source)?;
        if let Some((on_line, visited)) =
            super::mainline::position(&state, target.ordinal(), source.ordinal())
        {
            if budget.is_some_and(|budget| visited > budget.get()) {
                return Err(CompositeMergeBaseDenial::WalkBudgetExhausted);
            }
            super::graph_walk::charge(execution, visited)?;
            let relation = if target == source {
                FastForwardRelation::AlreadyCurrent
            } else if on_line {
                FastForwardRelation::FastForward
            } else {
                FastForwardRelation::NotFirstParent
            };
            return Ok(RetainedFastForward { relation, visited });
        }
        let checked = super::graph_walk::read(execution, &state, |view| {
            dag::FirstParentFastForward::check(
                view,
                target.ordinal(),
                source.ordinal(),
                budget.map_or(usize::MAX, NonZeroUsize::get),
            )
        })?;
        Ok(RetainedFastForward {
            relation: match checked.relation {
                FirstParentRelation::Same => FastForwardRelation::AlreadyCurrent,
                FirstParentRelation::FastForward => FastForwardRelation::FastForward,
                FirstParentRelation::NotFirstParent => FastForwardRelation::NotFirstParent,
            },
            visited: checked.visited,
        })
    }

    pub(super) fn admit_walk(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        target: &CompositeCommitIdentity,
        source: &CompositeCommitIdentity,
    ) -> Result<std::sync::MutexGuard<'_, CompositeHistoryCatalogState>, CompositeMergeBaseDenial>
    {
        HistoryTraversalControl::Request {
            execution: *execution,
            maximum: None,
        }
        .check_live()?;
        let state = lock_state(&self.state);
        for commit in [target, source] {
            validate_owner(&state, commit.owner_identity())?;
            if !is_retained(&state, commit) {
                return Err(CompositeMergeBaseDenial::HistoryUnavailable);
            }
        }
        Ok(state)
    }
}
