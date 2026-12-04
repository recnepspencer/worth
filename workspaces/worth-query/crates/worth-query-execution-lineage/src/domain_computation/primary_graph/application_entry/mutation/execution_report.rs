use super::MutationHandlerExecutionDenial;
use crate::domain_computation::primary_graph::handler::outcome::HandlerResult;
use crate::domain_computation::primary_graph::WorthQueryInvariantProjectionWork;

/// Projection evidence from this invocation, separate from historical receipts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryMutationHandlerWork {
    /// No decision projection reader executed for this invocation.
    NotStarted,
    Captured(WorthQueryMutationHandlerProjectionWork),
}

/// Captured by the projection owner; descriptive evidence grants no authority.
/// The counters cover decision projection, not candidate construction or commit.
/// Callers cannot manufacture a capture from descriptive counters:
///
/// Nor can they manufacture a zero-work capture through `Default`:
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryMutationHandlerProjectionWork {
    projection: WorthQueryInvariantProjectionWork,
    handler_contacted: bool,
}

impl WorthQueryMutationHandlerProjectionWork {
    pub const fn projection_work(&self) -> WorthQueryInvariantProjectionWork {
        self.projection
    }

    pub const fn handler_contacted(&self) -> bool {
        self.handler_contacted
    }
}

impl WorthQueryMutationHandlerWork {
    pub const fn captured(
        projection: WorthQueryInvariantProjectionWork,
        handler_contacted: bool,
    ) -> Self {
        Self::Captured(WorthQueryMutationHandlerProjectionWork {
            projection,
            handler_contacted,
        })
    }
}

/// One installed execution's outcome and its owner-captured decision work.
/// Failure and zero-work execution retain their distinct evidence states.
#[derive(Debug)]
pub struct WorthQueryMutationHandlerExecutionReport<Value, Denial> {
    outcome: Result<HandlerResult<Value, Denial>, MutationHandlerExecutionDenial>,
    decision_work: WorthQueryMutationHandlerWork,
    /// What a decision that refused in its domain read (PR C §1.7).
    refusal_proofs: Option<crate::domain_computation::primary_graph::invariant_projection::operation_reader::decision_reads::RefusalProofs>,
}

impl<Value, Denial> WorthQueryMutationHandlerExecutionReport<Value, Denial> {
    pub fn new(
        outcome: Result<HandlerResult<Value, Denial>, MutationHandlerExecutionDenial>,
        decision_work: WorthQueryMutationHandlerWork,
    ) -> Self {
        Self {
            outcome,
            decision_work,
            refusal_proofs: None,
        }
    }

    pub const fn outcome(
        &self,
    ) -> &Result<HandlerResult<Value, Denial>, MutationHandlerExecutionDenial> {
        &self.outcome
    }

    /// A domain refusal keeps what its decision read (PR C §1.7).
    pub fn with_refusal_proofs(
        mut self,
        proofs: crate::domain_computation::primary_graph::invariant_projection::operation_reader::decision_reads::RefusalProofs,
    ) -> Self {
        self.refusal_proofs = Some(proofs);
        self
    }
    pub fn take_refusal_proofs(&mut self) -> Option<crate::domain_computation::primary_graph::invariant_projection::operation_reader::decision_reads::RefusalProofs>{
        self.refusal_proofs.take()
    }
    pub const fn decision_work(&self) -> &WorthQueryMutationHandlerWork {
        &self.decision_work
    }

    pub fn into_parts(
        self,
    ) -> (
        Result<HandlerResult<Value, Denial>, MutationHandlerExecutionDenial>,
        WorthQueryMutationHandlerWork,
    ) {
        (self.outcome, self.decision_work)
    }

    pub fn into_outcome(
        self,
    ) -> Result<HandlerResult<Value, Denial>, MutationHandlerExecutionDenial> {
        self.outcome
    }
}

// Preparation may stop, but it cannot have completed a candidate. Keep that
// fact in its value type instead of reserving candidate storage on error paths.
impl<Denial> WorthQueryMutationHandlerExecutionReport<std::convert::Infallible, Denial> {
    pub fn into_uncompleted_report<Value>(
        self,
    ) -> WorthQueryMutationHandlerExecutionReport<Value, Denial> {
        WorthQueryMutationHandlerExecutionReport {
            outcome: self.outcome.map(|outcome| match outcome {
                HandlerResult::Completed(impossible) => match impossible {},
                HandlerResult::DomainDenied(denial) => HandlerResult::DomainDenied(denial),
                HandlerResult::ExecutionDenied(denial) => HandlerResult::ExecutionDenied(denial),
                HandlerResult::Cancelled => HandlerResult::Cancelled,
                HandlerResult::DeadlineExceeded => HandlerResult::DeadlineExceeded,
            }),
            decision_work: self.decision_work,
            refusal_proofs: self.refusal_proofs,
        }
    }
}
#[cfg(test)]
#[path = "execution_report_inline_type_budget.rs"]
pub mod inline_type_budget;
