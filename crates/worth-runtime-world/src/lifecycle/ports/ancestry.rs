use crate::branch::ProductBranchObservation;
use crate::history::{
    CompositeMergeBaseDenial, CompositeRuntimeWorldCommit, DirectedPatchDenial,
    PatchStandingReport, RetainedCommitRange, RetainedDirectedPatch, RetainedFastForward,
    RetainedMergeBases,
};
use crate::identity::CompositeCommitIdentity;
use std::num::NonZeroUsize;
use worth_execution::ExecutionRequest;

/// Shared internal seam for questions about retained commit history. None of
/// them changes it.
pub(crate) trait RuntimeWorldAncestryService {
    fn observe_mainline_revision(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        revision: u64,
    ) -> Result<ProductBranchObservation, CompositeMergeBaseDenial>;
    fn provenance_since(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        after_revision: u64,
    ) -> Result<
        worth_execution::ExecutionArray<crate::history::RetainedCommitProvenance>,
        CompositeMergeBaseDenial,
    >;
    fn observe_archive_ancestor(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        origin: (worth_foundational::facade::HomeIncarnationDomain, u64),
    ) -> Result<ProductBranchObservation, CompositeMergeBaseDenial>;
    fn archived_commit(
        &self,
        request: &ExecutionRequest<'_, '_>,
        origin: (worth_foundational::facade::HomeIncarnationDomain, u64),
    ) -> Result<Option<RetainedMergeBases>, CompositeMergeBaseDenial>;
    /// A retained commit descending from `head`'s commit by first parents,
    /// observed on the head's branch at the head's revision: a redo target.
    fn observe_redo_step(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        commit: &CompositeCommitIdentity,
        budget: NonZeroUsize,
    ) -> Result<ProductBranchObservation, CompositeMergeBaseDenial>;

    fn observe_ancestor(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        commit: &CompositeCommitIdentity,
    ) -> Result<ProductBranchObservation, CompositeMergeBaseDenial>;
    /// This World's own commit with a recorded ordinal, as a step target on
    /// `head`'s first-parent line: an ancestor (undo) or a retained
    /// descendant (redo). A durable undo record names commits by ordinal.
    fn observe_recorded_step(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        ordinal: u64,
        budget: NonZeroUsize,
    ) -> Result<ProductBranchObservation, CompositeMergeBaseDenial>;
    fn merge_bases(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
    ) -> Result<RetainedMergeBases, CompositeMergeBaseDenial>;
    fn merge_bases_of_retained(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &CompositeRuntimeWorldCommit,
        source: &CompositeRuntimeWorldCommit,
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
