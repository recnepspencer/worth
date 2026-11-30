//! Ancestry between two observed heads.
use super::*;
use crate::history::{CompositeMergeBaseDenial, RetainedFastForward, RetainedMergeBases};
use std::num::NonZeroUsize;
use worth_execution::ExecutionRequest;

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(super) fn merge_bases(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
        budget: NonZeroUsize,
    ) -> Result<RetainedMergeBases, CompositeMergeBaseDenial> {
        self.state.history.maximal_common_ancestors(
            request,
            target.selected_commit(),
            source.selected_commit(),
            budget,
        )
    }

    pub(super) fn fast_forward_relation(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
        budget: Option<NonZeroUsize>,
    ) -> Result<RetainedFastForward, CompositeMergeBaseDenial> {
        self.state.history.first_parent_fast_forward(
            request,
            target.selected_commit(),
            source.selected_commit(),
            budget,
        )
    }
}
