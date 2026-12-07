//! Branch and merge refusals, as an end user is told them.
//!
//! Each summary keeps its owner's structured code in its operator report, so
//! an application branches on `summary.code()` and never on the sentence.
use worth_query_execution::facade::branch_merge::WorthQueryBranchMergeDenial as MergeDenial;

use super::summary::{
    WorthQueryRefusalCategory as Category, WorthQueryRefusalSummary as Summary,
    WorthQueryUserFacingRefusal,
};
use crate::application_home::branch_catalog::BranchDenial;

const fn say(category: Category, message: &'static str) -> Summary {
    Summary::with_message(category, message)
}

impl WorthQueryUserFacingRefusal for BranchDenial {
    fn user_summary(&self) -> Summary {
        use Category::*;
        if let Some(cause) = self.merge_denial() {
            return cause.user_summary();
        }
        match self {
            Self::Merge(cause) => return cause.user_summary(),
            Self::InvalidName | Self::ReservedName | Self::Name(_) => {
                say(Validation, "That branch name can't be used. Choose another name.")
            }
            Self::AbilityNotDeclared(_) | Self::AbilityDenied(_) | Self::Ability(_) => {
                say(PermissionDenied, "You don't have permission to change branches here.")
            }
            Self::ForkConfined => say(PermissionDenied, "This can't be done from inside a sandbox copy."),
            Self::DisclosureInsufficient | Self::HistoryNotDisclosed => {
                say(PermissionDenied, "You don't have permission to see all of what this would change.")
            }
            Self::AuthenticationExpired => Summary::of(SessionExpired),
            Self::NotFound => say(NotFound, "That branch no longer exists."),
            Self::NotAnAncestor => say(NotFound, "That version isn't part of this branch's history."),
            Self::BranchAlreadyExists => say(Conflict, "A branch with that name already exists."),
            Self::TagAlreadyExists => say(Conflict, "A tag with that name already exists. Tags never change."),
            Self::ServingBranch => say(Conflict, "The branch in use can't be deleted."),
            Self::Moved => say(Conflict, "The branch changed while this ran. Refresh and try again."),
            Self::AcyclicityViolation => say(Conflict, "The chosen links would create a cycle."),
            Self::SourceMoved => {
                say(Conflict, "The branch being merged has changed since it was reviewed. Review it again.")
            }
            Self::MergeSourceForbidden => say(
                PermissionDenied,
                "This branch's protection forbids merging or cherry-picking from it.",
            ),
            Self::MergeTargetForbidden => say(
                PermissionDenied,
                "This branch's protection forbids merging into it.",
            ),
            Self::BranchFromForbidden => say(
                PermissionDenied,
                "This branch's protection forbids creating a branch or fork from it.",
            ),
            Self::ReviewExchanged => say(Validation, "The branches are the other way around from the review."),
            Self::ReviewedOtherBranch(_) => {
                say(Conflict, "A branch was replaced since the review. Review the merge again.")
            }
            Self::Close(cause) if matches!(**cause, worth_query_execution::facade::product::WorthQueryApplicationProductBranchCloseDenial::ObligationUnsettled) => {
                say(Conflict, "A query obligation on this branch is still open. Settle it before closing the branch.")
            }
            Self::FastForward(cause) if matches!(**cause, worth_query_execution::facade::application_home_integration::WorthQueryRootFastForwardDenial::ObligationUnsettled) => {
                let cause = cause.as_ref();
                return say(Conflict, "A query obligation is still open. Settle it on its branch before advancing the serving root.").with_report(cause);
            }
            Self::Reference(_) | Self::Catalog(_) | Self::FastForward(_) | Self::Close(_) => {
                say(Conflict, "The branch changed while this ran. Refresh and try again.")
            }
            Self::Inventory(_) | Self::Retention(_) | Self::Advancement(_) | Self::Custody(_) | Self::ChangeStream(_) => {
                Summary::from_denial(self)
            }
            Self::ReviewPublication(cause) => Summary::from_denial(cause.as_ref()),
            Self::InvalidRequestKey => say(Validation, "The request key must be 1 to 128 characters."),
            Self::RequestKeyReused => say(Conflict, "That request key was already used for something else."),
            Self::ReviewNotFound => say(NotFound, "That merge review no longer exists."),
            Self::ReviewRevisionMoved { .. } => {
                say(Conflict, "Someone else changed this merge review. Reopen it to see the latest.")
            }
            Self::ReviewOpen => say(Conflict, "This merge still has conflicts to resolve."),
            Self::ReviewNotSubmitted => say(Conflict, "This merge hasn't been submitted for approval yet."),
            Self::ReviewProposed => say(Conflict, "This merge was already submitted for approval."),
            Self::ReviewSettling => say(Unavailable, "This merge is being approved right now. Try again."),
            Self::ReviewSettled => say(Conflict, "This merge was already approved."),
            Self::ReviewCancelled => say(Conflict, "This merge review was cancelled."),
            Self::ConflictNotResolvable => {
                say(Validation, "This conflict can't be settled by picking a side. Change the branch instead.")
            }
            Self::ConflictsRemain => say(Conflict, "Resolve every conflict before finishing this merge."),
            Self::StaleReview => say(Conflict, "What was reviewed is out of date. Review the merge again."),
            Self::ReviewedTargetMoved { .. } => {
                say(Conflict, "The branch changed after the review. Propose and review the merge again.")
            }
            Self::ReviewUnreadable => say(NotFound, "The history this merge review needs is no longer available."),
            Self::ReviewArchive(_) => say(Validation, "The portable review archive could not be admitted."),
            Self::BranchIncarnationMismatch => {
                say(Conflict, "That branch was deleted or recreated since. Start again from the current one.")
            }
            Self::PreviouslyUndoneMerge { .. } => say(
                Conflict,
                "This branch was merged before and then undone. Choose to reapply that merge to bring it back.",
            ),
            Self::NothingUndone => say(Conflict, "No undone merge of that branch is there to reapply."),
            Self::PromotionNotFound => say(NotFound, "That promotion is unknown here."),
            Self::PromotionSettled => say(Conflict, "That promotion is already finished. Start a new one."),
            Self::PromotionKeyMismatch => say(Validation, "That promotion key was made for a different promotion."),
            Self::PromotedForkMoved => {
                say(Conflict, "The sandbox changed after the promotion was prepared. Prepare it again.")
            }
            Self::RebacReachInsufficient => say(
                PermissionDenied,
                "This changes records you don't have access to, so you can't merge it.",
            ),
        }
        .with_report(self)
    }
}

impl WorthQueryUserFacingRefusal for MergeDenial {
    fn user_summary(&self) -> Summary {
        use Category::*;
        match self {
            Self::OwnedParentMissing => say(Conflict, "The chosen child has no surviving owner."),
            Self::NamingHistoryUnavailable => say(Unsupported, "The persistent naming history for this change is unavailable."),
            Self::SettlementInFlight { .. } => say(Unavailable, "The persistent names are still settling. Try again shortly."),
            Self::DerivedOutputDependsOnHistory { .. } => say(
                Unsupported,
                "This change includes computed results that depend on their own earlier results.",
            ),
            Self::DerivedOutputAuthored => say(
                Conflict,
                "A computed result in this change was also edited directly.",
            ),
            Self::DerivedOutputMergeNotYetAdmitted
            | Self::RecordKindUnowned { .. } => {
                say(Unsupported, "This kind of data can't be merged yet.")
            }
            Self::ObligationUnsettled => say(
                Conflict,
                "A query obligation on a participating branch is still open. Settle it on its branch and try again.",
            ),
            Self::WorkflowOperationUnsettled { .. } => say(
                Conflict,
                "A workflow step on this branch is still running. Merge once it finishes.",
            ),
            Self::WorkflowApprovalUnperformed { .. } => say(
                Conflict,
                "A workflow approval on this branch hasn't taken effect yet. Merge once it has.",
            ),
            Self::WorkflowHistoryCannotRewind { .. } => say(
                Validation,
                "Undoing this would rewind a workflow's history, which can't be undone.",
            ),
            Self::EmergencyElevationCannotPersist => say(
                PermissionDenied,
                "Emergency access stays on the branch where it was granted. This change can't transfer or restore it.",
            ),
            Self::ProgramVersionMismatch => say(
                Unsupported,
                "These branches run different versions of the app. Upgrade the branch first.",
            ),
            Self::AftermathUnsettled => say(
                Conflict,
                "Settle the application recovery on its branch before continuing.",
            ),
            Self::AftermathCustodyUnavailable => say(
                Unavailable,
                "The application recovery state couldn't be checked. Try again.",
            ),
            Self::AftermathCannotRewind => say(
                Validation,
                "This commit recorded application aftermath. Follow it up on its branch.",
            ),
            Self::WorkspaceGestureUnsettled => say(
                Conflict,
                "Finish or cancel the workspace gesture before combining these branches.",
            ),
            Self::WorkspaceGestureCustodyUnavailable => say(
                Unavailable,
                "The workspace gestures couldn't be checked. Try again.",
            ),
            Self::ExternalDispatchUnsettled => say(
                Conflict,
                "Something this branch sent out hasn't been answered yet. Merge once it has.",
            ),
            Self::ExternalEffectCannotRewind => say(
                Validation,
                "This change sent something outside the app, which can't be undone. Follow it up instead.",
            ),
            Self::PolicyColumnNotInstalled { .. }
            | Self::PolicyRelationNotInstalled { .. }
            | Self::CounterColumnNotInteger { .. }
            | Self::PolicyDeclaredTwice { .. }
            | Self::AsymmetricComparator { .. } => Summary::of(Internal),
            Self::SetRemovalForbidden { .. } => say(
                Validation,
                "Items can only be added to this list, never removed.",
            ),
            Self::RevertDisallowedByPolicy { .. } => {
                say(Validation, "This change can't be undone by its rules.")
            }
            Self::PatchNotApplied => say(NotFound, "That change isn't on this branch."),
            Self::AlreadyCompensated => say(Conflict, "That change was already undone."),
            Self::PartlyCompensated => say(Conflict, "Part of that change was already undone."),
            Self::EmptyPatch => say(Validation, "That version changed nothing to undo."),
            Self::RootCommit | Self::ParentNotNamed | Self::NoSuchParent { .. } => say(
                Validation,
                "Choose which earlier version this change is measured against.",
            ),
            Self::DisclosureInsufficient => say(
                PermissionDenied,
                "You don't have permission to see all of what this would change.",
            ),
            Self::ScopeNotInstalled { .. } => Summary::of(Internal),
            Self::CounterOverflow { .. } => {
                say(Validation, "Merging would push a count past its limit.")
            }
            Self::HistoryUnavailable | Self::EmptyIntersection => say(
                NotFound,
                "The shared history these branches need is no longer available.",
            ),
            Self::WalkBudgetExhausted => say(
                Capacity,
                "These branches are too far apart to compare at once.",
            ),
            Self::Moved | Self::NoEffect(_) => say(
                Conflict,
                "The branch changed while this ran. Refresh and try again.",
            ),
            Self::Protected(worth_runtime_world::facade::BranchProtectionDenial::DistinctApproverRequired) => say(
                PermissionDenied,
                "Someone other than whoever proposed this merge must approve it.",
            ),
            Self::Protected(_) => say(
                PermissionDenied,
                "This branch is protected against that change.",
            ),
            Self::Read(_) | Self::RecordUnreadable | Self::TrustedTime(_) => Summary::of(Unavailable),
            Self::Content(cause) => super::stops::content(cause),
            Self::ReviewSourceNotPortable(_) => say(
                Validation,
                "The branch holds changes that cannot be carried to another home.",
            ),
            Self::ReviewArchiveFrontierMissing => say(
                NotFound,
                "This home does not hold the history the review archive stands on.",
            ),
            Self::ReviewArchiveHeld => {
                say(Conflict, "This home already holds the changes in the review archive.")
            }
            Self::ReviewArchiveForged => {
                say(Validation, "The review archive does not match what was reviewed.")
            }
            Self::ReviewArchiveViolatesRule => say(
                Validation,
                "The archived changes would break one of the app's rules.",
            ),
            Self::NotAdmissible => say(
                Validation,
                "The merged data would break one of the app's rules.",
            ),
            Self::ManagedPublicationUnavailable(_) => say(
                Unavailable,
                "Live query updates are temporarily unavailable. Try the branch operation again shortly.",
            ),
            Self::Unsettled => say(
                Unavailable,
                "It isn't known yet whether this finished. Check again shortly.",
            ),
            Self::Ancestry(_) | Self::Merge(_) | Self::Catalog(_) | Self::Advancement(_) => {
                Summary::from_denial(self)
            }
        }
        .with_report(self)
    }
}
