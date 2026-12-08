//! Why the fork catalog refused, and what its caller may do.
use std::{error::Error, fmt};
use worth_execution::report::{DenialClass, Disposition, ReportCode, Reportable, RetryHint};
use worth_runtime_world::facade::RetentionPortDenial;
use worth_store_application::QueryJournalDenial;

#[derive(Debug)]
pub enum HomeForkDenial {
    NameEmpty,
    NameTooLong,
    /// A fork that has not been retired has this name.
    NameInUse,
    ForkUnknown,
    /// The fork's lease is expiring, or the fork is being retired.
    ForkExpired,
    /// The parent fork is unknown or no longer open to children.
    ParentUnavailable,
    /// The child would reach further than its parent.
    IsolationWidened,
    /// The fork keeps no clock of its own.
    NoControlledClock,
    ClockMovedBackward,
    /// A dry run was already prepared on this fork.
    DryRunPrepared,
    EntropyUnavailable,
    /// The recorded catalog contradicts itself.
    Malformed,
    /// The Home that issued this catalog has released its storage.
    OwnerUnavailable,
    /// Storage proved the record was not written.
    RecordNotWritten,
    /// The record's fate is unknown until the Home reopens.
    PublicationUnresolved,
    Retention(RetentionPortDenial),
    Execution(worth_execution::WorkCeilingDenial),
    Checkpoint(Box<worth_store_application::ApplicationHomeCheckpointDenial>),
    Storage(String),
}

impl From<RetentionPortDenial> for HomeForkDenial {
    fn from(cause: RetentionPortDenial) -> Self {
        Self::Retention(cause)
    }
}

impl From<QueryJournalDenial> for HomeForkDenial {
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
                Self::Storage("the fork journal has no free position".to_owned())
            }
            QueryJournalDenial::Unavailable => {
                Self::Storage("the request deadline is below physical resolution".to_owned())
            }
            cause @ QueryJournalDenial::FrameTooLarge { .. } => Self::Storage(format!("{cause:?}")),
            QueryJournalDenial::Storage(detail) => Self::Storage(detail),
        }
    }
}

impl Reportable for HomeForkDenial {
    fn denial_class(&self) -> DenialClass {
        match self {
            Self::NameEmpty | Self::NameTooLong | Self::ClockMovedBackward => {
                DenialClass::InvalidInput
            }
            Self::NameInUse
            | Self::ForkExpired
            | Self::ParentUnavailable
            | Self::NoControlledClock
            | Self::DryRunPrepared => DenialClass::Conflict,
            Self::ForkUnknown => DenialClass::NotFound,
            Self::IsolationWidened => DenialClass::Authorization,
            Self::Malformed => DenialClass::Defect,
            Self::PublicationUnresolved => DenialClass::Indeterminate,
            Self::Retention(cause) => cause.denial_class(),
            Self::Execution(cause) => cause.denial_class(),
            Self::Checkpoint(_)
            | Self::EntropyUnavailable
            | Self::OwnerUnavailable
            | Self::RecordNotWritten
            | Self::Storage(_) => DenialClass::Unavailable,
        }
    }

    fn disposition(&self) -> Disposition {
        match self {
            Self::Retention(cause) => cause.disposition(),
            Self::Execution(cause) => cause.disposition(),
            Self::NameEmpty
            | Self::NameTooLong
            | Self::NameInUse
            | Self::IsolationWidened
            | Self::ClockMovedBackward => Disposition::CorrectInput,
            Self::EntropyUnavailable | Self::RecordNotWritten | Self::Storage(_) => {
                Disposition::Retry(RetryHint::AfterBackoff)
            }
            Self::Malformed | Self::Checkpoint(_) | Self::PublicationUnresolved => {
                Disposition::Escalate
            }
            Self::ForkUnknown
            | Self::ForkExpired
            | Self::ParentUnavailable
            | Self::NoControlledClock
            | Self::DryRunPrepared
            | Self::OwnerUnavailable => Disposition::Final,
        }
    }

    fn report_code(&self) -> ReportCode {
        ReportCode::new("store.home.forks").expect("static report code")
    }

    fn diagnostic_summary(&self) -> &'static str {
        "The Home's fork catalog refused the request."
    }
}

impl fmt::Display for HomeForkDenial {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.diagnostic_summary())
    }
}

impl Error for HomeForkDenial {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Retention(cause) => Some(cause),
            Self::Execution(cause) => Some(cause),
            _ => None,
        }
    }
}
