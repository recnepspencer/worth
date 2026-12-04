//! Retained positions on authoritative parent edges, without retirement splicing.
use std::sync::Arc;

use crate::history::retention::CompositeHistoryProtectionObligation;
use crate::identity::CompositeCommitIdentity;

use super::support::{lock_state, validate_owner};
use super::traversal::{protect_installed, HistoryTraversalControl};
use super::{
    CompositeAncestorSelectionDenial as Denial, CompositeHistoryCatalog,
    CompositeRuntimeWorldCommit,
};

#[derive(Debug)]
pub(crate) struct RetainedExactHistoryPosition {
    commit: Arc<CompositeRuntimeWorldCommit>,
    _protection: CompositeHistoryProtectionObligation,
    catalog: CompositeHistoryCatalog,
    _memory: Option<worth_execution::ExecutionMemoryReservation>,
}

impl RetainedExactHistoryPosition {
    pub(crate) const fn owned_backing_bytes() -> usize {
        worth_foundational::allocation_layout::arc_bytes::<Self>().expect("sized Arc layout")
    }

    pub(crate) fn commit(&self) -> &CompositeRuntimeWorldCommit {
        &self.commit
    }
}

impl CompositeHistoryCatalog {
    pub(crate) fn retain_exact_history_position(
        &self,
        execution: worth_execution::ExecutionRequest<'_, '_>,
        selected: &CompositeCommitIdentity,
    ) -> Result<Arc<RetainedExactHistoryPosition>, Denial> {
        let memory = reserve_position(execution)?;
        let state = lock_state(&self.state);
        validate_owner(&state, selected.owner_identity())?;
        if state.retiring.contains(selected) {
            return Err(Denial::SourceUnavailable);
        }
        let entry = state
            .entries
            .get(selected)
            .and_then(|slot| slot.get())
            .ok_or(Denial::SourceUnavailable)?;
        Ok(Arc::new(RetainedExactHistoryPosition {
            commit: entry.shared_commit(),
            _protection: protect_installed(&state, selected)?,
            catalog: self.clone(),
            _memory: memory,
        }))
    }

    /// Current custody stays held while the next raw parent is found and
    /// protected under the same catalog lock. Missing history is never skipped.
    pub(crate) fn next_exact_history_position(
        &self,
        execution: worth_execution::ExecutionRequest<'_, '_>,
        current: &RetainedExactHistoryPosition,
    ) -> Result<Option<Arc<RetainedExactHistoryPosition>>, Denial> {
        HistoryTraversalControl::Request {
            execution,
            maximum: None,
        }
        .check_live()?;
        let state = lock_state(&self.state);
        validate_owner(&state, current.commit.identity().owner_identity())?;
        if !Arc::ptr_eq(&self.state, &current.catalog.state) {
            return Err(Denial::SourceUnavailable);
        }
        // Exact history follows the first parent; a merge names its second.
        let Some(parent) = current.commit.parent().mainline() else {
            return Ok(None);
        };
        if state.retiring.contains(parent) {
            return Err(Denial::RetiredHistoryGap);
        }
        let entry = state
            .entries
            .get(parent)
            .and_then(|slot| slot.get())
            .ok_or(Denial::RetiredHistoryGap)?;
        let memory = reserve_position(execution)?;
        Ok(Some(Arc::new(RetainedExactHistoryPosition {
            commit: entry.shared_commit(),
            _protection: protect_installed(&state, parent)?,
            catalog: self.clone(),
            _memory: memory,
        })))
    }

    /// Follows owner-recorded retirement splices across retired interior commits.
    /// Stops cleanly at the retained root when retired base commits were dropped.
    pub(crate) fn next_retained_history_position(
        &self,
        execution: worth_execution::ExecutionRequest<'_, '_>,
        current: &RetainedExactHistoryPosition,
    ) -> Result<Option<Arc<RetainedExactHistoryPosition>>, Denial> {
        HistoryTraversalControl::Request {
            execution,
            maximum: None,
        }
        .check_live()?;
        let state = lock_state(&self.state);
        validate_owner(&state, current.commit.identity().owner_identity())?;
        if !Arc::ptr_eq(&self.state, &current.catalog.state) {
            return Err(Denial::SourceUnavailable);
        }
        let Some((parent, _)) = super::support::effective_parent(&state, &current.commit) else {
            return Ok(None);
        };
        if state.retiring.contains(&parent) {
            return Err(Denial::RetiredHistoryGap);
        }
        let Some(entry) = state.entries.get(&parent).and_then(|slot| slot.get()) else {
            return if state.root.as_ref() == Some(current.commit.identity()) {
                Ok(None)
            } else {
                Err(Denial::RetiredHistoryGap)
            };
        };
        let memory = reserve_position(execution)?;
        Ok(Some(Arc::new(RetainedExactHistoryPosition {
            commit: entry.shared_commit(),
            _protection: protect_installed(&state, &parent)?,
            catalog: self.clone(),
            _memory: memory,
        })))
    }
}

fn reserve_position(
    execution: worth_execution::ExecutionRequest<'_, '_>,
) -> Result<Option<worth_execution::ExecutionMemoryReservation>, Denial> {
    HistoryTraversalControl::Request {
        execution,
        maximum: None,
    }
    .check_live()?;
    execution
        .reserve_retained_memory(RetainedExactHistoryPosition::owned_backing_bytes() as u64)
        .map_err(Denial::Request)
}
