//! Process-local custody of a retained operation with no durable original.
use super::{QueryObligationHistory, QueryObligationState};
use std::sync::{Arc, Mutex};
use worth_runtime_world::facade::ProductBranchIncarnation;

/// Keeps the operation's branch fenced until its owning operation settles.
pub struct QueryLocalOperationHold {
    state: Arc<Mutex<QueryObligationState>>,
    branch: u64,
}

impl QueryObligationHistory {
    pub fn retain_local_operation(
        &self,
        branch: ProductBranchIncarnation,
    ) -> Option<QueryLocalOperationHold> {
        if branch.owner_identity().durable().is_some() {
            return None;
        }
        let _publication = self.lock_publication().ok()?;
        let branch = branch.ordinal();
        let mut state = self.state();
        if state.retired_branches.contains(&branch) {
            return None;
        }
        let count = state.local_operations.entry(branch).or_default();
        *count = count.checked_add(1)?;
        Some(QueryLocalOperationHold {
            state: self.state.clone(),
            branch,
        })
    }
}

impl Drop for QueryLocalOperationHold {
    fn drop(&mut self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let count = state
            .local_operations
            .get_mut(&self.branch)
            .expect("the retained operation owns a branch hold");
        *count -= 1;
        if *count == 0 {
            state.local_operations.remove(&self.branch);
        }
    }
}
