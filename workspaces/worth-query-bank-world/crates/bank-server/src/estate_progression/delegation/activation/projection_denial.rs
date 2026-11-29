//! What the delegation projection refuses, in closed Bank terms.

use worth_query_host::facade::primary_graph::{
    HandlerExecutionDenial, WorthQueryEntityResolutionDenial,
    WorthQueryInvariantDecisionPlanDenial, WorthQueryInvariantProjectionTraversalDenial,
};

#[derive(Debug)]
pub enum BankCapabilityDelegationProjectionDenial {
    EntityResolution(Box<WorthQueryEntityResolutionDenial>),
    DecisionPlan(WorthQueryInvariantDecisionPlanDenial),
    Traversal(WorthQueryInvariantProjectionTraversalDenial),
    /// The requested child id already names a capability grant.
    ChildGrantExists,
    /// Query refused the child id selection outside resolution and its plan.
    ChildSelection(HandlerExecutionDenial),
}

impl std::fmt::Display for BankCapabilityDelegationProjectionDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EntityResolution(denial) => denial.fmt(formatter),
            Self::DecisionPlan(denial) => denial.fmt(formatter),
            Self::Traversal(denial) => denial.fmt(formatter),
            Self::ChildGrantExists => {
                formatter.write_str("the delegated child id already names a capability grant")
            }
            Self::ChildSelection(denial) => denial.fmt(formatter),
        }
    }
}

/// The selection erases its denial: each type it reports keeps its Bank
/// description, and any other stays the denial Query reported.
pub(super) fn child_selection_denial(
    denial: HandlerExecutionDenial,
) -> BankCapabilityDelegationProjectionDenial {
    denial
        .downcast::<WorthQueryEntityResolutionDenial>()
        .map(Into::into)
        .or_else(|denial| {
            denial
                .downcast::<WorthQueryInvariantDecisionPlanDenial>()
                .map(Into::into)
        })
        .unwrap_or_else(BankCapabilityDelegationProjectionDenial::ChildSelection)
}

impl From<WorthQueryEntityResolutionDenial> for BankCapabilityDelegationProjectionDenial {
    fn from(value: WorthQueryEntityResolutionDenial) -> Self {
        Self::EntityResolution(Box::new(value))
    }
}

crate::bank_projection::projection_sources!(
    BankCapabilityDelegationProjectionDenial,
    InvalidInput,
    worth_query_host::facade::Disposition::CorrectInput; EntityResolution
);
