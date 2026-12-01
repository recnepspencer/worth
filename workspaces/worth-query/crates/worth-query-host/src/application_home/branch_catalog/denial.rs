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
use worth_store_application::HomeForkDenial;

use super::{BranchAbility, MergeSide};

#[derive(Debug)]
pub enum BranchDenial {
    InvalidName,
    /// The Home gives its own references names like this.
    ReservedName,
    Name(ProductBranchNameDenial),
    /// The program names no such ability, so nobody holds it.
    AbilityNotDeclared(BranchAbility),
    AbilityDenied(BranchAbility),
    Ability(WorthQueryAbilityEligibilityDenial),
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
    /// The merge is of the reviewed branches, exchanged.
    ReviewExchanged,
    /// The branch of this side is not the one that was reviewed. One deleted and cut
    /// again under its name is another branch.
    ReviewedOtherBranch(MergeSide),
    /// The commit is in no history it was looked for in.
    NotAnAncestor,
    Reference(RuntimeWorldReferenceDenial),
    Catalog(WorthQueryBranchCatalogDenial),
    FastForward(WorthQueryRootFastForwardDenial),
    /// The scope asked for is more than the principal may be shown. Nothing was
    /// read to decide it.
    DisclosureInsufficient,
    /// A commit is disclosed from a branch, and a scope narrower than the product
    /// shows no branch's commits.
    HistoryNotDisclosed,
    /// The diff, merge, pick or revert itself refused.
    Merge(WorthQueryBranchMergeDenial),
    Close(WorthQueryApplicationProductBranchCloseDenial),
    Inventory(RuntimeWorldServiceDenial<ProductBranchInventoryDenial>),
    Retention(HomeForkDenial),
    Advancement(WorthQueryAdvancementDenial),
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

impl From<HomeForkDenial> for BranchDenial {
    fn from(cause: HomeForkDenial) -> Self {
        Self::Retention(cause)
    }
}

worth_query_admission::query_denial_report!(
    BranchDenial, "query.host.branch", "The branch operation was refused.",
    match {
        Self::InvalidName | Self::ReservedName => (InvalidInput),
        Self::Name(cause) => (from cause),
        Self::AbilityNotDeclared(_)
        | Self::AbilityDenied(_)
        | Self::ForkConfined
        | Self::DisclosureInsufficient
        | Self::HistoryNotDisclosed => (Authorization),
        Self::AuthenticationExpired => (Authorization, Disposition::Retry(RetryHint::WithFreshAuthority)),
        Self::Ability(cause) => (from cause),
        Self::NotFound | Self::NotAnAncestor => (NotFound),
        Self::BranchAlreadyExists | Self::TagAlreadyExists | Self::ServingBranch => (Conflict),
        Self::Moved => (code "query.host.branch.moved", Conflict, Disposition::Retry(RetryHint::AfterBasisAdvance)),
        Self::SourceMoved => (code "query.host.branch.source_moved", Conflict, Disposition::Retry(RetryHint::AfterBasisAdvance)),
        Self::ReviewExchanged => (code "query.host.branch.review_exchanged", InvalidInput),
        Self::ReviewedOtherBranch(_) => (code "query.host.branch.reviewed_other_branch", Conflict),
        Self::Reference(cause) => (from cause),
        Self::Catalog(cause) => (from cause),
        Self::FastForward(cause) => (from cause),
        Self::Merge(cause) => (from cause),
        Self::Close(_) => (Conflict),
        Self::Inventory(cause) => (from cause),
        Self::Retention(cause) => (from cause),
        Self::Advancement(cause) => (from cause),
    }
);
