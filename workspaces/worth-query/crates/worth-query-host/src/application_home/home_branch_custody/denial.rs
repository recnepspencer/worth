//! Why the branch custody catalog refused, and what its caller may do.
use super::HomeReviewPhase;
use std::{error::Error, fmt};
use worth_execution::report::{DenialClass, Disposition, ReportCode, Reportable, RetryHint};
use worth_store_application::QueryJournalDenial;

#[derive(Debug)]
pub enum HomeBranchCustodyDenial {
    ReviewUnknown,
    /// Another transition of the review recorded first.
    ReviewRevisionMoved {
        current: u64,
    },
    /// The review is not where the transition starts.
    ReviewPhase(HomeReviewPhase),
    /// The review holds no conflict of that index.
    ConflictUnknown,
    ConflictsRemain,
    /// A review was already opened under this request key.
    RequestKeyInUse,
    PromotionUnknown,
    /// The promotion's fate is already recorded.
    PromotionSettled,
    /// An undo step label is empty, longer than 256 bytes, or holds a control
    /// character.
    InvalidUndoLabel,
    /// The recorded catalog contradicts itself, or a record would.
    Malformed,
    /// The Home that issued this catalog has released its storage.
    OwnerUnavailable,
    /// Storage proved the record was not written.
    RecordNotWritten,
    /// The record's fate is unknown until the Home reopens.
    PublicationUnresolved,
    Execution(worth_execution::WorkCeilingDenial),
    Storage(String),
    Frontier(crate::application_home::HomeForkDenial),
    Checkpoint(Box<worth_store_application::ApplicationHomeCheckpointDenial>),
}

impl From<QueryJournalDenial> for HomeBranchCustodyDenial {
    fn from(cause: QueryJournalDenial) -> Self {
        match cause {
            QueryJournalDenial::PrefixMismatch | QueryJournalDenial::AdmissionRequired => {
                Self::Malformed
            }
            QueryJournalDenial::OwnerUnavailable => Self::OwnerUnavailable,
            QueryJournalDenial::PublicationPending | QueryJournalDenial::PublicationUnresolved => {
                Self::PublicationUnresolved
            }
            QueryJournalDenial::Execution(cause) => Self::Execution(cause),
            QueryJournalDenial::IdentityExhausted => {
                Self::Storage("the branch custody journal has no free position".to_owned())
            }
            QueryJournalDenial::Unavailable => {
                Self::Storage("the request deadline is below physical resolution".to_owned())
            }
            cause @ QueryJournalDenial::FrameTooLarge { .. } => Self::Storage(format!("{cause:?}")),
            QueryJournalDenial::Storage(detail) => Self::Storage(detail),
        }
    }
}

impl Reportable for HomeBranchCustodyDenial {
    fn denial_class(&self) -> DenialClass {
        match self {
            Self::ReviewRevisionMoved { .. }
            | Self::ReviewPhase(_)
            | Self::ConflictsRemain
            | Self::RequestKeyInUse
            | Self::PromotionSettled => DenialClass::Conflict,
            Self::ReviewUnknown | Self::ConflictUnknown | Self::PromotionUnknown => {
                DenialClass::NotFound
            }
            Self::InvalidUndoLabel => DenialClass::InvalidInput,
            Self::Malformed => DenialClass::Defect,
            Self::PublicationUnresolved => DenialClass::Indeterminate,
            Self::Execution(cause) => cause.denial_class(),
            Self::Frontier(cause) => cause.denial_class(),
            Self::Checkpoint(cause) => cause.denial_class(),
            Self::OwnerUnavailable | Self::RecordNotWritten | Self::Storage(_) => {
                DenialClass::Unavailable
            }
        }
    }

    fn disposition(&self) -> Disposition {
        match self {
            Self::Execution(cause) => cause.disposition(),
            Self::Frontier(cause) => cause.disposition(),
            Self::Checkpoint(cause) => cause.disposition(),
            Self::ReviewRevisionMoved { .. } => Disposition::Retry(RetryHint::AfterBasisAdvance),
            Self::RecordNotWritten | Self::Storage(_) => {
                Disposition::Retry(RetryHint::AfterBackoff)
            }
            Self::Malformed | Self::PublicationUnresolved => Disposition::Escalate,
            Self::ReviewUnknown
            | Self::ReviewPhase(_)
            | Self::ConflictUnknown
            | Self::ConflictsRemain
            | Self::RequestKeyInUse
            | Self::PromotionUnknown
            | Self::PromotionSettled
            | Self::InvalidUndoLabel
            | Self::OwnerUnavailable => Disposition::Final,
        }
    }

    fn report_code(&self) -> ReportCode {
        ReportCode::new("store.home.branch_custody").expect("static report code")
    }

    fn diagnostic_summary(&self) -> &'static str {
        "The Home's branch custody refused the request."
    }
}

impl fmt::Display for HomeBranchCustodyDenial {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.diagnostic_summary())
    }
}

impl Error for HomeBranchCustodyDenial {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Execution(cause) => Some(cause),
            Self::Frontier(cause) => Some(cause),
            Self::Checkpoint(cause) => Some(cause),
            _ => None,
        }
    }
}
