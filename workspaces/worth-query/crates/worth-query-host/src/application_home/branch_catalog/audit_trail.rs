//! Every branch operation, settled or refused, leaves a principal-attributed
//! audit record in its Home's branch custody.

use worth_execution::report::Reportable;
use worth_query_execution::facade::application_home_integration::{
    home_branch_observation, home_product_branch,
};
use worth_query_execution::facade::branch_merge::WorthQueryBranchMergeDenial as MergeDenial;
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
    ExportReviewArchive,
    ImportReviewArchive,
    PromoteFromFork,
    ResolveConflict,
    SealReview,
    SubmitProposal,
    CancelReview,
    CancelPromotion,
    FastForward,
    SetProtection,
    UseEmergencyElevation,
    /// A personal workspace step back, from `session.undo()`.
    Undo,
    Redo,
}

impl BranchAuditOperation {
    pub const ALL: [Self; 21] = [
        Self::CreateBranch,
        Self::DeleteBranch,
        Self::Merge,
        Self::CherryPick,
        Self::RevertCommit,
        Self::TagFrontier,
        Self::ProposeMerge,
        Self::ApproveMerge,
        Self::ExportReviewArchive,
        Self::ImportReviewArchive,
        Self::PromoteFromFork,
        Self::ResolveConflict,
        Self::SealReview,
        Self::SubmitProposal,
        Self::CancelReview,
        Self::CancelPromotion,
        Self::FastForward,
        Self::SetProtection,
        Self::UseEmergencyElevation,
        Self::Undo,
        Self::Redo,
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
            Self::ExportReviewArchive => "export_review_archive",
            Self::ImportReviewArchive => "import_review_archive",
            Self::PromoteFromFork => "promote_from_fork",
            Self::ResolveConflict => "resolve_conflict",
            Self::SealReview => "seal_review",
            Self::SubmitProposal => "submit_proposal",
            Self::CancelReview => "cancel_review",
            Self::CancelPromotion => "cancel_promotion",
            Self::FastForward => "fast_forward",
            Self::SetProtection => "set_protection",
            Self::UseEmergencyElevation => "use_emergency_elevation",
            Self::Undo => "undo",
            Self::Redo => "redo",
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
        let substantive_refusal = match outcome.as_ref().err().and_then(BranchDenial::merge_denial)
        {
            Some(cause)
                if matches!(
                    cause,
                    MergeDenial::EmergencyElevationCannotPersist
                        | MergeDenial::AftermathUnsettled
                        | MergeDenial::AftermathCustodyUnavailable
                        | MergeDenial::AftermathCannotRewind
                        | MergeDenial::WorkspaceGestureUnsettled
                        | MergeDenial::WorkspaceGestureCustodyUnavailable
                ) =>
            {
                Some(cause)
            }
            _ => None,
        };
        let (revision, refusal) = match &outcome {
            Ok(settled) => (settled.audited_revision(), None),
            Err(denial) => {
                let code = substantive_refusal
                    .map_or_else(|| denial.report_code(), |cause| cause.report_code());
                (None, Some(code.as_str().to_owned()))
            }
        };
        let audit = HomeBranchAudit {
            principal: self.custody_principal(),
            operation: operation.code().to_owned(),
            branch: self.label(branch),
            revision: revision.map(ProductRevision::get),
            refusal,
        };
        let refusing: Option<&dyn Reportable> = match (&outcome, substantive_refusal) {
            (_, Some(cause)) => Some(cause),
            (Err(denial), None) => Some(denial),
            (Ok(_), None) => None,
        };
        self.tap(&audit, refusing, true);
        // A settled operation keeps its published fate. Refused custody can
        // report an audit failure because it published no product change.
        let recorded = self.custody().record_audit(self.execution, audit);
        if substantive_refusal.is_some() {
            recorded?;
        }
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
        self.tap(&audit, None, false);
        // As in `audited`: the settlement stands whatever this write does.
        let _ = self.custody().record_audit(self.execution, audit);
    }

    pub(super) fn audit_refusal<T>(
        &self,
        operation: BranchAuditOperation,
        branch: BranchLabel<'_>,
        outcome: Result<T, BranchDenial>,
    ) -> Result<T, BranchDenial> {
        if let Err(denial) = &outcome {
            let refusing: &dyn Reportable = match denial {
                BranchDenial::Merge(cause) => cause,
                denial => denial,
            };
            let audit = HomeBranchAudit {
                principal: self.custody_principal(),
                operation: operation.code().to_owned(),
                branch: self.label(branch),
                revision: None,
                refusal: Some(refusing.report_code().as_str().to_owned()),
            };
            self.tap(&audit, Some(refusing), true);
            self.custody().record_audit(self.execution, audit)?;
        }
        outcome
    }

    pub(super) fn label(&self, branch: BranchLabel<'_>) -> String {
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
