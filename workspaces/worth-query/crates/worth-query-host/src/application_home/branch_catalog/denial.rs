//! Why a branch operation refused.

use worth_execution::report::{Disposition, RetryHint};
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementDenial,
    application_home_integration::{
        WorthQueryBranchCatalogDenial, WorthQueryRootFastForwardDenial,
    },
    branch_merge::{WorthQueryBranchMergeDenial, WorthQueryMergeReviewMismatch},
    eligibility::WorthQueryAbilityEligibilityDenial,
    product::WorthQueryApplicationProductBranchCloseDenial,
};
use worth_runtime_world::facade::{
    ProductBranchInventoryDenial, ProductBranchNameDenial, RuntimeWorldReferenceDenial,
    RuntimeWorldServiceDenial,
};
use worth_store_application::{HomeBranchCustodyDenial, HomeForkDenial, HomeReviewPhase};

use super::{BranchAbility, MergeSide, ProductRevision};

#[derive(Debug)]
pub enum BranchDenial {
    InvalidName,
    /// The Home gives its own references names like this.
    ReservedName,
    Name(ProductBranchNameDenial),
    /// The program names no such ability, so nobody holds it.
    AbilityNotDeclared(BranchAbility),
    AbilityDenied(BranchAbility),
    Ability(Box<WorthQueryAbilityEligibilityDenial>),
    AuthenticationExpired,
    /// A principal confined to a fork, or a branch a fork owns.
    ForkConfined,
    NotFound,
    /// A branch of this name exists.
    BranchAlreadyExists,
    /// The tag exists. A tag never changes what it binds.
    TagAlreadyExists,
    /// The serving branch cannot be deleted.
    ServingBranch,
    /// The branch moved while the operation ran.
    Moved,
    /// The branch to merge is past the head that was reviewed.
    SourceMoved,
    /// The source branch's protection forbids using it for a merge, pick or advance.
    MergeSourceForbidden,
    /// The target branch's protection forbids merging or advancing into it.
    MergeTargetForbidden,
    /// The source branch's protection forbids creating a branch from it.
    BranchFromForbidden,
    /// The merge is of the reviewed branches, exchanged.
    ReviewExchanged,
    /// The branch of this side is not the one that was reviewed. One deleted and cut
    /// again under its name is another branch.
    ReviewedOtherBranch(MergeSide),
    /// The commit is in no history it was looked for in.
    NotAnAncestor,
    Reference(RuntimeWorldReferenceDenial),
    Catalog(WorthQueryBranchCatalogDenial),
    FastForward(Box<WorthQueryRootFastForwardDenial>),
    ReviewPublication(Box<worth_query_execution::facade::application_home_integration::WorthQueryWorkspaceStepDenial>),
    /// The scope asked for is more than the principal may be shown. Nothing was
    /// read to decide it.
    DisclosureInsufficient,
    /// A commit is disclosed from a branch, and a scope narrower than the product
    /// shows no branch's commits.
    HistoryNotDisclosed,
    ChangeStream(super::WorthQueryChangeStreamDenial),
    /// The diff, merge, pick or revert itself refused.
    Merge(WorthQueryBranchMergeDenial),
    Close(Box<WorthQueryApplicationProductBranchCloseDenial>),
    Inventory(RuntimeWorldServiceDenial<ProductBranchInventoryDenial>),
    Retention(HomeForkDenial),
    Advancement(WorthQueryAdvancementDenial),
    /// A request key is empty or longer than its bound.
    InvalidRequestKey,
    /// The key already named another request of this principal.
    RequestKeyReused,
    ReviewNotFound,
    /// Another handle moved the review past the revision this one acted at.
    /// Resume it and act again.
    ReviewRevisionMoved {
        current: u64,
    },
    /// The review still has conflicts to resolve.
    ReviewOpen,
    /// The review is sealed and not yet submitted.
    ReviewNotSubmitted,
    /// The review is proposed: its draft no longer changes.
    ReviewProposed,
    /// An approval of the review is settling. Approve again to learn its fate.
    ReviewSettling,
    /// The review was settled, under another approval.
    ReviewSettled,
    ReviewCancelled,
    /// The conflict takes no side: only one field of a record does.
    ConflictNotResolvable,
    /// A conflict remains, so the draft cannot be sealed.
    ConflictsRemain,
    /// The resolved relations would introduce a cycle.
    AcyclicityViolation,
    /// The digest is not the sealed draft's, or the draft can no longer be made
    /// as it was reviewed.
    StaleReview,
    /// The target moved since the reviewed draft was made of it. Propose and
    /// review again against `current`.
    ReviewedTargetMoved {
        current: ProductRevision,
    },
    /// The review's recorded heads or sides cannot be read back as recorded.
    ReviewUnreadable,
    /// A portable review archive failed its wire admission.
    ReviewArchive(worth_query_package_archive::facade::WorthQueryPackageArchiveDenial),
    /// The branch is not the occurrence the request named: it was deleted, or
    /// cut again under its name.
    BranchIncarnationMismatch,
    /// A merge of this source into the target stands undone. Merging it would
    /// silently keep its changes out; reapply the undone merge instead.
    PreviouslyUndoneMerge {
        undo_commit: worth_runtime_world::facade::CompositeCommitIdentity,
    },
    /// No merge of this source into the target stands undone.
    NothingUndone,
    PromotionNotFound,
    /// The promotion's fate is recorded; a new promotion needs a new key.
    PromotionSettled,
    /// The promotion key was allocated for another fork, target or revision.
    PromotionKeyMismatch,
    /// The fork moved past the head its promotion key was allocated at.
    PromotedForkMoved,
    Custody(HomeBranchCustodyDenial),
    /// The principal may not merge, and the source touched a record outside its
    /// reach, or of a kind no reach covers. Nothing moved.
    RebacReachInsufficient,
}

impl BranchDenial {
    pub(super) const fn from_review_phase(phase: HomeReviewPhase) -> Self {
        match phase {
            HomeReviewPhase::Open => Self::ReviewOpen,
            HomeReviewPhase::Sealed => Self::ReviewNotSubmitted,
            HomeReviewPhase::Proposed => Self::ReviewProposed,
            HomeReviewPhase::Settling => Self::ReviewSettling,
            HomeReviewPhase::Settled => Self::ReviewSettled,
            HomeReviewPhase::Cancelled => Self::ReviewCancelled,
        }
    }
}

impl From<HomeBranchCustodyDenial> for BranchDenial {
    fn from(cause: HomeBranchCustodyDenial) -> Self {
        use HomeBranchCustodyDenial as Custody;
        match cause {
            Custody::ReviewUnknown => Self::ReviewNotFound,
            Custody::ReviewRevisionMoved { current } => Self::ReviewRevisionMoved { current },
            Custody::ReviewPhase(phase) => Self::from_review_phase(phase),
            Custody::ConflictUnknown => Self::ConflictNotResolvable,
            Custody::ConflictsRemain => Self::ConflictsRemain,
            Custody::RequestKeyInUse => Self::RequestKeyReused,
            Custody::PromotionUnknown => Self::PromotionNotFound,
            Custody::PromotionSettled => Self::PromotionSettled,
            cause => Self::Custody(cause),
        }
    }
}

impl From<WorthQueryAdvancementDenial> for BranchDenial {
    fn from(cause: WorthQueryAdvancementDenial) -> Self {
        Self::Advancement(cause)
    }
}

impl From<RuntimeWorldReferenceDenial> for BranchDenial {
    fn from(cause: RuntimeWorldReferenceDenial) -> Self {
        match cause {
            RuntimeWorldReferenceDenial::TagAlreadyExists => Self::TagAlreadyExists,
            RuntimeWorldReferenceDenial::HeadMoved => Self::Moved,
            RuntimeWorldReferenceDenial::BranchUnavailable => Self::NotFound,
            cause => Self::Reference(cause),
        }
    }
}

impl From<WorthQueryBranchCatalogDenial> for BranchDenial {
    fn from(cause: WorthQueryBranchCatalogDenial) -> Self {
        match cause {
            WorthQueryBranchCatalogDenial::Reference(cause) => cause.into(),
            WorthQueryBranchCatalogDenial::NotAnAncestor => Self::NotAnAncestor,
            cause => Self::Catalog(cause),
        }
    }
}

impl From<WorthQueryMergeReviewMismatch> for BranchDenial {
    fn from(mismatch: WorthQueryMergeReviewMismatch) -> Self {
        use WorthQueryMergeReviewMismatch as Mismatch;
        match mismatch {
            Mismatch::Exchanged => Self::ReviewExchanged,
            Mismatch::OtherBranch(side) => Self::ReviewedOtherBranch(side),
            Mismatch::Moved(MergeSide::Target) => Self::Moved,
            Mismatch::Moved(MergeSide::Source) => Self::SourceMoved,
        }
    }
}

impl BranchDenial {
    /// The merge refusal behind this denial, whether a merge refused directly
    /// or a serving-root advance refused while adopting or retaining one.
    pub fn merge_denial(&self) -> Option<&WorthQueryBranchMergeDenial> {
        use worth_query_execution::facade::product::WorthQueryExpectedProductBranchAdoptionDenial as Adoption;
        match self {
            Self::Merge(cause) => Some(cause),
            Self::FastForward(cause) => match cause.as_ref() {
                WorthQueryRootFastForwardDenial::Custody(cause)
                | WorthQueryRootFastForwardDenial::Adoption(Adoption::Merge(cause)) => Some(cause),
                _ => None,
            },
            _ => None,
        }
    }
}

/// Large owner causes stay boxed so a branch closure's `Result` stays small.
const _: () = assert!(size_of::<BranchDenial>() <= 128);

impl From<WorthQueryAbilityEligibilityDenial> for BranchDenial {
    fn from(cause: WorthQueryAbilityEligibilityDenial) -> Self {
        Self::Ability(Box::new(cause))
    }
}

impl From<WorthQueryRootFastForwardDenial> for BranchDenial {
    fn from(cause: WorthQueryRootFastForwardDenial) -> Self {
        Self::FastForward(Box::new(cause))
    }
}

impl From<WorthQueryApplicationProductBranchCloseDenial> for BranchDenial {
    fn from(cause: WorthQueryApplicationProductBranchCloseDenial) -> Self {
        Self::Close(Box::new(cause))
    }
}

impl From<HomeForkDenial> for BranchDenial {
    fn from(cause: HomeForkDenial) -> Self {
        Self::Retention(cause)
    }
}

worth_query_admission::query_denial_report!(
    BranchDenial, "query.host.branch", "The branch operation was refused.",
    match {
        Self::InvalidName => (code "query.host.branch.invalid_name", InvalidInput),
        Self::ReservedName => (code "query.host.branch.reserved_name", InvalidInput),
        Self::Name(cause) => (from cause),
        Self::AbilityNotDeclared(_) => (code "query.host.branch.ability_not_declared", Authorization),
        Self::AbilityDenied(_) => (code "query.host.branch.ability_denied", Authorization),
        Self::ForkConfined => (code "query.host.branch.fork_confined", Authorization),
        Self::DisclosureInsufficient => (code "query.host.branch.disclosure_insufficient", Authorization),
        Self::HistoryNotDisclosed => (code "query.host.branch.history_not_disclosed", Authorization),
        Self::AuthenticationExpired => (code "query.host.branch.authentication_expired", Authorization, Disposition::Retry(RetryHint::WithFreshAuthority)),
        Self::Ability(cause) => (from cause.as_ref()),
        Self::NotFound => (code "query.host.branch.not_found", NotFound),
        Self::NotAnAncestor => (code "query.host.branch.not_an_ancestor", NotFound),
        Self::BranchAlreadyExists => (code "query.host.branch.branch_already_exists", Conflict),
        Self::TagAlreadyExists => (code "query.host.branch.tag_already_exists", Conflict),
        Self::ServingBranch => (code "query.host.branch.serving_branch", Conflict),
        Self::Moved => (code "query.host.branch.moved", Conflict, Disposition::Retry(RetryHint::AfterBasisAdvance)),
        Self::SourceMoved => (code "query.host.branch.source_moved", Conflict, Disposition::Retry(RetryHint::AfterBasisAdvance)),
        Self::MergeSourceForbidden => (code "query.host.branch.merge_source_forbidden", Authorization),
        Self::MergeTargetForbidden => (code "query.host.branch.merge_target_forbidden", Authorization),
        Self::BranchFromForbidden => (code "query.host.branch.branch_from_forbidden", Authorization),
        Self::ReviewExchanged => (code "query.host.branch.review_exchanged", InvalidInput),
        Self::ReviewedOtherBranch(_) => (code "query.host.branch.reviewed_other_branch", Conflict),
        Self::Reference(cause) => (from cause),
        Self::Catalog(cause) => (from cause),
        Self::FastForward(cause) => (from cause.as_ref()),
        Self::ReviewPublication(cause) => (from cause.as_ref()),
        Self::Merge(cause) => (from cause),
        Self::ChangeStream(cause) => (from cause),
        Self::Close(cause) if matches!(**cause, WorthQueryApplicationProductBranchCloseDenial::ObligationUnsettled) => (code "query.host.branch.obligation_unsettled", Conflict),
        Self::Close(_) => (code "query.host.branch.close_refused", Conflict),
        Self::Inventory(cause) => (from cause),
        Self::Retention(cause) => (from cause),
        Self::Advancement(cause) => (from cause),
        Self::InvalidRequestKey => (code "query.host.branch.invalid_request_key", InvalidInput),
        Self::RequestKeyReused => (code "query.host.branch.request_key_reused", Conflict),
        Self::ReviewNotFound => (code "query.host.branch.review_not_found", NotFound),
        Self::ReviewRevisionMoved { .. } => (code "query.host.branch.review_revision_moved", Conflict, Disposition::Retry(RetryHint::AfterBasisAdvance)),
        Self::ReviewOpen => (code "query.host.branch.review_open", Conflict),
        Self::ReviewNotSubmitted => (code "query.host.branch.review_not_submitted", Conflict),
        Self::ReviewProposed => (code "query.host.branch.review_proposed", Conflict),
        Self::ReviewSettling => (code "query.host.branch.review_settling", Conflict, Disposition::Retry(RetryHint::AfterBackoff)),
        Self::ReviewSettled => (code "query.host.branch.review_settled", Conflict),
        Self::ReviewCancelled => (code "query.host.branch.review_cancelled", Conflict),
        Self::ConflictNotResolvable => (code "query.host.branch.conflict_not_resolvable", InvalidInput),
        Self::AcyclicityViolation => (code "query.host.branch.acyclicity_violation", Conflict),
        Self::ConflictsRemain => (code "query.host.branch.conflicts_remain", Conflict),
        Self::StaleReview => (code "query.host.branch.stale_review", Conflict),
        Self::ReviewedTargetMoved { .. } => (code "query.host.branch.reviewed_target_moved", Conflict, Disposition::Retry(RetryHint::AfterBasisAdvance)),
        Self::ReviewUnreadable => (code "query.host.branch.review_unreadable", NotFound),
        Self::ReviewArchive(_) => (code "query.host.branch.review_archive_invalid", InvalidInput),
        Self::BranchIncarnationMismatch => (code "query.host.branch.branch_incarnation_mismatch", Conflict),
        Self::PreviouslyUndoneMerge { .. } => (code "query.host.branch.previously_undone_merge", Conflict),
        Self::NothingUndone => (code "query.host.branch.nothing_undone", Conflict),
        Self::PromotionNotFound => (code "query.host.branch.promotion_not_found", NotFound),
        Self::PromotionSettled => (code "query.host.branch.promotion_settled", Conflict),
        Self::PromotionKeyMismatch => (code "query.host.branch.promotion_key_mismatch", InvalidInput),
        Self::PromotedForkMoved => (code "query.host.branch.promoted_fork_moved", Conflict),
        Self::Custody(cause) => (from cause),
        Self::RebacReachInsufficient => (code "query.host.branch.rebac_reach_insufficient", Authorization),
    }
);
