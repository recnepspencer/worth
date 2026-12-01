//! Every branch operation, settled or refused, leaves a principal-attributed
//! audit record in its Home's branch custody.

use worth_execution::report::Reportable as _;
use worth_query_execution::facade::application_home_integration::{
    home_branch_observation, home_product_branch,
};
use worth_query_execution::facade::product::WorthQueryProductBranch;
use worth_store_application::{HomeBranchAudit, HomeCustodyPrincipal};

use super::decision::BranchOperation;
use super::{
    BranchDenial, BranchEntry, FrontierTagging, MergeOutcome, PatchOutcome, ProductRevision,
};
use crate::program::InstallableProgram;

/// A branch operation an audit record names.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum BranchAuditOperation {
    CreateBranch,
    DeleteBranch,
    Merge,
    CherryPick,
    RevertCommit,
    TagFrontier,
    ProposeMerge,
    ApproveMerge,
    PromoteFromFork,
    ResolveConflict,
    SealReview,
    SubmitProposal,
    CancelReview,
    CancelPromotion,
    FastForward,
    SetProtection,
}

impl BranchAuditOperation {
    pub const ALL: [Self; 16] = [
        Self::CreateBranch,
        Self::DeleteBranch,
        Self::Merge,
        Self::CherryPick,
        Self::RevertCommit,
        Self::TagFrontier,
        Self::ProposeMerge,
        Self::ApproveMerge,
        Self::PromoteFromFork,
        Self::ResolveConflict,
        Self::SealReview,
        Self::SubmitProposal,
        Self::CancelReview,
        Self::CancelPromotion,
        Self::FastForward,
        Self::SetProtection,
    ];

    /// The stable name an audit record stores.
    pub const fn code(self) -> &'static str {
        match self {
            Self::CreateBranch => "create_branch",
            Self::DeleteBranch => "delete_branch",
            Self::Merge => "merge",
            Self::CherryPick => "cherry_pick",
            Self::RevertCommit => "revert_commit",
            Self::TagFrontier => "tag_frontier",
            Self::ProposeMerge => "propose_merge",
            Self::ApproveMerge => "approve_merge",
            Self::PromoteFromFork => "promote_from_fork",
            Self::ResolveConflict => "resolve_conflict",
            Self::SealReview => "seal_review",
            Self::SubmitProposal => "submit_proposal",
            Self::CancelReview => "cancel_review",
            Self::CancelPromotion => "cancel_promotion",
            Self::FastForward => "fast_forward",
            Self::SetProtection => "set_protection",
        }
    }

    pub fn of_code(code: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|operation| operation.code() == code)
    }
}

/// The target revision an outcome reached, where it moved one.
pub(super) trait AuditedOutcome {
    fn audited_revision(&self) -> Option<ProductRevision>;
}

impl AuditedOutcome for () {
    fn audited_revision(&self) -> Option<ProductRevision> {
        None
    }
}

impl AuditedOutcome for ProductRevision {
    fn audited_revision(&self) -> Option<ProductRevision> {
        Some(*self)
    }
}

impl AuditedOutcome for BranchEntry {
    fn audited_revision(&self) -> Option<ProductRevision> {
        Some(self.revision())
    }
}

impl AuditedOutcome for FrontierTagging {
    fn audited_revision(&self) -> Option<ProductRevision> {
        Some(self.revision())
    }
}

impl AuditedOutcome for MergeOutcome {
    fn audited_revision(&self) -> Option<ProductRevision> {
        match self {
            Self::Merged { revision, .. } => Some(*revision),
            Self::AlreadyCurrent | Self::Conflicted(_) => None,
        }
    }
}

impl<Schema> AuditedOutcome for super::ProposeOutcome<Schema> {
    fn audited_revision(&self) -> Option<ProductRevision> {
        None
    }
}

impl AuditedOutcome for PatchOutcome {
    fn audited_revision(&self) -> Option<ProductRevision> {
        self.settled_revision()
    }
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    /// Run `body` and record what it did to `branch`: the revision it reached,
    /// or the code of its refusal.
    pub(super) fn audited<T: AuditedOutcome>(
        &self,
        operation: BranchAuditOperation,
        branch: BranchLabel<'_>,
        body: impl FnOnce() -> Result<T, BranchDenial>,
    ) -> Result<T, BranchDenial> {
        let outcome = body();
        let (revision, refusal) = match &outcome {
            Ok(settled) => (settled.audited_revision(), None),
            Err(denial) => (None, Some(denial.report_code().as_str().to_owned())),
        };
        let audit = HomeBranchAudit {
            principal: self.custody_principal(),
            operation: operation.code().to_owned(),
            branch: self.label(branch),
            revision: revision.map(ProductRevision::get),
            refusal,
        };
        // The operation's own fate stands whatever the audit write does: a
        // settled merge is not undone, nor a refusal turned into another, by a
        // custody record that could not be written.
        let _ = self.custody().record_audit(self.execution, audit);
        outcome
    }

    /// Record a settlement its own call did not learn, found by a later one,
    /// under the principal that began it.
    pub(super) fn audit_recovered(
        &self,
        operation: BranchAuditOperation,
        principal: HomeCustodyPrincipal,
        branch: u64,
        revision: ProductRevision,
    ) {
        let name = self.occurrence_of(branch).map(home_product_branch);
        let audit = HomeBranchAudit {
            principal,
            operation: operation.code().to_owned(),
            branch: name.map_or_else(
                |_| String::new(),
                |name| self.label(BranchLabel::Branch(name)),
            ),
            revision: Some(revision.get()),
            refusal: None,
        };
        // As in `audited`: the settlement stands whatever this write does.
        let _ = self.custody().record_audit(self.execution, audit);
    }

    fn label(&self, branch: BranchLabel<'_>) -> String {
        match branch {
            BranchLabel::Named(name) => name.to_owned(),
            BranchLabel::Reviewed(review) => (self.custody().review(review).ok())
                .and_then(|entry| self.occurrence_of(entry.opening.target_branch).ok())
                .map(|occurrence| self.label(BranchLabel::Branch(home_product_branch(occurrence))))
                .unwrap_or_default(),
            BranchLabel::Branch(branch) => home_branch_observation(self.graph, branch)
                .map(|observed| observed.branch_identity().name().as_str().to_owned())
                .unwrap_or_default(),
        }
    }
}

/// How an audit record names the branch an operation acted on.
#[derive(Clone, Copy)]
pub(super) enum BranchLabel<'a> {
    Named(&'a str),
    Branch(WorthQueryProductBranch),
    /// The target of a review.
    Reviewed(worth_store_application::HomeReviewId),
}
