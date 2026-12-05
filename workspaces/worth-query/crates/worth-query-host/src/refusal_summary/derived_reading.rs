//! A session's derived readings and the refreshes that compare them.
use crate::session::{feature_refresh::WorthQueryFeatureRefreshDenial, WorthQueryReadDenial};

use super::summary::{
    WorthQueryRefusalCategory as Category, WorthQueryRefusalSummary as Summary,
    WorthQueryUserFacingRefusal,
};

impl<Stopped: std::fmt::Debug + Send + Sync + 'static> WorthQueryUserFacingRefusal
    for WorthQueryReadDenial<Stopped>
{
    fn user_summary(&self) -> Summary {
        Summary::from_denial(self)
    }
}

impl<Key, Edit, Refresh, Stopped> WorthQueryUserFacingRefusal
    for WorthQueryFeatureRefreshDenial<Key, Edit, Refresh, Stopped>
where
    Edit: WorthQueryUserFacingRefusal,
    Refresh: WorthQueryUserFacingRefusal,
    Stopped: std::fmt::Debug + Send + Sync + 'static,
{
    fn user_summary(&self) -> Summary {
        match self {
            Self::Edit(cause) => cause.user_summary(),
            Self::Refresh { cause, .. } => cause.user_summary(),
            Self::Links(cause) => cause.user_summary(),
            Self::Output { cause, .. } => cause.user_summary(),
            Self::UnknownFeature(_) => super::request::MISSING_ITEM,
            Self::Envelope(cause) => Summary::from_denial(cause),
            Self::IncompleteTouchCoverage => Summary::of(Category::Internal),
            Self::Settlement(_) | Self::LinksMoved => Summary::of(Category::Internal),
        }
    }
}

impl<Stopped: std::fmt::Debug + Send + Sync + 'static> WorthQueryUserFacingRefusal
    for crate::application_home::branch_catalog::BranchReadingWatchDenial<Stopped>
{
    fn user_summary(&self) -> Summary {
        Summary::from_denial(self)
    }
}

impl<Stopped: std::fmt::Debug + Send + Sync + 'static> WorthQueryUserFacingRefusal
    for crate::application_home::branch_catalog::BranchSignalComparisonDenial<Stopped>
{
    fn user_summary(&self) -> Summary {
        Summary::from_denial(self)
    }
}
