//! Native progress exposed as descriptive evidence and opaque exact custody.
use super::*;

#[must_use = "continue or close the retained original"]
pub enum WorthQueryExpiredForkOriginalAdvance<Operation, Settled, Terminal> {
    Progress {
        operation: WorthQueryExpiredForkOriginal<Operation>,
        progress: Option<WorthQueryOperationProgress>,
    },
    Refused {
        operation: WorthQueryExpiredForkOriginal<Operation>,
        report: OperatorReport,
    },
    Terminal {
        operation: WorthQueryExpiredForkOriginal<Terminal>,
        report: Option<OperatorReport>,
    },
    Settled(WorthQueryExpiredForkOriginal<Settled>),
}

use WorthQueryExpiredForkOriginal as Custody;

impl<O, S, T> From<WorthQueryOperationAdvance<O, S, T>>
    for WorthQueryExpiredForkOriginalAdvance<O, S, T>
{
    fn from(outcome: WorthQueryOperationAdvance<O, S, T>) -> Self {
        use WorthQueryOperationAdvance as Native;
        match outcome {
            Native::Progress {
                operation,
                progress,
            } => Self::Progress {
                operation: Custody::new(operation),
                progress: Some(progress),
            },
            Native::Refused { operation, denial } => Self::Refused {
                operation: Custody::new(operation),
                report: settlement_report(&denial),
            },
            Native::Terminal { operation, denial } => Self::Terminal {
                operation: Custody::new(operation),
                report: Some(settlement_report(&denial)),
            },
            Native::Settled(settled) => Self::Settled(Custody::new(settled)),
        }
    }
}

impl<O, S, T> From<WorthQuerySourceOnlyAdvance<O, S, T>>
    for WorthQueryExpiredForkOriginalAdvance<O, S, T>
{
    fn from(outcome: WorthQuerySourceOnlyAdvance<O, S, T>) -> Self {
        use WorthQuerySourceOnlyAdvance as Native;
        match outcome {
            Native::Progress(operation) => Self::Progress {
                operation: Custody::new(operation),
                progress: None,
            },
            Native::Refused { operation, denial } => Self::Refused {
                operation: Custody::new(operation),
                report: settlement_report(&denial),
            },
            Native::Terminal(operation) => Self::Terminal {
                operation: Custody::new(operation),
                report: None,
            },
            Native::Completed(settled) => Self::Settled(Custody::new(settled)),
        }
    }
}
