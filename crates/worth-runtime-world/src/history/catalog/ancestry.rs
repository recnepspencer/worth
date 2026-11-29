//! One ancestry walker with explicit exact or retained parent evidence.
use std::num::NonZeroUsize;
use std::sync::Arc;

use crate::history::retention::CompositeHistoryProtectionObligation;
use crate::identity::CompositeCommitIdentity;

use super::support::{effective_parent, lock_state, validate_owner};
use super::traversal::{protect_installed, HistoryTraversalControl};
use super::{CompositeHistoryCatalog, CompositeHistoryCatalogDenial, CompositeRuntimeWorldCommit};

/// Historical occurrence protection; it grants no mutation authority.
#[derive(Debug)]
pub struct RetainedCompositeAncestor {
    source: Arc<CompositeRuntimeWorldCommit>,
    target: CompositeCommitIdentity,
    parent_links_followed: usize,
    _protection: CompositeHistoryProtectionObligation,
    _catalog: CompositeHistoryCatalog,
}

impl RetainedCompositeAncestor {
    pub fn source(&self) -> &CompositeRuntimeWorldCommit {
        &self.source
    }

    pub fn target(&self) -> &CompositeCommitIdentity {
        &self.target
    }

    /// Parent edges traversed under the selected exact or retained path.
    /// In retained selection a retirement splice is one edge; its intermediate
    /// contents are not selected or disclosed.
    /// The source and target admission lookups are separate from this count.
    pub const fn parent_links_followed(&self) -> usize {
        self.parent_links_followed
    }
}

/// Why a retained source could not be established on the target's ancestry.
/// `NotAncestor` establishes a different lineage; `SelectionLimitReached`
/// means the requested work ended before that question was resolved.
/// Unavailable endpoints or unproven parent gaps refuse. Owner-recorded
/// retirement splices prove ancestry without granting retired contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompositeAncestorSelectionDenial {
    SourceUnavailable,
    TargetUnavailable,
    NotAncestor,
    SelectionLimitReached,
    RetiredHistoryGap,
    Allocation(worth_execution::ExecutionAllocationDenial),
    Request(worth_execution::WorkCeilingDenial),
    Catalog(CompositeHistoryCatalogDenial),
}

impl From<CompositeHistoryCatalogDenial> for CompositeAncestorSelectionDenial {
    fn from(denial: CompositeHistoryCatalogDenial) -> Self {
        Self::Catalog(denial)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum AncestorSelectionPath {
    Exact,
    Retained,
}

impl CompositeHistoryCatalog {
    /// O(visited ancestry positions) time, O(1) space. Exact selection follows
    /// raw parents and refuses retired gaps. Retained selection may use only
    /// owner-recorded splices, proving endpoint ancestry without missing contents.
    pub(crate) fn select_ancestor(
        &self,
        path: AncestorSelectionPath,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        target: &CompositeCommitIdentity,
        source: &CompositeCommitIdentity,
        maximum: Option<NonZeroUsize>,
    ) -> Result<RetainedCompositeAncestor, CompositeAncestorSelectionDenial> {
        let control = HistoryTraversalControl::Request {
            execution: *execution,
            maximum,
        };
        control.check_live()?;
        let state = lock_state(&self.state);
        validate_owner(&state, target.owner_identity())?;
        validate_owner(&state, source.owner_identity())?;
        if state.retiring.contains(source) {
            return Err(CompositeAncestorSelectionDenial::SourceUnavailable);
        }
        let source_entry = state
            .entries
            .get(source)
            .and_then(|slot| slot.get())
            .ok_or(CompositeAncestorSelectionDenial::SourceUnavailable)?;
        if state.retiring.contains(target)
            || state
                .entries
                .get(target)
                .and_then(|slot| slot.get())
                .is_none()
        {
            return Err(CompositeAncestorSelectionDenial::TargetUnavailable);
        }
        let mut current = target.clone();
        let mut visited = 0usize;
        loop {
            control.check_live()?;
            if maximum.is_some_and(|limit| visited >= limit.get()) {
                return Err(CompositeAncestorSelectionDenial::SelectionLimitReached);
            }
            if state.retiring.contains(&current) {
                return Err(CompositeAncestorSelectionDenial::RetiredHistoryGap);
            }
            let entry = state
                .entries
                .get(&current)
                .and_then(|slot| slot.get())
                .ok_or(CompositeAncestorSelectionDenial::RetiredHistoryGap)?;
            if &current == source {
                return Ok(RetainedCompositeAncestor {
                    source: source_entry.shared_commit(),
                    target: target.clone(),
                    parent_links_followed: visited,
                    _protection: protect_installed(&state, source)?,
                    _catalog: self.clone(),
                });
            }
            visited = visited
                .checked_add(1)
                .ok_or(CompositeHistoryCatalogDenial::ArithmeticOverflow)?;
            let parent = match path {
                AncestorSelectionPath::Exact => match entry.commit().parent() {
                    crate::history::CompositeCommitParent::Ordinary(parent) => {
                        Some(parent.commit().clone())
                    }
                    crate::history::CompositeCommitParent::Root => None,
                },
                AncestorSelectionPath::Retained => {
                    effective_parent(&state, entry.commit()).map(|p| p.0)
                }
            };
            current = parent.ok_or(CompositeAncestorSelectionDenial::NotAncestor)?;
        }
    }
}

use worth_execution::report::Disposition::{CorrectInput, Final};

crate::denial_report::world_denial_report!(CompositeAncestorSelectionDenial, "history_ancestor_selection", {
    Self::SourceUnavailable => (
        "source_unavailable",
        "The source commit is unavailable in World history.",
        (NotFound, Final)
    ),
    Self::TargetUnavailable => (
        "target_unavailable",
        "The target commit is unavailable in World history.",
        (NotFound, Final)
    ),
    Self::NotAncestor => (
        "not_ancestor",
        "The selected target is not an ancestor of the source.",
        (InvalidInput, CorrectInput)
    ),
    Self::SelectionLimitReached => (
        "selection_limit_reached",
        "The World ancestor selection limit was reached.",
        (Exhausted, Final)
    ),
    Self::RetiredHistoryGap => (
        "retired_history_gap",
        "A retired commit interrupts the selected World ancestry.",
        (NotFound, Final)
    ),
    Self::Allocation(cause) => (
        "allocation",
        "World ancestry backing could not be allocated.",
        (with crate::denial_report::allocation_posture(cause)); cause
    ),
    Self::Request(cause) => (
        "request",
        "The execution request stopped World ancestor selection.",
        (from cause)
    ),
    Self::Catalog(cause) => (
        "catalog",
        "The history catalog refused World ancestor selection.",
        (from cause)
    ),
});
