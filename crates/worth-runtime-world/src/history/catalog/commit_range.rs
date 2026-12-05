//! The retained commits one head has and another commit does not.
use std::num::NonZeroUsize;
use std::sync::Arc;

use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};

use super::event_origins::EventOrigins;
use super::graph_walk;
use super::support::{effective_parent, is_retained};
use super::traversal::protect_installed;
use super::{
    CompositeHistoryCatalog, CompositeHistoryCatalogState, CompositeHistoryProtectionObligation,
    CompositeMergeBaseDenial, CompositeRuntimeWorldCommit,
};
use crate::history::{DirectedPatchId, EventId};
use crate::identity::CompositeCommitIdentity;
use worth_foundational::facade::HomeIncarnationDomain;
use worth_runtime_world_history_dag::facade::exclusive_commits;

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

    /// Whether this commit carries another branch's changes as a merge.
    pub fn is_merge(&self) -> bool {
        self.commit.parent().merged_source().is_some()
    }

    /// The patch this commit picked or reverted, if it did.
    pub fn patch(&self) -> Option<DirectedPatchId> {
        self.commit.patch().map(|patch| patch.identified(self.home))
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
    origins: Vec<RetainedRangeCommit>,
    visited: usize,
    _protections: Vec<CompositeHistoryProtectionObligation>,
    _catalog: CompositeHistoryCatalog,
    _backing: Option<ExecutionMemoryReservation>,
}

impl RetainedCommitRange {
    pub fn commits(&self) -> &[RetainedRangeCommit] {
        &self.commits
    }

    /// The commits whose events `head` has and `below` does not. A merge and a
    /// pick carry the events of others, so a picked commit is among these
    /// wherever it lies, and once however often it was picked.
    pub fn origins(&self) -> &[RetainedRangeCommit] {
        &self.origins
    }

    /// Commits the walk read.
    pub const fn visited(&self) -> usize {
        self.visited
    }

    /// Protect the commits of a range, and of its events' origins.
    pub(super) fn retain(
        catalog: &CompositeHistoryCatalog,
        (state, execution): (&CompositeHistoryCatalogState, &ExecutionRequest<'_, '_>),
        home: HomeIncarnationDomain,
        (head, below): (u64, u64),
        budget: NonZeroUsize,
    ) -> Result<Self, CompositeMergeBaseDenial> {
        let (range, _walk_backing) = graph_walk::read_backed(execution, state, |view| {
            exclusive_commits(view, head, below, budget.get())
        })?;
        let origins =
            EventOrigins::new(state, *execution, budget).among(&range.commits, (head, below))?;
        let size_per_commit = std::mem::size_of::<RetainedRangeCommit>()
            + 2 * std::mem::size_of::<CompositeHistoryProtectionObligation>();
        let bytes = range
            .commits
            .len()
            .checked_add(origins.rows.len())
            .and_then(|rows| rows.checked_mul(2 * size_per_commit))
            .ok_or(super::CompositeHistoryCatalogDenial::ArithmeticOverflow)?
            as u64;
        let backing = execution
            .reserve_retained_memory(bytes)
            .map_err(super::CompositeHistoryCatalogDenial::InspectionRequest)?;
        let mut retaining = Retaining {
            state,
            home,
            protections: Vec::with_capacity(2 * range.commits.len()),
        };
        let commits = retaining.continued(range.commits)?;
        Ok(Self {
            commits,
            origins: retaining.continued(origins.rows.iter().copied())?,
            visited: range.visited,
            _protections: retaining.protections,
            _catalog: catalog.clone(),
            _backing: backing,
        })
    }
}

/// Commits being protected one by one, under the catalog's lock.
struct Retaining<'state> {
    state: &'state CompositeHistoryCatalogState,
    home: HomeIncarnationDomain,
    protections: Vec<CompositeHistoryProtectionObligation>,
}

impl Retaining<'_> {
    fn continued(
        &mut self,
        ordinals: impl IntoIterator<Item = u64>,
    ) -> Result<Vec<RetainedRangeCommit>, CompositeMergeBaseDenial> {
        let mut commits = Vec::new();
        for ordinal in ordinals {
            let identity = self
                .state
                .by_ordinal
                .get(&ordinal)
                .ok_or(CompositeMergeBaseDenial::HistoryUnavailable)?;
            let commit = self.commit(identity)?;
            // A root has no mainline. `below` descends from it or shares
            // nothing with it, and either way no range can account for it.
            let (mainline, _) = effective_parent(self.state, &commit)
                .ok_or(CompositeMergeBaseDenial::HistoryUnavailable)?;
            commits.push(RetainedRangeCommit {
                mainline: self.commit(&mainline)?,
                commit,
                home: self.home,
            });
        }
        Ok(commits)
    }

    fn commit(
        &mut self,
        identity: &CompositeCommitIdentity,
    ) -> Result<Arc<CompositeRuntimeWorldCommit>, CompositeMergeBaseDenial> {
        let entry = self
            .state
            .entries
            .get(identity)
            .filter(|_| is_retained(self.state, identity))
            .and_then(|slot| slot.get())
            .ok_or(CompositeMergeBaseDenial::HistoryUnavailable)?;
        self.protections
            .push(protect_installed(self.state, identity)?);
        Ok(entry.shared_commit())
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
        RetainedCommitRange::retain(
            self,
            (&state, execution),
            home,
            (head.ordinal(), below.ordinal()),
            budget,
        )
    }
}
