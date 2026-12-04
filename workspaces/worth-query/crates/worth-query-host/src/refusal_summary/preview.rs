//! "What-if" preview fork, adoption and discard refusals.
use crate::application_home::{
    WorthQueryPreviewAdoptDenial, WorthQueryPreviewDiscardDenial, WorthQueryPreviewForkDenial,
};

#[cfg(feature = "gestures-undo")]
use crate::session::WorkspaceGestureAdoptDenial;
use crate::session::{workspace::SessionWorkspaceDenial, WorthQueryPreviewSubscriptionDenial};

#[cfg(feature = "gestures-undo")]
use super::request::STALE;
use super::request::{BUSY, SESSION_EXPIRED};
use worth_query_execution::facade::product::WorthQueryExpectedProductBranchAdoptionDenial as AdoptionDenial;

use super::summary::{
    WorthQueryRefusalCategory as Category, WorthQueryRefusalSummary as Summary,
    WorthQueryUserFacingRefusal,
};

const PREVIEW_UNSETTLED: Summary = Summary::with_message(
    Category::Unavailable,
    "The preview couldn't be created yet. Try again in a moment.",
);

impl WorthQueryUserFacingRefusal for WorthQueryPreviewForkDenial {
    fn user_summary(&self) -> Summary {
        match self {
            Self::Advancement(cause) | Self::ContinuationAdvancement { denial: cause, .. } => {
                cause.user_summary()
            }
            Self::Selection(_) => BUSY,
            Self::ForeignHome => PREVIEW_UNSETTLED,
            Self::DurableSignalRetirementRequired { .. } => Summary::with_message(
                Category::Unavailable,
                "This Home cannot retire a preview with an isolated Signal branch.",
            ),
            Self::RecoveryMode(_)
            | Self::Create(_)
            | Self::Recovery { .. }
            | Self::NoEffect(_)
            | Self::ReleasedOriginal(_) => PREVIEW_UNSETTLED,
        }
        .with_report(self)
    }
}

impl WorthQueryUserFacingRefusal for WorthQueryPreviewAdoptDenial {
    fn user_summary(&self) -> Summary {
        if self.is_stale_head() {
            return Summary::with_message(
                Category::Conflict,
                "Your data changed after this preview was made. Make a new preview to apply it.",
            )
            .with_report(self);
        }
        match self {
            Self::Advancement(cause) => cause.user_summary(),
            Self::Adoption(AdoptionDenial::Merge(cause)) => return cause.user_summary(),
            Self::Adoption(_) => BUSY,
            Self::Authorization(cause) => cause.user_summary(),
            Self::ReadOverlay => {
                Summary::with_message(Category::Validation, "A read overlay cannot be adopted.")
            }
        }
        .with_report(self)
    }
}

impl WorthQueryUserFacingRefusal for WorthQueryPreviewDiscardDenial {
    fn user_summary(&self) -> Summary {
        match self {
            Self::ActiveBranchProtected => Summary::with_message(
                Category::Validation,
                "You can't discard the version you're currently using.",
            ),
            Self::Advancement(cause) => cause.user_summary(),
            Self::Close(_) => BUSY,
            Self::ForeignHome => PREVIEW_UNSETTLED,
        }
        .with_report(self)
    }
}

#[cfg(feature = "gestures-undo")]
impl WorthQueryUserFacingRefusal for WorkspaceGestureAdoptDenial {
    fn user_summary(&self) -> Summary {
        match self {
            Self::ParentBranchAdvanced { .. } => STALE,
            Self::AuthenticationExpired => SESSION_EXPIRED,
            Self::Adoption(cause) => cause.user_summary(),
            Self::Fork(cause) => cause.user_summary(),
        }
        .with_report(self)
    }
}

impl WorthQueryUserFacingRefusal for SessionWorkspaceDenial {
    fn user_summary(&self) -> Summary {
        match self {
            Self::AuthenticationExpired => SESSION_EXPIRED,
            Self::Preview(cause) => cause.user_summary(),
            Self::Advancement(cause) => cause.user_summary(),
            _ => return Summary::from_denial(self),
        }
        .with_report(self)
    }
}

impl WorthQueryUserFacingRefusal for WorthQueryPreviewSubscriptionDenial {
    fn user_summary(&self) -> Summary {
        match self {
            Self::Preview(cause) => cause.user_summary(),
            Self::Open(cause) => cause.user_summary(),
        }
        .with_report(self)
    }
}
