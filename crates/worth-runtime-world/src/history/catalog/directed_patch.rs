//! One commit's change against one of its parents, and how a head stands to it.
use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::sync::Arc;

use worth_execution::report::Disposition::CorrectInput;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::HomeIncarnationDomain;

use super::commit_range::RetainedCommitRange;
use super::event_origins::{EventOrigins, OriginStanding};
use super::support::{effective_parent, is_retained};
use super::traversal::protect_installed;
use super::{
    CompositeHistoryCatalog, CompositeHistoryCatalogState, CompositeHistoryProtectionObligation,
    CompositeMergeBaseDenial, CompositeRuntimeWorldCommit,
};
use crate::history::{DirectedPatch, PatchDirection};
use crate::identity::CompositeCommitIdentity;
use worth_runtime_world_history_dag::facade::{
    select_parent, CommitParentEdge, ParentSelectionDenial,
};

/// The change between a commit and one of its parents, retained while this
/// lives.
#[derive(Debug)]
pub struct RetainedDirectedPatch {
    edge: CommitParentEdge,
    commit: Arc<CompositeRuntimeWorldCommit>,
    parent: Arc<CompositeRuntimeWorldCommit>,
    range: RetainedCommitRange,
    _protection: CompositeHistoryProtectionObligation,
}

impl RetainedDirectedPatch {
    pub const fn edge(&self) -> CommitParentEdge {
        self.edge
    }

    /// The commit that made the change.
    pub fn commit(&self) -> &CompositeRuntimeWorldCommit {
        &self.commit
    }

    /// The commit the change starts from.
    pub fn parent(&self) -> &CompositeRuntimeWorldCommit {
        &self.parent
    }

    /// Everything between the two. For a commit with one parent that is the
    /// commit alone.
    pub const fn range(&self) -> &RetainedCommitRange {
        &self.range
    }
}

/// How a head stands to a patch's events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchStanding {
    /// The patch has no events, so there is nothing of it to hold or undo.
    Empty,
    /// The head lacks some of them, and has undone none it holds.
    Absent,
    /// The head holds all of them, and has undone none.
    Active,
    /// The head holds all of them and has undone them.
    Compensated,
    /// The head has undone some of them, so the patch is neither there nor not.
    Mixed,
}

/// How a head stands to a patch, event by event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchStandingReport {
    standing: PatchStanding,
    held: BTreeSet<CompositeCommitIdentity>,
}

impl PatchStandingReport {
    pub const fn standing(&self) -> PatchStanding {
        self.standing
    }

    /// The commits whose events the patch has and the head already holds.
    pub const fn held(&self) -> &BTreeSet<CompositeCommitIdentity> {
        &self.held
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirectedPatchDenial {
    /// The commit has no parent to take a change against.
    RootCommit,
    /// The commit has two parents and the caller named neither.
    ParentNotNamed,
    /// The commit has no parent of this index.
    NoSuchParent {
        index: u8,
    },
    Ancestry(CompositeMergeBaseDenial),
}

impl From<CompositeMergeBaseDenial> for DirectedPatchDenial {
    fn from(cause: CompositeMergeBaseDenial) -> Self {
        Self::Ancestry(cause)
    }
}

impl From<ParentSelectionDenial> for DirectedPatchDenial {
    fn from(cause: ParentSelectionDenial) -> Self {
        match cause {
            ParentSelectionDenial::RootCommit => Self::RootCommit,
            ParentSelectionDenial::ParentNotNamed => Self::ParentNotNamed,
            ParentSelectionDenial::NoSuchParent { index } => Self::NoSuchParent { index },
        }
    }
}

crate::denial_report::world_denial_report!(DirectedPatchDenial, "directed_patch", {
    Self::RootCommit => (
        "root_commit",
        "The commit has no parent, so it changed nothing.",
        (InvalidInput, CorrectInput)
    ),
    Self::ParentNotNamed => (
        "parent_not_named",
        "The commit is a merge, so its change needs one of its two parents named.",
        (InvalidInput, CorrectInput)
    ),
    Self::NoSuchParent { .. } => (
        "no_such_parent",
        "The commit has no parent of this index.",
        (InvalidInput, CorrectInput)
    ),
    Self::Ancestry(cause) => ("ancestry", "The patch's history could not be read.", (from cause)),
});

impl CompositeHistoryCatalog {
    /// The change of `commit` against the parent `named` selects.
    pub(crate) fn directed_patch(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        home: HomeIncarnationDomain,
        commit: &CompositeCommitIdentity,
        named: Option<u8>,
        budget: NonZeroUsize,
    ) -> Result<RetainedDirectedPatch, DirectedPatchDenial> {
        let state = self.admit_walk(execution, commit, commit)?;
        let edge = {
            let parents = installed(&state, commit)?.parent();
            let count = [parents.mainline(), parents.merged_source()];
            select_parent(count.into_iter().flatten().count(), named)?
        };
        let parent = recorded_edge(&state, commit, edge)
            .ok_or(CompositeMergeBaseDenial::HistoryUnavailable)?;
        let range = RetainedCommitRange::retain(
            self,
            (&state, execution),
            home,
            (commit.ordinal(), parent.ordinal()),
            budget,
        )?;
        Ok(RetainedDirectedPatch {
            edge,
            commit: shared(&state, commit)?,
            parent: shared(&state, &parent)?,
            range,
            _protection: protect_installed(&state, &parent)
                .map_err(CompositeMergeBaseDenial::Catalog)?,
        })
    }

    /// How `target` stands to the events of `commit` against `parent`.
    pub(crate) fn patch_standing(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        target: &CompositeCommitIdentity,
        (commit, parent): (&CompositeCommitIdentity, &CompositeCommitIdentity),
        budget: NonZeroUsize,
    ) -> Result<PatchStandingReport, CompositeMergeBaseDenial> {
        let state = self.admit_walk(execution, target, commit)?;
        let events = EventOrigins::new(&state, *execution, budget);
        let head = target.ordinal();
        let edge = DirectedPatch {
            commit: *commit,
            parent: *parent,
            edge: CommitParentEdge::Mainline,
            direction: PatchDirection::Forward,
        };
        let origins = events.of_patch(&edge)?;
        let (mut held, mut undone, mut partly) = (BTreeSet::new(), 0_usize, false);
        for origin in &origins.rows {
            if events.holds(head, *origin)? {
                let identity = state.by_ordinal.get(origin);
                held.insert(*identity.ok_or(CompositeMergeBaseDenial::HistoryUnavailable)?);
                match events.standing(head, *origin)? {
                    OriginStanding::Active => {}
                    OriginStanding::Compensated => undone += 1,
                    OriginStanding::Mixed => partly = true,
                }
            }
        }
        let whole = held.len() == origins.rows.len();
        let standing = match undone {
            _ if origins.rows.is_empty() => PatchStanding::Empty,
            _ if partly => PatchStanding::Mixed,
            0 if whole => PatchStanding::Active,
            0 => PatchStanding::Absent,
            undone if undone == origins.rows.len() => PatchStanding::Compensated,
            _ => PatchStanding::Mixed,
        };
        Ok(PatchStandingReport { standing, held })
    }
}

/// The parent a commit recorded on this edge, while both are retained and no
/// commit between them was folded into either.
pub(super) fn recorded_edge(
    state: &CompositeHistoryCatalogState,
    commit: &CompositeCommitIdentity,
    edge: CommitParentEdge,
) -> Option<CompositeCommitIdentity> {
    let entry = state.entries.get(commit)?.get()?;
    let commit = entry.commit();
    let recorded = match edge {
        CommitParentEdge::Mainline => *commit.parent().mainline()?,
        CommitParentEdge::MergedSource => *commit.parent().merged_source()?,
    };
    let exact = match edge {
        CommitParentEdge::Mainline => effective_parent(state, commit)?.0 == recorded,
        CommitParentEdge::MergedSource => true,
    };
    let kept = is_retained(state, commit.identity()) && is_retained(state, &recorded);
    (exact && kept).then_some(recorded)
}

fn installed<'state>(
    state: &'state CompositeHistoryCatalogState,
    commit: &CompositeCommitIdentity,
) -> Result<&'state CompositeRuntimeWorldCommit, CompositeMergeBaseDenial> {
    let entry = state.entries.get(commit).and_then(|slot| slot.get());
    entry
        .map(|entry| entry.commit())
        .ok_or(CompositeMergeBaseDenial::HistoryUnavailable)
}

fn shared(
    state: &CompositeHistoryCatalogState,
    commit: &CompositeCommitIdentity,
) -> Result<Arc<CompositeRuntimeWorldCommit>, CompositeMergeBaseDenial> {
    let entry = state.entries.get(commit).and_then(|slot| slot.get());
    entry
        .map(|entry| entry.shared_commit())
        .ok_or(CompositeMergeBaseDenial::HistoryUnavailable)
}
