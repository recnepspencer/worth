//! Operator branch-management extensions on [`SessionBranches`].

use worth_authz::Rights;
use worth_home::Receipt;
use worth_id::{BranchId, CommitId, EntityId};
use worth_query_decl::WorthProgram;
use worth_query_host::{ApprovalReadiness, ConflictReview, Error, SessionBranches};
use worth_query_runtime::{RuntimeBranchesOps, TagChange};
use worth_relational::{BranchHead, ExpectedSharingToken};

/// Operator branch-management extensions on [`SessionBranches`].
// v2-guard: law-trait
pub trait OpsSessionBranchesExt<P> {
    fn tag(&self, branch: BranchId, slot: u32) -> Result<Option<CommitId>, Error>;
    fn change_tag(&self, branch: BranchId, slot: u32, change: TagChange) -> Result<(), Error>
    where
        P: WorthProgram;
    fn is_speculative(&self, branch: BranchId) -> Result<bool, Error>;
    fn create_withholding(&self, name: &str, withheld: Rights) -> Result<BranchId, Error>
    where
        P: WorthProgram;
    fn delete_expected(
        &self,
        branch: BranchId,
        head: &BranchHead,
        sharing: &ExpectedSharingToken,
    ) -> Result<(), Error>
    where
        P: WorthProgram;
    fn save_merge_review_choices(
        &self,
        review: &ConflictReview<P>,
    ) -> Result<ConflictReview<P>, Error>
    where
        P: WorthProgram;
    fn resume_merge_review(&self, source: BranchId) -> Result<Option<ConflictReview<P>>, Error>
    where
        P: WorthProgram;
    fn discard_merge_review(&self, source: BranchId) -> Result<(), Error>
    where
        P: WorthProgram;
    fn readiness_for(
        &self,
        review: &ConflictReview<P>,
        lander: EntityId,
    ) -> Result<ApprovalReadiness, Error>
    where
        P: WorthProgram;
    fn reapply_undone_merge(&self, commit: CommitId) -> Result<Receipt, Error>
    where
        P: WorthProgram;
}

impl<P: worth_query_decl::lowering::ProgramScope> OpsSessionBranchesExt<P>
    for SessionBranches<'_, P>
{
    fn tag(&self, branch: BranchId, slot: u32) -> Result<Option<CommitId>, Error> {
        self.runtime_tag(branch, slot)
    }

    fn change_tag(&self, branch: BranchId, slot: u32, change: TagChange) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.runtime_change_tag(branch, slot, change)
    }

    fn is_speculative(&self, branch: BranchId) -> Result<bool, Error> {
        self.runtime_is_speculative(branch)
    }

    fn create_withholding(&self, name: &str, withheld: Rights) -> Result<BranchId, Error>
    where
        P: WorthProgram,
    {
        self.runtime_create_withholding(name, withheld)
    }

    fn delete_expected(
        &self,
        branch: BranchId,
        head: &BranchHead,
        sharing: &ExpectedSharingToken,
    ) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.runtime_delete_expected(branch, head, sharing)
    }

    fn save_merge_review_choices(
        &self,
        review: &ConflictReview<P>,
    ) -> Result<ConflictReview<P>, Error>
    where
        P: WorthProgram,
    {
        self.runtime_save_merge_review_choices(review)
    }

    fn resume_merge_review(&self, source: BranchId) -> Result<Option<ConflictReview<P>>, Error>
    where
        P: WorthProgram,
    {
        self.runtime_resume_merge_review(source)
    }

    fn discard_merge_review(&self, source: BranchId) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.runtime_discard_merge_review(source)
    }

    fn readiness_for(
        &self,
        review: &ConflictReview<P>,
        lander: EntityId,
    ) -> Result<ApprovalReadiness, Error>
    where
        P: WorthProgram,
    {
        self.runtime_readiness_for(review, lander)
    }

    fn reapply_undone_merge(&self, commit: CommitId) -> Result<Receipt, Error>
    where
        P: WorthProgram,
    {
        self.runtime_reapply_undone_merge(commit)
    }
}
