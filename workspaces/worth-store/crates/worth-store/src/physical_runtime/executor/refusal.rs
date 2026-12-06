//! The single origin of Store refusal classification.
//!
//! Upper layers never re-derive whether a failure is retryable: each Store
//! error answers [`RefusalDisposition`] from its own variant here, once.

/// Single-origin refusal taxonomy across Store operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalDisposition {
    /// Transient contention or deadline; safe to retry identically with zero
    /// side effects.
    RetryableBeforeEffects,
    /// Caller-requested cancellation or Home shutdown; no durable state was
    /// changed.
    CancelledOrShuttingDown,
    /// A resource envelope or policy limit was exceeded; the caller must
    /// change its request or configuration.
    PolicyOrBudgetDenied,
    /// Durable state crossed an OS, media or integrity fault; recovery or
    /// inspection is required.
    MediaOrIntegrityFault,
}

/// A refusal before any effect. No byte was read, written or synchronized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutorRefusal {
    Cancelled,
    ShuttingDown,
    DeadlineExpired,
    /// The maintenance scope spent its declared step budget.
    BudgetExhausted,
    /// The work's lane does not admit the requested operation.
    LaneNotAdmitted,
}

impl ExecutorRefusal {
    pub const fn disposition(self) -> RefusalDisposition {
        match self {
            Self::Cancelled | Self::ShuttingDown => RefusalDisposition::CancelledOrShuttingDown,
            Self::DeadlineExpired => RefusalDisposition::RetryableBeforeEffects,
            Self::BudgetExhausted | Self::LaneNotAdmitted => {
                RefusalDisposition::PolicyOrBudgetDenied
            }
        }
    }
}

/// An OS or media failure reported by a physical effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaFaultError {
    kind: std::io::ErrorKind,
}

impl MediaFaultError {
    pub const fn new(kind: std::io::ErrorKind) -> Self {
        Self { kind }
    }

    pub const fn kind(self) -> std::io::ErrorKind {
        self.kind
    }

    pub const fn disposition(self) -> RefusalDisposition {
        RefusalDisposition::MediaOrIntegrityFault
    }
}

impl From<std::io::Error> for MediaFaultError {
    fn from(error: std::io::Error) -> Self {
        Self::new(error.kind())
    }
}

/// The outcome of refusable physical work: refused before effects, or failed
/// on media after admission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalIoError {
    Refused(ExecutorRefusal),
    Media(MediaFaultError),
}

impl PhysicalIoError {
    pub const fn disposition(self) -> RefusalDisposition {
        match self {
            Self::Refused(refusal) => refusal.disposition(),
            Self::Media(fault) => fault.disposition(),
        }
    }
}

impl From<ExecutorRefusal> for PhysicalIoError {
    fn from(refusal: ExecutorRefusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<MediaFaultError> for PhysicalIoError {
    fn from(fault: MediaFaultError) -> Self {
        Self::Media(fault)
    }
}
