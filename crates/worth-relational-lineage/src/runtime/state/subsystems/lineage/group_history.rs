//! A branch's exact group state at a past commit, for history selection.
//!
//! When the maintained state has applied nothing after `commit`, it is borrowed
//! in O(1) (`GroupStateAt::Head`). Otherwise it is forked with the later commits
//! hidden, behind any number of checkpoints; published group lineage is never
//! replayed to read a past state.

use crate::contracts::history::data::coordinates::{BranchId, CommitId};
use crate::lineage::groups::{BranchGroupState, GroupStateAt, GroupStateDenial};

use super::LineageState;

impl LineageState {
    /// `branch`'s group state as of `commit`: the maintained state when it has
    /// applied nothing after `commit`, else a fork hiding the later commits.
    pub(crate) fn group_state_at(
        &self,
        branch: &BranchId,
        commit: CommitId,
    ) -> Result<GroupStateAt<'_>, GroupStateDenial> {
        let Some(state) = self.branch_group_state(branch).map_err(Clone::clone)? else {
            return Ok(GroupStateAt::Past(BranchGroupState::default()));
        };
        if state.latest_commit().is_none_or(|at| at <= commit) {
            return Ok(GroupStateAt::Head(state));
        }
        let past = state.fork_at(commit, state.base().cloned());
        Ok(GroupStateAt::Past(past))
    }
}
