//! The one way work refuses, and the stop each refusal is.

use std::fmt;

/// Why work stopped before it finished. Every variant is an execution
/// stop, never a domain refusal: [`stop`](Self::stop) names which.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// The meter reported less demand than it spent.
    InvalidReading,
    /// The ordered evaluator unwound at this zero-based input position.
    WorkerPanicked { index: usize },
    /// The request's cancellation source was cancelled.
    Cancelled,
    /// The request's deadline passed and its source timed it out.
    TimedOut,
    /// A charge would take the work units past the budget's ceiling.
    WorkCeilingReached { ceiling: u64 },
    /// A charge would take the charged bytes past the budget's ceiling.
    ByteCeilingReached { ceiling: u64 },
    /// The system granted no thread to carry a deep descent on.
    StackUnavailable,
    /// A charge would pass a nested scope's ceiling. The stop is local to
    /// that scope: the request's token and budget are untouched and the
    /// work around the scope may go on.
    NestedBudgetExceeded(NestedBudgetStop),
}

/// Which execution stop a refusal is, apart from any domain refusal a
/// caller's own error type carries.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ExecutionStop {
    WorkerPanicked,
    Cancelled,
    BudgetExceeded,
    TimedOut,
    NestedBudgetExceeded,
}

/// The ceiling of a nested scope that a charge would pass.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum NestedBudgetStop {
    WorkCeilingReached { ceiling: u64 },
    ByteCeilingReached { ceiling: u64 },
}

impl Error {
    pub const fn stop(self) -> ExecutionStop {
        match self {
            Self::WorkerPanicked { .. } => ExecutionStop::WorkerPanicked,
            Self::Cancelled => ExecutionStop::Cancelled,
            Self::TimedOut => ExecutionStop::TimedOut,
            Self::InvalidReading
            | Self::StackUnavailable
            | Self::WorkCeilingReached { .. }
            | Self::ByteCeilingReached { .. } => ExecutionStop::BudgetExceeded,
            Self::NestedBudgetExceeded(_) => ExecutionStop::NestedBudgetExceeded,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidReading => formatter.write_str("meter demand is below spend"),
            Self::WorkerPanicked { index } => write!(formatter, "the worker evaluating item {index} panicked"),
            Self::StackUnavailable => formatter.write_str(
                "the system granted no thread to carry the descent on; ask to a lesser depth or retry",
            ),
            Self::Cancelled => formatter.write_str("the work was cancelled by its requester"),
            Self::TimedOut => formatter.write_str(
                "the work passed its requester's deadline; raise the deadline or narrow the request",
            ),
            Self::WorkCeilingReached { ceiling } => write!(
                formatter,
                "the work needs more than its ceiling of {ceiling} work units; raise the budget or narrow the request",
            ),
            Self::ByteCeilingReached { ceiling } => write!(
                formatter,
                "the work needs more than its ceiling of {ceiling} charged bytes; raise the budget or narrow the request",
            ),
            Self::NestedBudgetExceeded(NestedBudgetStop::WorkCeilingReached { ceiling }) => write!(
                formatter,
                "a nested scope needs more than its ceiling of {ceiling} work units; the enclosing work may go on",
            ),
            Self::NestedBudgetExceeded(NestedBudgetStop::ByteCeilingReached { ceiling }) => write!(
                formatter,
                "a nested scope needs more than its ceiling of {ceiling} charged bytes; the enclosing work may go on",
            ),
        }
    }
}

impl std::error::Error for Error {}
