//! The closed refusal vocabulary and the end-user summary it renders.
use std::borrow::Cow;
use std::fmt;

use worth_execution::report::{
    DenialClass, DiagnosticDetail, Disposition, OperatorReport, Reportable, RetryHint,
};
use worth_query_execution::facade::domain_refusal::WorthQueryDomainRefusal;

/// What kind of problem stopped an operation, from the end user's side.
///
/// Closed and machine-readable for presentation. Use
/// [`WorthQueryRefusalSummary::retry_hint`] to decide whether to offer a retry.
/// The variant names never reach end-user text.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum WorthQueryRefusalCategory {
    /// The input or a rule declared by the application refused the request.
    Validation,
    /// Something changed since the user last saw it, or the step already happened.
    Conflict,
    /// The signed-in user may not perform or see this.
    PermissionDenied,
    /// The session's sign-in proof expired. It is not a missing permission:
    /// a renewed session (or a self-renewing one, on its next call) succeeds.
    SessionExpired,
    /// The item, or the history needed to act on it, no longer exists.
    NotFound,
    /// The data or request belongs to a different program version or setup.
    Unsupported,
    /// A work, memory or size limit stopped the request before it finished.
    Capacity,
    /// The request was cancelled or ran past its deadline.
    Interrupted,
    /// The data is busy or still settling; the same request can succeed later.
    Unavailable,
    /// Reading or saving durable data failed.
    Storage,
    /// An internal defect or inconsistency; report it rather than retry.
    Internal,
}

impl WorthQueryRefusalCategory {
    /// A short, jargon-free sentence describing the category to an end user.
    pub const fn default_message(self) -> &'static str {
        match self {
            Self::Validation => "That change isn't allowed. Check the values and try again.",
            Self::Conflict => {
                "This was changed since you last saw it. Refresh to see the latest version."
            }
            Self::PermissionDenied => "You don't have permission to do that.",
            Self::SessionExpired => {
                "Your sign-in expired before this finished. Nothing was changed. Try again."
            }
            Self::NotFound => "That item, or the history needed for this, is no longer available.",
            Self::Unsupported => "This data was made by a different version of the app.",
            Self::Capacity => "That was too large to finish. Try again with less at once.",
            Self::Interrupted => "That took too long or was cancelled. Try again.",
            Self::Unavailable => "This is busy right now. Try again in a moment.",
            Self::Storage => "The app couldn't read or save its data on this device.",
            Self::Internal => "Something went wrong inside the app. Please report this problem.",
        }
    }
}

/// A refusal rendered for an end user: a category plus one safe sentence.
///
/// The message never contains Rust type names, `Debug` structure, internal
/// paths or identifiers. For operator diagnostics, project the original refusal
/// with `ReportProjection::to_operator_report` at the approved disclosure level.
/// A [`WorthQueryDomainRefusal`] is the one exception to fixed sentences: its
/// application-authored message is shown as written.
#[derive(Clone, Debug)]
pub struct WorthQueryRefusalSummary {
    category: WorthQueryRefusalCategory,
    message: Cow<'static, str>,
    domain_refusal: Option<WorthQueryDomainRefusal>,
    operator_report: Option<OperatorReport>,
}

impl WorthQueryRefusalSummary {
    /// The category's own default sentence.
    pub const fn of(category: WorthQueryRefusalCategory) -> Self {
        Self {
            category,
            message: Cow::Borrowed(category.default_message()),
            domain_refusal: None,
            operator_report: None,
        }
    }

    /// A more specific fixed sentence for the same category.
    pub const fn with_message(category: WorthQueryRefusalCategory, message: &'static str) -> Self {
        Self {
            category,
            message: Cow::Borrowed(message),
            domain_refusal: None,
            operator_report: None,
        }
    }

    /// An application rule's own refusal: `Validation`, showing its message
    /// verbatim and keeping its code for [`Self::domain_refusal`].
    pub fn domain(refusal: WorthQueryDomainRefusal) -> Self {
        Self {
            category: WorthQueryRefusalCategory::Validation,
            message: Cow::Owned(refusal.message().to_owned()),
            domain_refusal: Some(refusal),
            operator_report: None,
        }
    }

    /// A program defect named at the top of an open refusal: the operation
    /// installed without abilities, a capability or `principal_only`.
    pub(crate) fn missing_authorization_contract(operation: &str) -> Self {
        Self {
            category: WorthQueryRefusalCategory::Internal,
            message: Cow::Owned(format!(
                "This app version can't open its data: the action `{operation}` declares no \
                 authorization (abilities, a capability or principal_only). Update the app."
            )),
            domain_refusal: None,
            operator_report: None,
        }
    }

    /// A disclosure-safe report for the platform cause when retained by this projection.
    pub const fn operator_report(&self) -> Option<&OperatorReport> {
        self.operator_report.as_ref()
    }

    /// The owner's structured code for the refusal, when this projection kept
    /// its report. Branch on it, never on the sentence.
    pub fn code(&self) -> Option<&'static str> {
        Some(self.operator_report()?.report_code().as_str())
    }

    /// The owner's condition for retrying, when it reported one.
    pub const fn retry_hint(&self) -> Option<RetryHint> {
        match self.operator_report() {
            Some(report) => match report.disposition() {
                Disposition::Retry(hint) => Some(hint),
                _ => None,
            },
            None => None,
        }
    }

    pub(super) fn with_report(mut self, denial: &dyn Reportable) -> Self {
        self.operator_report = Some(denial.to_operator_report(DiagnosticDetail::Redacted));
        self
    }

    pub(super) fn from_denial(denial: &dyn Reportable) -> Self {
        use super::request::{CANCELLED, TIMED_OUT};
        use WorthQueryRefusalCategory as Category;

        let report = denial.to_operator_report(DiagnosticDetail::Redacted);
        let mut summary = match report.denial_class() {
            DenialClass::Cancelled => CANCELLED,
            DenialClass::DeadlineElapsed => TIMED_OUT,
            class => Self::of(match class {
                DenialClass::InvalidInput | DenialClass::Invariant | DenialClass::RelationLaw => {
                    Category::Validation
                }
                DenialClass::Conflict => Category::Conflict,
                DenialClass::Authorization => Category::PermissionDenied,
                DenialClass::NotFound => Category::NotFound,
                DenialClass::Exhausted => Category::Capacity,
                DenialClass::Unavailable | DenialClass::ExternalEffect => Category::Unavailable,
                _ => Category::Internal,
            }),
        };
        summary.operator_report = Some(report);
        summary
    }

    pub const fn category(&self) -> WorthQueryRefusalCategory {
        self.category
    }

    /// The sentence to show in a banner, toast or dialog.
    pub fn user_message(&self) -> &str {
        &self.message
    }

    /// Whether the owner's disposition advises retrying under a named condition.
    pub const fn retryable(&self) -> bool {
        self.retry_hint().is_some()
    }

    /// The business rule that refused, when the application named one; branch
    /// on its `code()` rather than on the message.
    pub const fn domain_refusal(&self) -> Option<&WorthQueryDomainRefusal> {
        self.domain_refusal.as_ref()
    }
}

impl PartialEq for WorthQueryRefusalSummary {
    fn eq(&self, other: &Self) -> bool {
        self.category == other.category
            && self.message == other.message
            && self.domain_refusal == other.domain_refusal
    }
}

impl Eq for WorthQueryRefusalSummary {}

impl fmt::Display for WorthQueryRefusalSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// A refusal, denial or stop that can explain itself to an end user.
///
/// A UI displays `refusal.user_message()`. Applications implement this trait for
/// their own domain denials to make
/// [`crate::facade::WorthQuerySessionRunDenial`] fully readable.
pub trait WorthQueryUserFacingRefusal {
    fn user_summary(&self) -> WorthQueryRefusalSummary;

    fn refusal_category(&self) -> WorthQueryRefusalCategory {
        self.user_summary().category()
    }

    fn user_message(&self) -> Cow<'static, str> {
        self.user_summary().message
    }

    fn retryable(&self) -> bool {
        self.user_summary().retryable()
    }
}

impl<T: WorthQueryUserFacingRefusal + ?Sized> WorthQueryUserFacingRefusal for Box<T> {
    fn user_summary(&self) -> WorthQueryRefusalSummary {
        (**self).user_summary()
    }
}

/// A domain refusal's message is application-authored operator text.
impl WorthQueryUserFacingRefusal for WorthQueryDomainRefusal {
    fn user_summary(&self) -> WorthQueryRefusalSummary {
        WorthQueryRefusalSummary::domain(self.clone())
    }
}

impl WorthQueryUserFacingRefusal for WorthQueryRefusalSummary {
    fn user_summary(&self) -> WorthQueryRefusalSummary {
        self.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;
    use worth_query_execution::facade::primary_graph::{
        QueryObligationDenial, WorthQueryOutputDemandDenialKind,
    };

    #[derive(Debug)]
    struct ClassifiedRefusal(DenialClass, Disposition);

    impl fmt::Display for ClassifiedRefusal {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("Classified refusal")
        }
    }

    impl Error for ClassifiedRefusal {}

    impl Reportable for ClassifiedRefusal {
        fn denial_class(&self) -> DenialClass {
            self.0
        }

        fn disposition(&self) -> Disposition {
            self.1
        }

        fn report_code(&self) -> worth_execution::report::ReportCode {
            worth_execution::report::ReportCode::new("query.test.refusal").unwrap()
        }
    }

    #[test]
    fn denial_class_never_overrides_retry_disposition() {
        for class in [
            DenialClass::InvalidInput,
            DenialClass::NotFound,
            DenialClass::Conflict,
            DenialClass::Authorization,
            DenialClass::Invariant,
            DenialClass::RelationLaw,
            DenialClass::DeadlineElapsed,
            DenialClass::Cancelled,
            DenialClass::Exhausted,
            DenialClass::Unavailable,
            DenialClass::ExternalEffect,
            DenialClass::Indeterminate,
            DenialClass::Defect,
        ] {
            for (disposition, expected) in [
                (
                    Disposition::Retry(RetryHint::AfterBasisAdvance),
                    Some(RetryHint::AfterBasisAdvance),
                ),
                (Disposition::CorrectInput, None),
                (Disposition::Reauthorize, None),
                (Disposition::Escalate, None),
                (Disposition::Final, None),
            ] {
                let summary =
                    WorthQueryRefusalSummary::from_denial(&ClassifiedRefusal(class, disposition));
                assert_eq!(summary.retry_hint(), expected, "{class:?} {disposition:?}");
                assert_eq!(
                    summary.retryable(),
                    expected.is_some(),
                    "{class:?} {disposition:?}"
                );
                assert_eq!(
                    WorthQueryUserFacingRefusal::retryable(&summary),
                    expected.is_some(),
                    "{class:?} {disposition:?}",
                );
            }
        }
    }

    #[test]
    fn unresolved_obligation_publication_escalates_instead_of_offering_retry() {
        let denial = WorthQueryOutputDemandDenialKind::ObligationPublication(
            QueryObligationDenial::PublicationUnresolved,
        );
        assert!(matches!(
            denial
                .source()
                .unwrap()
                .downcast_ref::<QueryObligationDenial>(),
            Some(QueryObligationDenial::PublicationUnresolved)
        ));
        let summary = WorthQueryRefusalSummary::from_denial(&denial);
        let report = summary.operator_report().unwrap();
        assert_eq!(report.denial_class(), DenialClass::Indeterminate);
        assert_eq!(report.disposition(), Disposition::Escalate);
        assert_eq!(summary.category(), WorthQueryRefusalCategory::Internal);
        assert!(!summary.retryable());
    }
}
