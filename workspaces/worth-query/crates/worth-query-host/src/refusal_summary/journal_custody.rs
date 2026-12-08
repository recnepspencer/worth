//! Disclosure-safe summaries for Host journal custody refusals.
use super::summary::{
    WorthQueryRefusalCategory as Category, WorthQueryRefusalSummary as Summary,
    WorthQueryUserFacingRefusal,
};
use crate::application_home::{ApplicationHomeDispatchJournalDenial, HomeForkDenial};

impl WorthQueryUserFacingRefusal for HomeForkDenial {
    fn user_summary(&self) -> Summary {
        Summary::from_denial(self)
    }
}

impl WorthQueryUserFacingRefusal for ApplicationHomeDispatchJournalDenial {
    fn user_summary(&self) -> Summary {
        let category = match self {
            Self::ForeignHome | Self::StaleIncarnation | Self::PrefixMismatch => Category::Conflict,
            Self::IdentityExhausted => Category::Capacity,
            Self::DeadlineUnavailable => Category::Interrupted,
            Self::Storage(_) => Category::Storage,
            Self::Execution(cause) => return Summary::from_denial(cause),
            Self::OwnerUnavailable
            | Self::AdmissionUnavailable
            | Self::PublicationPending
            | Self::PublicationUnresolved => Category::Unavailable,
        };
        Summary::of(category)
    }
}
