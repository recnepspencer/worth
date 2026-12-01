use crate::branch::ProductBranchObservation;
use crate::history::{
    CompositeMergeBaseDenial, CompositeRuntimeWorldCommit, DirectedPatchDenial,
    PatchStandingReport, RetainedCommitRange, RetainedDirectedPatch, RetainedFastForward,
    RetainedMergeBases,
};
use std::num::NonZeroUsize;
use worth_execution::ExecutionRequest;

/// Shared internal seam for questions about retained commit history. None of
/// them changes it.
pub(crate) trait RuntimeWorldAncestryService {
    fn merge_bases(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
        budget: NonZeroUsize,
    ) -> Result<RetainedMergeBases, CompositeMergeBaseDenial>;
    fn exclusive_range(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        below: &CompositeRuntimeWorldCommit,
        budget: NonZeroUsize,
    ) -> Result<RetainedCommitRange, CompositeMergeBaseDenial>;
    fn directed_patch(
        &self,
        request: &ExecutionRequest<'_, '_>,
        commit: &ProductBranchObservation,
        named: Option<u8>,
        budget: NonZeroUsize,
    ) -> Result<RetainedDirectedPatch, DirectedPatchDenial>;
    fn patch_standing(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        edge: (&ProductBranchObservation, &CompositeRuntimeWorldCommit),
        budget: NonZeroUsize,
    ) -> Result<PatchStandingReport, CompositeMergeBaseDenial>;
    fn fast_forward_relation(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
        budget: Option<NonZeroUsize>,
    ) -> Result<RetainedFastForward, CompositeMergeBaseDenial>;
}
