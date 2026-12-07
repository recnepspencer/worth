//! Undo and redo refusals, as an end user is told them.
use super::summary::{
    WorthQueryRefusalCategory as Category, WorthQueryRefusalSummary as Summary,
    WorthQueryUserFacingRefusal,
};
use crate::session::undo::{UndoDenial, UndoRewindBarrier};

const fn say(category: Category, message: &'static str) -> Summary {
    Summary::with_message(category, message)
}

impl WorthQueryUserFacingRefusal for UndoDenial {
    fn user_summary(&self) -> Summary {
        use Category::*;
        use UndoRewindBarrier as Barrier;
        let summary = match self {
            Self::HomeClosed => say(Unavailable, "This workspace is closed."),
            Self::AuthenticationExpired => Summary::of(SessionExpired),
            Self::Unauthorized => say(PermissionDenied, "You can't undo changes here."),
            Self::ActiveBranchRequired => say(Conflict, "Undo isn't available in this copy."),
            Self::SharedBranchRequiresRevert { .. }
            | Self::RewindBlocked(Barrier::SharedOrProtectedBranch) => say(
                Conflict,
                "This branch is shared, so changes are reversed with a revert, not undone.",
            ),
            Self::HeadMoved { .. } => say(
                Conflict,
                "Someone else changed this workspace. Your undo history has been refreshed.",
            ),
            Self::AtRoot => say(Validation, "There's nothing earlier to undo."),
            Self::AtTip => say(Validation, "There's nothing to redo."),
            Self::RewindBlocked(Barrier::ExternalEffectCommitted) => say(
                Validation,
                "This step sent something outside the app, which can't be undone. Follow it up instead.",
            ),
            Self::RewindBlocked(Barrier::AftermathUnsettled) => say(
                Conflict,
                "Something this step started hasn't settled yet. Undo once it has.",
            ),
            Self::RewindBlocked(Barrier::ObligationUnsettled) => say(
                Conflict,
                "Work on this workspace is still running. Undo once it finishes.",
            ),
            Self::RewindBlocked(Barrier::ActiveGroupInFlight) => say(
                Conflict,
                "Finish or cancel the open edit before undoing.",
            ),
            Self::InvalidLabel => say(Validation, "That step name can't be used."),
            Self::RecoveryRequired => say(
                Unavailable,
                "Reopen this workspace to find out whether the step completed.",
            ),
            Self::CrossBranchRefused { .. } => say(
                Conflict,
                "This step would break a rule shared across branches, so it wasn't made.",
            ),
            Self::Unavailable(_) => say(Unavailable, "Undo is unavailable right now. Try again."),
        };
        summary.with_report(self)
    }
}
