//! The one way work refuses.

use std::fmt;

/// Why work stopped before it finished.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// The request's cancellation source was cancelled.
    Cancelled,
    /// A charge would take the work units past the budget's ceiling.
    WorkCeilingReached { ceiling: u64 },
    /// A charge would take the charged bytes past the budget's ceiling.
    ByteCeilingReached { ceiling: u64 },
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => formatter.write_str("the work was cancelled by its requester"),
            Self::WorkCeilingReached { ceiling } => write!(
                formatter,
                "the work needs more than its ceiling of {ceiling} work units; raise the budget or narrow the request",
            ),
            Self::ByteCeilingReached { ceiling } => write!(
                formatter,
                "the work needs more than its ceiling of {ceiling} charged bytes; raise the budget or narrow the request",
            ),
        }
    }
}

impl std::error::Error for Error {}
