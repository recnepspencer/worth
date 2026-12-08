//! The public door to branch protection, tags and commit ancestry.
use super::branch::RuntimeWorldBranchPort;
use crate::branch::{
    BranchProtection, BranchProtectionState, FrontierTag, InstalledProductBranchMetadata,
    ProductBranchObservation, RuntimeWorldReferenceDenial as Denial,
};
use crate::history::{
    CompositeMergeBaseDenial, CompositeRuntimeWorldCommit, DirectedPatchDenial,
    PatchStandingReport, RetainedCommitRange, RetainedDirectedPatch, RetainedFastForward,
    RetainedMergeBases,
};
use crate::identity::{CompositeCommitIdentity, ProductBranchIncarnation};
use crate::lifecycle::RuntimeWorldServiceDenial;
use crate::retention::frontier_pin::{HomeRootManifest, PinId};
use std::num::NonZeroUsize;
use worth_execution::ExecutionRequest;
use worth_proof::{
    AdmittedReferenceMove, InstalledReferenceMoveAuthority, ReferenceMoveKind, ReferenceMoveScope,
};

impl RuntimeWorldBranchPort {
    /// Install, once, the authorization owner whose decisions may move this
    /// World's protected references. Returns whether it was installed.
    pub fn install_reference_move_authority(
        &self,
        authority: InstalledReferenceMoveAuthority,
    ) -> bool {
        self.service()
            .is_ok_and(|owner| owner.install_reference_move_authority(authority))
    }

    /// Install, once, the cross-branch admission every later head move
    /// passes. The provider must already reflect every current head; install
    /// it before the Home serves head moves. Returns whether it was installed.
    pub fn install_head_move_provider(
        &self,
        provider: std::sync::Arc<dyn crate::head_move::RuntimeWorldHeadMoveProvider>,
    ) -> bool {
        self.service()
            .is_ok_and(|owner| owner.install_head_move_provider(provider))
    }

    #[doc(hidden)]
    pub fn install_blob_custody(
        &self,
        world: std::sync::Arc<crate::global_relational::GlobalRelationalWorld>,
    ) -> bool {
        self.service()
            .is_ok_and(|owner| owner.install_blob_custody(world))
    }

    /// The exact state a decision about moving `target` must be made for, with
    /// `authority` the reference its abilities are decided on.
    pub fn reference_move_scope(
        &self,
        target: &ProductBranchObservation,
        authority: &ProductBranchObservation,
        kind: ReferenceMoveKind,
    ) -> Result<ReferenceMoveScope, Denial> {
        self.service()
            .map_err(|_| Denial::OwnerUnavailable)?
            .reference_move_scope(target, authority, kind)
    }

    /// Bind a decision to the head it was made for. Publishing, adopting or
    /// retiring from the returned head presents the decision; World judges it
    /// against the reference's state at that instant.
    pub fn admit_reference_move(
        &self,
        target: ProductBranchObservation,
        admitted: &AdmittedReferenceMove,
    ) -> Result<ProductBranchObservation, Denial> {
        self.service()
            .map_err(|_| Denial::OwnerUnavailable)?
            .admit_reference_move(target, admitted)
    }

    pub fn branch_protection(
        &self,
        occurrence: ProductBranchIncarnation,
    ) -> Result<BranchProtectionState, Denial> {
        self.service()
            .map_err(|_| Denial::OwnerUnavailable)?
            .branch_protection(occurrence)
    }

    /// Replace the rules of a branch. `target` carries the admitted decision of
    /// a principal that may administer them; both are recorded, and every
    /// decision made under the earlier rules is void.
    pub fn set_branch_protection(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        rules: BranchProtection,
    ) -> Result<BranchProtectionState, Denial> {
        self.service()
            .map_err(|_| Denial::OwnerUnavailable)?
            .set_branch_protection(request, target, rules)
    }

    /// What a reference is tagged with, if it is a tag.
    pub fn frontier_tag(
        &self,
        occurrence: ProductBranchIncarnation,
    ) -> Result<Option<FrontierTag>, Denial> {
        self.service()
            .map_err(|_| Denial::OwnerUnavailable)?
            .frontier_tag(occurrence)
    }

    /// Make `sealed`, which forks `tagged` and has not moved since, an immutable
    /// tag of it for the frontier `pin` keeps.
    pub fn tag_reference(
        &self,
        request: &ExecutionRequest<'_, '_>,
        sealed: &ProductBranchObservation,
        tagged: &ProductBranchObservation,
        pin: PinId,
        manifest: &HomeRootManifest,
    ) -> Result<FrontierTag, Denial> {
        self.service()
            .map_err(|_| Denial::OwnerUnavailable)?
            .tag_reference(request, sealed, tagged, pin, manifest)
    }

    /// The installed branch of this name, without reading any other.
    pub fn installed_product_branch(
        &self,
        name: &str,
    ) -> Result<
        Option<InstalledProductBranchMetadata>,
        crate::lifecycle::RuntimeWorldOwnerUnavailable,
    > {
        Ok(self.service()?.installed_product_branch(name))
    }

    /// Observe the requested branch revision by its indexed mainline position.
    pub fn observe_mainline_revision(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        revision: u64,
    ) -> Result<ProductBranchObservation, RuntimeWorldServiceDenial<CompositeMergeBaseDenial>> {
        self.service()?
            .observe_mainline_revision(request, head, revision)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }

    /// The sparse merge and patch history after a branch's acknowledged revision.
    pub fn provenance_since(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        after_revision: u64,
    ) -> Result<
        worth_execution::ExecutionArray<crate::history::RetainedCommitProvenance>,
        RuntimeWorldServiceDenial<CompositeMergeBaseDenial>,
    > {
        self.service()?
            .provenance_since(request, head, after_revision)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }

    /// An ancestor of `head`, by whichever parents. It is observed on the head's
    /// branch, at the head's revision: a commit merged into a branch was never a
    /// revision of it.
    pub fn observe_ancestor(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        commit: &CompositeCommitIdentity,
    ) -> Result<ProductBranchObservation, RuntimeWorldServiceDenial<CompositeMergeBaseDenial>> {
        self.service()?
            .observe_ancestor(request, head, commit)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }

    /// A retained commit descending from `head`'s commit by first parents,
    /// observed on the head's branch at the head's revision: a redo target.
    pub fn observe_redo_step(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        commit: &CompositeCommitIdentity,
        budget: NonZeroUsize,
    ) -> Result<ProductBranchObservation, RuntimeWorldServiceDenial<CompositeMergeBaseDenial>> {
        self.service()?
            .observe_redo_step(request, head, commit, budget)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }

    /// This World's own commit with a recorded ordinal as a step target on
    /// `head`'s first-parent line, in either direction. Undo and redo records
    /// name commits by ordinal, which survives reopen.
    pub fn observe_recorded_step(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        ordinal: u64,
        budget: NonZeroUsize,
    ) -> Result<ProductBranchObservation, RuntimeWorldServiceDenial<CompositeMergeBaseDenial>> {
        self.service()?
            .observe_recorded_step(request, head, ordinal, budget)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }

    /// Locate a transported coordinate in the receiving World's own retained
    /// ancestry. The caller still verifies the retained component fingerprint.
    pub fn observe_archive_ancestor(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        origin: (worth_foundational::facade::HomeIncarnationDomain, u64),
    ) -> Result<ProductBranchObservation, RuntimeWorldServiceDenial<CompositeMergeBaseDenial>> {
        self.service()?
            .observe_archive_ancestor(request, head, origin)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }

    /// The commit this World itself retains at a transported coordinate, if it
    /// retains one. The caller verifies it is the transported one.
    pub fn archived_commit(
        &self,
        request: &ExecutionRequest<'_, '_>,
        origin: (worth_foundational::facade::HomeIncarnationDomain, u64),
    ) -> Result<Option<RetainedMergeBases>, RuntimeWorldServiceDenial<CompositeMergeBaseDenial>>
    {
        self.service()?
            .archived_commit(request, origin)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }

    /// Every maximal common ancestor of two heads. Reads only history newer
    /// than the oldest answer, and at most `budget` commits of it.
    pub fn merge_bases(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
    ) -> Result<RetainedMergeBases, RuntimeWorldServiceDenial<CompositeMergeBaseDenial>> {
        self.service()?
            .merge_bases(request, target, source)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }

    /// The retained common ancestors of two inputs to recursive base synthesis.
    pub fn merge_bases_of_retained(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &CompositeRuntimeWorldCommit,
        source: &CompositeRuntimeWorldCommit,
    ) -> Result<RetainedMergeBases, RuntimeWorldServiceDenial<CompositeMergeBaseDenial>> {
        self.service()?
            .merge_bases_of_retained(request, target, source)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }

    /// Every commit `head` has that `below` does not, with what each changed
    /// from. Reads only history newer than their merge bases.
    pub fn exclusive_range(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        below: &CompositeRuntimeWorldCommit,
        budget: NonZeroUsize,
    ) -> Result<RetainedCommitRange, RuntimeWorldServiceDenial<CompositeMergeBaseDenial>> {
        self.service()?
            .exclusive_range(request, head, below, budget)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }

    /// What `commit` changed of one of its parents: its only one, or the one
    /// `named` selects. The change is exactly the recorded edge's, so a commit
    /// another was folded into since has none.
    pub fn directed_patch(
        &self,
        request: &ExecutionRequest<'_, '_>,
        commit: &ProductBranchObservation,
        named: Option<u8>,
        budget: NonZeroUsize,
    ) -> Result<RetainedDirectedPatch, RuntimeWorldServiceDenial<DirectedPatchDenial>> {
        self.service()?
            .directed_patch(request, commit, named, budget)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }

    /// How `target` stands to the events of a commit against a parent of it.
    pub fn patch_standing(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        edge: (&ProductBranchObservation, &CompositeRuntimeWorldCommit),
        budget: NonZeroUsize,
    ) -> Result<PatchStandingReport, RuntimeWorldServiceDenial<CompositeMergeBaseDenial>> {
        self.service()?
            .patch_standing(request, target, edge, budget)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }

    /// Whether `target` may advance to `source` without a commit of its own.
    pub fn fast_forward_relation(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
        budget: Option<NonZeroUsize>,
    ) -> Result<RetainedFastForward, RuntimeWorldServiceDenial<CompositeMergeBaseDenial>> {
        self.service()?
            .fast_forward_relation(request, target, source, budget)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }
}
